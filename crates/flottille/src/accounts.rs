//! The accounts of each program (`docs/agents.md`, "Accounts"): each a folder where the program keeps
//! its sign-in, by a name. The first one is the folder the program uses on its own; the user adds the
//! others and chooses the active one, which new sessions start on. A sign-in is only ever checked for
//! its presence: its file is never opened. What a program does its own way is what it states of itself
//! ([`Keeps`], in its `Provider`); nothing here knows a program by its name.

use std::collections::BTreeMap;
use std::os::unix::fs::DirBuilderExt as _;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

use flottille_core::agent::{Agent, AgentState, FIRST_WITH_ACCOUNTS, TreeAccounts};
use flottille_core::paths::Paths;
use flottille_core::provider::{self, Account, Accounts, DEFAULT_ACCOUNT, Settings};
use flottille_core::store::{Former, Next};
use flottille_link::OfferedAccount;
use serde_json::{Value, json};

use crate::daemon::Daemon;
use crate::projects::Failure;
use crate::providers::{self, Provider};

/// Where a program keeps its sign-in, and how the user makes one there.
pub struct Keeps {
    /// The variable that names its folder.
    pub variable: &'static str,
    /// Its folder in the home when nothing names one.
    pub folder: &'static str,
    /// The file its folder holds once signed in, by its path there.
    pub sign_in: &'static str,
    /// The command the user runs in a terminal to sign in, and what they do then.
    pub command: &'static str,
    pub then: &'static str,
    /// Whether a key in the environment signs every account in, whatever its folder holds. When it does
    /// not, it only serves what an account is not signed in to by itself.
    pub key_overrides: bool,
}

impl Keeps {
    /// The first account's folder: the one the daemon's own variable names, else the home's.
    pub fn first_folder(&self) -> Option<PathBuf> {
        match self.named_folder() {
            Some(folder) => Some(folder),
            None => Some(PathBuf::from(std::env::var_os("HOME")?).join(self.folder)),
        }
    }

    fn named_folder(&self) -> Option<PathBuf> {
        std::env::var_os(self.variable)
            .map(PathBuf::from)
            .filter(|folder| folder.is_absolute())
    }

    pub fn sign_in_file(&self, folder: &Path) -> PathBuf {
        folder.join(self.sign_in)
    }

    /// The folder that holds the sign-in of the first account, whose own may be every program's
    /// (`$XDG_DATA_HOME`).
    fn first_place(&self, folder: &Path) -> PathBuf {
        let file = self.sign_in_file(folder);
        file.parent().unwrap_or(folder).to_owned()
    }

    /// Whether the folder is signed in: its sign-in file is there, never opened. A link to nothing is
    /// no sign-in.
    fn signed_in(&self, folder: &Path) -> bool {
        std::fs::metadata(self.sign_in_file(folder)).is_ok_and(|meta| meta.is_file())
    }

    /// How the user signs in, in `folder` when it is an added account's.
    fn how(&self, folder: Option<&Path>) -> String {
        let set = folder.map(|folder| format!("{}={} ", self.variable, folder.display()));
        let set = set.unwrap_or_default();
        format!("{set}{}{}", self.command, self.then)
    }
}

/// What the program of `provider` says of its accounts.
fn keeps(provider: &str) -> Option<&'static Keeps> {
    Some(&providers::get(provider)?.accounts)
}

/// This machine's folders, set at the daemon's start: the gate reads the accounts from them
/// without being given them.
static PATHS: OnceLock<Paths> = OnceLock::new();

/// The settings last read, and the folders a file that could not be read names besides.
#[derive(Clone, Default)]
struct Known {
    settings: Settings,
    folders: Vec<PathBuf>,
}

/// The state of `providers.toml` (its time and size), `None` when it is not there.
type FileState = Option<(SystemTime, u64)>;

/// What was last read of `providers.toml`: the state it was read in, and the last settings that
/// could be read, kept while the file cannot be.
static READ: Mutex<Option<(FileState, Known)>> = Mutex::new(None);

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
fn known() -> Option<Known> {
    let paths = PATHS.get()?;
    let mut read = READ.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let state = file_state(paths);
    if let Some((was, known)) = read.as_ref()
        && *was == state
    {
        return Some(known.clone());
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
fn read_again(paths: &Paths, read: &mut Option<(FileState, Known)>, state: FileState) -> Known {
    let known = match Settings::load(paths) {
        Ok(settings) => Known {
            settings,
            folders: Vec::new(),
        },
        Err(_) => {
            let mut kept = read.take().map(|(_, last)| last).unwrap_or_default();
            let text = std::fs::read_to_string(provider::file(paths)).unwrap_or_default();
            for folder in provider::account_folders_of(&text) {
                if !kept.folders.contains(&folder) {
                    kept.folders.push(folder);
                }
            }
            kept
        }
    };
    *read = Some((state, known.clone()));
    known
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

/// The folders where a program keeps a sign-in other than the home's, which the gate knows by their
/// names (`gate.rs`, "agent_folder"): the one the daemon's own variable names and every account's,
/// each as written and where it leads. The gate treats each as `~/.claude`: a login's place.
pub fn login_folders() -> Vec<PathBuf> {
    let programs = providers::PROVIDERS.iter();
    let mut folders: Vec<PathBuf> = programs
        .filter_map(|provider| {
            let keeps = &provider.accounts;
            Some(keeps.first_place(&keeps.named_folder()?))
        })
        .collect();
    if let Some(known) = known() {
        for accounts in known.settings.accounts.into_values() {
            folders.extend(accounts.added.into_iter().map(|account| account.folder));
            // A removed account's sign-in may still be there, or come back with its drive: guarded.
            folders.extend(accounts.removed_folders);
        }
        folders.extend(known.folders);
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

/// The folder of the active account of `provider`: where Flottille's own questions run (the Auto
/// judge, the compactor, the reading of the models), and where a sign-in is looked for.
fn active_folder(provider: &str) -> Option<PathBuf> {
    let settings = known().map(|known| known.settings).unwrap_or_default();
    let active = settings.active_account(provider);
    let added = settings.added_accounts(provider);
    let added = added.iter().find(|account| account.name == active);
    added
        .map(|account| account.folder.clone())
        .or_else(|| keeps(provider)?.first_folder())
}

/// The sign-in file of the active account of `provider`.
pub fn active_sign_in(provider: &str) -> Option<PathBuf> {
    Some(keeps(provider)?.sign_in_file(&active_folder(provider)?))
}

/// The name of the active account of `provider`, as `providers.toml` says it now; `None` before
/// [`init`]. Flottille's own questions run on it: a user signed in to work accounts only gets a judge
/// that works.
pub fn active_name(provider: &str) -> Option<String> {
    known().map(|known| known.settings.active_account(provider).to_owned())
}

/// The active account of each provider, as `providers.toml` says them now: what an agent of
/// Flottille's own questions runs on.
pub fn active_now() -> TreeAccounts {
    known()
        .map(|known| all_active(&known.settings))
        .unwrap_or_default()
}

fn all_active(settings: &Settings) -> TreeAccounts {
    let mut accounts = TreeAccounts::default();
    for provider in providers::PROVIDERS {
        accounts.set(provider.name, settings.active_account(provider.name));
    }
    accounts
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

/// An account on this machine.
struct Here {
    name: String,
    /// The folder of its sign-in, which the user knows it by.
    folder: Option<PathBuf>,
    signed_in: bool,
}

/// Every account of the program that `keeps` its sign-ins so, the first one first.
fn all(provider: &str, keeps: &Keeps, settings: &Settings) -> Vec<Here> {
    let first = keeps.first_folder();
    let first = Here {
        name: DEFAULT_ACCOUNT.to_owned(),
        signed_in: first.as_deref().is_some_and(|at| keeps.signed_in(at)),
        folder: first.map(|at| keeps.first_place(&at)),
    };
    let added = settings.added_accounts(provider).iter();
    let added = added.map(|account| Here {
        name: account.name.clone(),
        signed_in: keeps.signed_in(&account.folder),
        folder: Some(account.folder.clone()),
    });
    std::iter::once(first).chain(added).collect()
}

/// The accounts of `provider` an agent can run on now, by name. A key in the environment that signs
/// every one in as the same leaves one alone to name.
pub fn usable(paths: &Paths, provider: &Provider, settings: &Settings) -> Vec<String> {
    let mut usable: Vec<String> = all(provider.name, &provider.accounts, settings)
        .into_iter()
        .map(|account| account.name)
        .filter(|name| shows_sign_in(paths, provider, name))
        .collect();
    if provider.accounts.key_overrides && has_key(provider) {
        usable.truncate(1);
    }
    usable
}

/// Whether an agent of `provider` can run on `account` now and it shows a sign-in: what is offered
/// with nobody naming it. A person who chose the account is not refused (`cannot_run`).
pub fn shows_sign_in(paths: &Paths, provider: &Provider, account: &str) -> bool {
    cannot_run(paths, provider.name, account).is_none()
        && (account != DEFAULT_ACCOUNT || first_shows_sign_in(provider))
}

/// Whether a variable of the daemon's environment signs `provider` in.
fn has_key(provider: &Provider) -> bool {
    let set = |key: &&str| std::env::var_os(key).is_some_and(|value| !value.is_empty());
    provider.api_keys.iter().any(set)
}

/// The accounts of `provider` as `provider.list` gives them, each with the name it is `shown` by when
/// the user gave it one.
pub fn listed(daemon: &Daemon, provider: &str, settings: &Settings) -> Value {
    let Some(keeps) = keeps(provider) else {
        return Value::Null;
    };
    let active = settings.active_account(provider);
    let shown = daemon
        .read(|store| store.shown_accounts(provider))
        .unwrap_or_default();
    let accounts = all(provider, keeps, settings).into_iter();
    accounts
        .map(|account| {
            let mut said = json!({
                "signed_in": account.signed_in,
                "active": account.name == active,
                "name": account.name,
                "folder": account.folder,
            });
            if let Some(shown) = shown.get(&account.name) {
                said["shown"] = json!(shown);
            }
            said
        })
        .collect()
}

/// Whether two names of accounts read the same.
fn same(one: &str, other: &str) -> bool {
    one.to_lowercase() == other.to_lowercase()
}

/// The account `name` of `provider` the user added; `None` for the first one, which none names too.
pub fn added(
    daemon: &Daemon,
    provider: &str,
    name: Option<&str>,
) -> Result<Option<Account>, Failure> {
    let Some(name) = name.filter(|name| *name != DEFAULT_ACCOUNT) else {
        return Ok(None);
    };
    let settings =
        Settings::load(&daemon.paths).map_err(|error| Failure::new("invalid-config", error))?;
    let mut added = settings.added_accounts(provider).iter();
    let found = added.find(|account| account.name == name);
    found.cloned().map(Some).ok_or_else(|| no_account(name))
}

/// `provider.rename_account`: the name an account is shown by on this machine. Its first one stays its
/// key: agents, bots, usage and the other machines know it by it alone. None, or its own, shows it by
/// that one again.
pub fn rename(daemon: &Daemon, params: Value) -> Result<Value, Failure> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Asked {
        provider: String,
        name: String,
        shown: String,
    }
    let asked: Asked = serde_json::from_value(params)?;
    let (provider, name) = (asked.provider.as_str(), asked.name.as_str());
    if keeps(provider).is_none() {
        return Err(no_provider(provider));
    }
    added(daemon, provider, Some(name))?;
    let settings =
        Settings::load(&daemon.paths).map_err(|error| Failure::new("invalid-config", error))?;
    let shown = asked.shown.trim();
    if shown.chars().any(char::is_control) {
        return Err(Failure::refused(
            "an account is shown by a name of one line",
        ));
    }
    let shown = Some(shown).filter(|shown| !shown.is_empty() && *shown != name);
    // One step: no other account takes the name between the look and the write.
    let changed = daemon
        .write(|store| {
            let kept = store.shown_accounts(provider)?;
            let first = std::iter::once(DEFAULT_ACCOUNT);
            let names = settings.added_accounts(provider).iter();
            let taken = shown.is_some_and(|shown| {
                first
                    .chain(names.map(|account| account.name.as_str()))
                    .filter(|other| *other != name)
                    .any(|other| {
                        let said = flottille_protocol::accounts::said(other);
                        let seen = kept.get(other).unwrap_or(&said);
                        same(other, shown) || same(seen, shown)
                    })
            });
            let changed = !taken && kept.get(name).map(String::as_str) != shown;
            if changed {
                store.show_account(provider, name, shown)?;
            }
            Ok(((!taken).then_some(changed), None))
        })
        .map_err(|error| Failure::new("unavailable", error.to_string()))?;
    let Some(changed) = changed else {
        return Err(Failure::refused(format!(
            "there is an account named or shown as {} already",
            shown.unwrap_or_default()
        )));
    };
    answered(daemon, provider, &settings, changed)
}

/// The accounts of `provider` as they are now, said to every client when they `changed`.
fn answered(
    daemon: &Daemon,
    provider: &str,
    settings: &Settings,
    changed: bool,
) -> Result<Value, Failure> {
    let accounts = listed(daemon, provider, settings);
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

fn no_provider(provider: &str) -> Failure {
    Failure::new(
        "not-found",
        format!(
            "there is no provider {provider}: the providers are {}",
            provider::NAMES.join(", ")
        ),
    )
}

/// How the user signs in to an account of `provider`, as `provider.list` says it: the variable that
/// names its folder, the command, and what they do then; and whether a key in the environment goes over
/// every account.
pub fn sign_in(provider: &Provider) -> Value {
    let keeps = &provider.accounts;
    json!({"variable": keeps.variable, "command": keeps.command, "then": keeps.then,
        "key_overrides": keeps.key_overrides})
}

/// Whether `provider` has more than one account on this machine: something to choose.
pub fn several(paths: &Paths, provider: &str) -> bool {
    Settings::load(paths).is_ok_and(|settings| !settings.added_accounts(provider).is_empty())
}

/// The accounts of `provider` a bot may run on, as its settings offer them: each with how much of it
/// is used, in percent, `null` until a session on it said it. `chosen` is among them when this
/// machine no longer has it, and says so (`here`). Empty while there is nothing to choose.
pub fn offered(daemon: &Daemon, provider: &'static str, chosen: Option<&str>) -> Value {
    let Ok(settings) = Settings::load(&daemon.paths) else {
        return json!([]);
    };
    let Value::Array(mut offered) = listed(daemon, provider, &settings) else {
        return json!([]);
    };
    let gone = chosen.filter(|chosen| offered.iter().all(|account| account["name"] != *chosen));
    if offered.len() == 1 && gone.is_none() {
        return json!([]);
    }
    for account in &mut offered {
        let name = account["name"].as_str().unwrap_or_default().to_owned();
        account["here"] = true.into();
        account["used"] = providers::most_used(daemon, provider, &name)
            .max(crate::quota::spent(daemon, provider, &name, None).then_some(100))
            .into();
    }
    offered.extend(gone.map(|name| {
        json!({"name": name, "folder": null, "signed_in": false, "active": false, "here": false,
            "used": null})
    }));
    json!(offered)
}

/// The accounts an agent's launch may name (`agent_launch`'s `account`), of each program that runs
/// here: by the name the user sees, never its folder nor anything of its sign-in.
pub fn to_name(daemon: &Daemon) -> Vec<OfferedAccount> {
    let Ok(settings) = Settings::load(&daemon.paths) else {
        return Vec::new();
    };
    let mut accounts = Vec::new();
    for provider in providers::PROVIDERS {
        let of = seen(daemon, provider, &settings);
        // Looked at on each account signed in: the default one, which may never have been, says
        // nothing of the others.
        let signed_in = of.iter().filter(|(_, account)| !account.signed_out);
        let mut on: Vec<&str> = signed_in.map(|(key, _)| key.as_str()).collect();
        if on.is_empty() {
            on.push(settings.active_account(provider.name));
        }
        let look = providers::Version::Known;
        let checks = on.into_iter().map(|account| {
            let check = providers::Check::on(provider, &daemon.paths, &settings, look, account);
            (check.ready(), check.found.is_some())
        });
        let checks: Vec<(bool, bool)> = checks.collect();
        // One whose start check was not made yet does not stand for one it refused.
        if checks.contains(&(true, true)) || checks.iter().all(|(ready, _)| *ready) {
            accounts.extend(of.into_iter().map(|(_, account)| account));
        }
    }
    accounts
}

/// The programs a machine runs, by name: those it offers (`agents`), signed in on their default
/// account, and those with another of its `accounts` signed in, which a launch may name.
pub fn programs(agents: &[String], accounts: &[OfferedAccount]) -> Vec<String> {
    let signed_in = |name: &str| {
        let mut of = accounts.iter().filter(|account| account.provider == name);
        of.any(|account| !account.signed_out)
    };
    let names = provider::NAMES.into_iter();
    names
        .filter(|name| agents.iter().any(|agent| agent == name) || signed_in(name))
        .map(str::to_owned)
        .collect()
}

/// What the refusal of a launch on an account of `provider` signed out ends with: those signed in,
/// nothing when there is none.
pub fn signed_in_said(provider: &str, accounts: &[OfferedAccount]) -> String {
    let of = accounts
        .iter()
        .filter(|account| account.provider == provider);
    let names: Vec<&str> = of
        .filter(|account| !account.signed_out)
        .map(|account| account.name.as_str())
        .collect();
    match names.as_slice() {
        [] => String::new(),
        names => format!(
            ". Signed in: {}, which account names when the user asks for it",
            names.join(", ")
        ),
    }
}

/// Why a launch left on the first account of `provider` that shows no sign-in is refused, another one
/// being signed in: `None` for any other. Of the first account alone, never told signed out for want
/// of a file ([`cannot_run`]): the caller asks it where nothing says that it works.
pub fn default_signed_out(daemon: &Daemon, provider: &str, runs: &Runs) -> Option<String> {
    let provider = providers::get(provider)?;
    let settings = Settings::load(&daemon.paths).ok()?;
    let accounts = seen(daemon, provider, &settings);
    let on = &runs.names[provider.name];
    let (_, on) = accounts.iter().find(|(key, _)| key == on)?;
    let shown: Vec<OfferedAccount> = accounts.iter().map(|(_, of)| of.clone()).collect();
    let others = signed_in_said(provider.name, &shown);
    (on.signed_out && !others.is_empty()).then(|| {
        format!(
            "{}{} is not signed in{others}",
            signed_out(provider),
            on.name
        )
    })
}

/// The accounts of `provider`, each by its first name, its key, and as an agent reads it.
fn seen(
    daemon: &Daemon,
    provider: &'static Provider,
    settings: &Settings,
) -> Vec<(String, OfferedAccount)> {
    let active = settings.active_account(provider.name);
    let shown = daemon
        .read(|store| store.shown_accounts(provider.name))
        .unwrap_or_default();
    let accounts = all(provider.name, &provider.accounts, settings).into_iter();
    accounts
        .map(|account| {
            let key = account.name;
            let signed_in = match key == DEFAULT_ACCOUNT {
                true => account.signed_in || has_key(provider),
                false => account.signed_in,
            };
            let limited = crate::quota::spent(daemon, provider.name, &key, None);
            let until = crate::quota::spent_until(daemon, provider.name, &key, None);
            let said = OfferedAccount {
                provider: provider.name.to_owned(),
                name: shown
                    .get(&key)
                    .cloned()
                    .unwrap_or_else(|| flottille_protocol::accounts::said(&key)),
                default: key == active,
                signed_out: !signed_in,
                limited,
                until: until.filter(|_| limited),
            };
            (key, said)
        })
        .collect()
}

/// The names of the accounts of `provider` among `accounts`, as a refusal lists them.
fn names_among(provider: &str, accounts: &[OfferedAccount]) -> String {
    let of = accounts.iter().filter(|of| of.provider == provider);
    of.map(|of| of.name.as_str()).collect::<Vec<_>>().join(", ")
}

/// What a launch is told that names as `provider` one Flottille has not: the programs `machine`
/// (this one when none is said) runs, with their accounts, or the program whose account it named.
pub fn no_program(
    asked: &str,
    machine: Option<&str>,
    programs: &[String],
    accounts: &[OfferedAccount],
) -> String {
    let of: Vec<&str> = accounts
        .iter()
        .filter(|account| same(&account.name, asked.trim()))
        .map(|account| account.provider.as_str())
        .collect();
    if !of.is_empty() {
        return format!(
            "there is no provider {asked}: it is an account of {}, which goes in account, with its \
             program as provider",
            of.join(" and of ")
        );
    }
    let programs: Vec<String> = programs
        .iter()
        .map(|program| match names_among(program, accounts).as_str() {
            "" => program.clone(),
            names => format!("{program} (its accounts: {names})"),
        })
        .collect();
    let runs = match programs.is_empty() {
        true => "no program".to_owned(),
        false => programs.join(", "),
    };
    let machine = machine.unwrap_or("this machine");
    format!("there is no provider {asked}: {machine} runs {runs}")
}

/// What a launch of an agent runs on here.
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct Runs {
    /// The account of each program, by its first name.
    pub names: BTreeMap<String, String>,
    /// The one it runs on, as the user sees it, when there was one to choose.
    #[serde(default)]
    pub on: Option<String>,
    /// The one its launcher runs on, which this machine has not: its default one is taken.
    #[serde(default)]
    pub missing: Option<String>,
}

impl Runs {
    /// The accounts of the tree it starts.
    pub fn tree(&self) -> TreeAccounts {
        let mut tree = TreeAccounts::default();
        for (provider, account) in &self.names {
            tree.set(provider, account);
        }
        tree
    }
}

/// What the answer of a launch on `machine` (this one when none is said) says of its account, `on`
/// and `missing` as [`Runs`] has them: nothing when there was none to choose.
pub fn ran(on: Option<&str>, missing: Option<&str>, machine: Option<&str>) -> String {
    let machine = machine.unwrap_or("this machine");
    match (on, missing) {
        (None, _) => String::new(),
        (Some(on), None) => format!(" It runs on the account {on}."),
        (Some(on), Some(missing)) => format!(
            " It runs on the account {on}, the default one there: {machine} has no account \
             {missing}, which you run on."
        ),
    }
}

/// The account of each program what `agent` launches here runs on, by its first name.
pub fn followed_here(daemon: &Daemon, agent: &Agent) -> BTreeMap<String, String> {
    let tree = crate::agents::launches_on(daemon, agent);
    let programs = providers::PROVIDERS.iter();
    programs
        .map(|of| (of.name.to_owned(), counted(tree.on(of.name))))
        .collect()
}

/// Those of them the user chose for `agent`, which another machine follows where it has them: the one
/// a bot's settings name, and for a session one that is not this machine's default. With the others,
/// that machine's own default is taken.
pub fn chosen_for(daemon: &Daemon, agent: &Agent) -> BTreeMap<String, String> {
    if let Some(bot) = crate::bots::of_record(daemon, &agent.id) {
        let own = bot.account.map(|account| (agent.provider.clone(), account));
        return own.into_iter().collect();
    }
    let settings = Settings::load(&daemon.paths).unwrap_or_default();
    let mut chosen = followed_here(daemon, agent);
    chosen.retain(|provider, account| settings.active_account(provider) != account);
    chosen
}

/// What an agent's launch of `asked` in `project` runs on here: the account it `named`, of its own
/// program and refused with why when it cannot run there, else the one it `follows`, else the default
/// one. The one code for a session and a child, from here and from another machine.
pub fn for_launch(
    daemon: &Daemon,
    project: &flottille_core::project::Project,
    asked: providers::Asked,
    follows: &BTreeMap<String, String>,
    named: Option<&str>,
) -> Result<Runs, String> {
    let settings = Settings::load(&daemon.paths)?;
    let known = |provider: &str, name: &str| {
        let added = settings.added_accounts(provider);
        name == DEFAULT_ACCOUNT || added.iter().any(|account| account.name == name)
    };
    let mut runs = Runs::default();
    let mut missing = BTreeMap::new();
    for provider in providers::PROVIDERS {
        let of = provider.name;
        let follows = follows.get(of);
        let there = follows.filter(|name| known(of, name)).map(String::as_str);
        if let Some(gone) = follows.filter(|_| there.is_none()) {
            missing.insert(of, gone.clone());
        }
        let name = there.unwrap_or_else(|| settings.active_account(of));
        runs.names.insert(of.to_owned(), name.to_owned());
    }
    let provider = match &asked.provider {
        Some(name) => providers::get(name).ok_or_else(|| {
            let programs = providers::ready(daemon);
            let programs: Vec<String> = programs.iter().map(|of| of.name.to_owned()).collect();
            no_program(name, None, &programs, &to_name(daemon))
        })?,
        None => {
            providers::choose_on(daemon, project, asked.clone(), &runs.tree())
                .map_err(|failure| failure.message)?
                .0
        }
    };
    let accounts = seen(daemon, provider, &settings);
    let named = named.map(str::trim).filter(|named| !named.is_empty());
    if let Some(named) = named {
        // The name it is shown by first: it is the one the user says.
        let found = accounts
            .iter()
            .find(|(_, account)| same(&account.name, named))
            .or_else(|| accounts.iter().find(|(key, _)| same(key, named)));
        let Some((key, _)) = found else {
            let names: Vec<&str> = accounts.iter().map(|(_, of)| of.name.as_str()).collect();
            return Err(format!(
                "{}{named}: its accounts are {}",
                not_there(provider),
                names.join(", ")
            ));
        };
        runs.names.insert(provider.name.to_owned(), key.clone());
    }
    let leave_out = match named {
        Some(_) => ". Without account, it runs on the usual one",
        None => "",
    };
    let on = &runs.names[provider.name];
    let shown = accounts.iter().find(|(key, _)| key == on);
    let shown = shown.map(|(_, account)| account.name.clone());
    // Never the reason a session of the user's is told, which names the account's folder.
    if cannot_run(&daemon.paths, provider.name, on).is_some() {
        let all: Vec<OfferedAccount> = accounts.iter().map(|(_, of)| of.clone()).collect();
        let ends = match named {
            Some(_) => leave_out.to_owned(),
            None => signed_in_said(provider.name, &all),
        };
        return Err(format!(
            "{}{} is signed out: the user signs in to it in Settings › Programs{ends}",
            signed_out(provider),
            shown.unwrap_or_default()
        ));
    }
    let (_, chosen) = providers::choose_on(daemon, project, asked, &runs.tree())
        .map_err(|failure| failure.message)?;
    if named.is_some() && crate::quota::spent(daemon, provider.name, on, chosen.model.as_ref()) {
        let until = crate::quota::spent_until(daemon, provider.name, on, chosen.model.as_ref());
        let until = match until.and_then(provider::reset_dated) {
            Some(when) => format!(", which resets {when}"),
            None => String::new(),
        };
        return Err(format!(
            "{}{} is at its usage limit{until}{leave_out}",
            signed_out(provider),
            shown.unwrap_or_default()
        ));
    }
    runs.missing = missing.remove(provider.name).filter(|_| named.is_none());
    runs.on = shown.filter(|_| named.is_some() || runs.missing.is_some() || accounts.len() > 1);
    Ok(runs)
}

/// The account a new session of `provider` starts on: the active one.
pub fn active(paths: &Paths, provider: &str) -> Result<String, Failure> {
    Settings::load(paths)
        .map(|settings| settings.active_account(provider).to_owned())
        .map_err(|error| Failure::new("invalid-config", error))
}

/// The accounts a new root and its tree start on: each provider's active one.
pub fn active_tree(paths: &Paths) -> Result<TreeAccounts, Failure> {
    Settings::load(paths)
        .map(|settings| all_active(&settings))
        .map_err(|error| Failure::new("invalid-config", error))
}

/// How the reasons an agent cannot run on its account start ([`folder`]).
fn not_there(provider: &Provider) -> String {
    format!("this machine has no {} account named ", provider.title)
}

fn signed_out(provider: &Provider) -> String {
    format!("this machine's {} account ", provider.title)
}

/// How the line of an agent whose sign-in expired on an account the user added starts.
fn expired_on(provider: &Provider) -> String {
    format!("{}'s login expired on the account ", provider.title)
}

/// What says that the sign-in of `account` expired: `said`, the provider's own line, which is the first
/// account's; for another one, its name and its own command.
pub fn expired(paths: &Paths, provider: &Provider, account: &str, said: &str) -> String {
    let folder = folder_of(paths, provider, Some(account)).ok().flatten();
    match folder {
        Some(folder) => format!(
            "{}{account}: sign in again (run {})",
            expired_on(provider),
            provider.accounts.how(Some(&folder))
        ),
        None => said.to_owned(),
    }
}

/// Whether `reason` is one of those.
pub fn is_reason(reason: &str) -> bool {
    providers::PROVIDERS.iter().any(|provider| {
        let starts = [
            not_there(provider),
            signed_out(provider),
            expired_on(provider),
        ];
        starts.iter().any(|start| reason.starts_with(start))
    })
}

/// How the reason of one signed out ends, for a session.
pub const START_AGAIN: &str = "then start the session again";

/// The folder an agent of `provider` on `account` runs with: `None` for the first account (and an
/// agent of before), which runs as the program does on its own. Why it cannot start when this machine
/// has no account of that name, or that account is not signed in here.
pub fn folder(
    paths: &Paths,
    provider: &Provider,
    account: Option<&str>,
) -> Result<Option<PathBuf>, String> {
    let Some(folder) = folder_of(paths, provider, account)? else {
        return Ok(None);
    };
    match provider.accounts.signed_in(&folder) {
        true => Ok(Some(folder)),
        false => Err(format!(
            "{}{} is not signed in: sign in to it in a terminal ({}), {START_AGAIN}",
            signed_out(provider),
            account.unwrap_or_default(),
            provider.accounts.how(Some(&folder))
        )),
    }
}

/// The same, signed in or not.
pub fn folder_of(
    paths: &Paths,
    provider: &Provider,
    account: Option<&str>,
) -> Result<Option<PathBuf>, String> {
    let Some(name) = account.filter(|name| !name.is_empty() && *name != DEFAULT_ACCOUNT) else {
        return Ok(None);
    };
    let settings = Settings::load(paths)?;
    let added = settings.added_accounts(provider.name);
    let Some(account) = added.iter().find(|a| a.name == name) else {
        return Err(format!(
            "{}{name}: add it in Settings, Programs, and sign in to it",
            not_there(provider)
        ));
    };
    Ok(Some(account.folder.clone()))
}

/// Why an agent of `provider` cannot run on `account` now, `None` when it can: exactly what stops a
/// session from starting there ([`folder`]). The first account is never refused for want of a
/// sign-in file: the program may be signed in where the daemon cannot look (the macOS Keychain, a
/// cloud's own credentials), or need none (`docs/agents.md`, "Which programs"); only an added
/// account's file says whether it is.
pub fn cannot_run(paths: &Paths, provider: &str, account: &str) -> Option<String> {
    folder(paths, providers::get(provider)?, Some(account)).err()
}

/// Whether the first account of `provider` shows a sign-in: its file is there, or something else
/// signs it in (a variable of the environment).
fn first_shows_sign_in(provider: &Provider) -> bool {
    let keeps = &provider.accounts;
    providers::overridden(provider).is_some()
        || has_key(provider)
        || keeps
            .first_folder()
            .is_some_and(|folder| keeps.signed_in(&folder))
}

/// The account a turn is counted on: `account`, the first one when nothing says it (an agent of
/// before).
pub fn counted(account: Option<&str>) -> String {
    account
        .filter(|account| !account.is_empty())
        .unwrap_or(DEFAULT_ACCOUNT)
        .to_owned()
}

/// The account `agent` runs on, so counted.
pub fn of(agent: &Agent) -> String {
    counted(agent.account_on(&agent.provider))
}

/// The account of `agent` as its line and its page give it: `null` for an agent of before the first
/// provider that had some.
pub fn shown(agent: &Agent) -> Value {
    match agent.provider == FIRST_WITH_ACCOUNTS {
        true => json!(agent.account),
        false => json!(of(agent)),
    }
}

/// `agent` as every answer that gives one gives it, its account the one it runs on ([`shown`]).
pub fn to_json(agent: &Agent) -> Value {
    let mut said = agent.to_json();
    said["account"] = shown(agent);
    said
}

/// The one an agent ran on before its last change.
pub fn of_former(former: &Former) -> String {
    counted(former.account_there())
}

/// Names the first account of each provider in what a build from before it had any kept of it: the
/// daemon's start.
pub fn name_first(store: &flottille_core::store::Store) -> flottille_core::Result<()> {
    for provider in providers::PROVIDERS {
        store.name_first_account(provider.name, DEFAULT_ACCOUNT)?;
    }
    Ok(())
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
    let Some(keeps) = keeps(&provider) else {
        return Err(no_provider(&provider));
    };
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
            // Whose folder it is already, whichever the program.
            let settings = Settings::load(&daemon.paths)
                .map_err(|error| Failure::new("invalid-config", error))?;
            let taken = providers::PROVIDERS
                .iter()
                .flat_map(|other| {
                    let accounts = all(other.name, &other.accounts, &settings).into_iter();
                    accounts.map(move |account| (other, account.name, account.folder))
                })
                .find(|(_, _, other)| other.as_deref().is_some_and(|o| real(o) == folder));
            let shown = daemon
                .read(|store| store.shown_accounts(&provider))
                .map_err(|error| Failure::new("unavailable", error.to_string()))?;
            let added = name.clone();
            let changed = edit(&daemon.paths, &provider, |settings| {
                if let Some(why) = provider::refuse_account(&settings.added, &name, &folder) {
                    return Err(Failure::refused(why));
                }
                // One the file no longer names shows nothing.
                let there =
                    |of: &str| of == DEFAULT_ACCOUNT || settings.added.iter().any(|a| a.name == of);
                if shown
                    .iter()
                    .any(|(of, shown)| there(of) && same(shown, &name))
                {
                    return Err(Failure::refused(format!(
                        "there is an account shown as {name} already"
                    )));
                }
                if let Some((of, other, _)) = &taken {
                    let of = match of.name == provider {
                        true => String::new(),
                        false => format!(" of {}", of.title),
                    };
                    return Err(Failure::refused(format!(
                        "{} is the folder of the account {other}{of} already: each account has a \
                         folder of its own",
                        folder.display()
                    )));
                }
                // Made when it is not there: a program may refuse to sign in to one that is not.
                std::fs::DirBuilder::new()
                    .recursive(true)
                    .mode(0o700)
                    .create(&folder)
                    .map_err(|error| {
                        let folder = folder.display();
                        Failure::refused(format!("{folder} could not be made: {error}"))
                    })?;
                // A folder removed before is an account's again.
                settings
                    .removed_folders
                    .retain(|removed| real(removed) != folder);
                settings.added.push(Account { name, folder });
                Ok(true)
            })?;
            // What was kept of one of its name the file named before is not its own.
            forget(daemon, &provider, &added)?;
            changed
        }
        "provider.remove_account" => {
            if name == DEFAULT_ACCOUNT {
                let program = keeps.command.split(' ').next().unwrap_or_default();
                return Err(Failure::refused(format!(
                    "the first account stays: it is the folder `{program}` uses on its own"
                )));
            }
            // Its folder would leave the gate's guard while a session still signs in from it. The
            // check and the removal are one step under the store's lock, which an agent made
            // takes to be written: none starts on it in between.
            let paths = daemon.paths.clone();
            daemon
                .write(|store| {
                    // At rest and about to go elsewhere, one runs on the account it leaves no more.
                    let uses = |agent: &Agent, next: Option<&Next>| {
                        let goes_to = |next: &Next| {
                            next.provider.as_deref().unwrap_or(&agent.provider) == provider
                                && next.account == name
                        };
                        let leaves = agent.state == AgentState::Idle
                            && next.is_some_and(|next| {
                                let to = next.provider.as_deref().unwrap_or(&agent.provider);
                                !goes_to(next)
                                    && providers::get(to).is_some_and(|to| {
                                        crate::places::can_run(&paths, to, &next.account)
                                    })
                            });
                        (agent.account_on(&provider) == Some(name.as_str()) && !leaves)
                            || next.is_some_and(goes_to)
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
                    // Of its own provider alone: with the others it follows the active one.
                    for bot in store.bot_records()? {
                        let next = store.next(&bot.id)?;
                        let settings = store.bot(&bot.id)?;
                        let named = settings
                            .as_ref()
                            .is_some_and(|bot| bot.account.as_deref() == Some(name.as_str()));
                        if !bot.state.is_final()
                            && bot.provider == provider
                            && (named || uses(&bot, next.as_ref()))
                        {
                            let of = settings.map(|bot| bot.name).unwrap_or_default();
                            bots.push(format!("{} ({of})", bot.id));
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
            crate::quota::account_removed(daemon, &provider, &name);
            crate::sign_in::account_removed(&provider, &name);
            forget(daemon, &provider, &name)?;
            true
        }
        _ => edit(&daemon.paths, &provider, |settings| {
            if name != DEFAULT_ACCOUNT && !settings.added.iter().any(|a| a.name == name) {
                return Err(no_account(&name));
            }
            let chosen = (name != DEFAULT_ACCOUNT).then_some(name);
            if settings.active == chosen {
                return Ok(false);
            }
            settings.active = chosen;
            Ok(true)
        })?,
    };
    reread();
    let settings =
        Settings::load(&daemon.paths).map_err(|error| Failure::new("invalid-config", error))?;
    answered(daemon, &provider, &settings, changed)
}

/// Drops what is kept of the account `name` of `provider`: its shown name and its limits.
fn forget(daemon: &Daemon, provider: &str, name: &str) -> Result<(), Failure> {
    providers::forget_limits(daemon, provider, Some(name));
    daemon
        .write(|store| {
            store.forget_account(provider, name)?;
            Ok(((), None))
        })
        .map_err(|error| Failure::new("unavailable", error.to_string()))
}

/// Removes the account `name` of `provider`: its folder is kept among the removed ones, which the
/// gate keeps guarding, since its sign-in may still be there.
fn remove(paths: &Paths, provider: &str, name: &str) -> Result<bool, Failure> {
    edit(paths, provider, |settings| {
        let Some(at) = settings.added.iter().position(|a| a.name == name) else {
            return Err(no_account(name));
        };
        let gone = settings.added.remove(at);
        if !settings.removed_folders.contains(&gone.folder) {
            settings.removed_folders.push(gone.folder);
        }
        if settings.active.as_deref() == Some(name) {
            settings.active = None;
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
    change: impl FnOnce(&mut Accounts) -> Result<bool, Failure>,
) -> Result<bool, Failure> {
    let mut refused = None;
    let changed = providers::edit_judge(paths, |before, document| {
        let mut settings = before.accounts.get(provider).cloned().unwrap_or_default();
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
        match &settings.active {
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
        if settings.added.is_empty() {
            table.remove("accounts");
        } else {
            let mut accounts = toml_edit::ArrayOfTables::new();
            for account in &settings.added {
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

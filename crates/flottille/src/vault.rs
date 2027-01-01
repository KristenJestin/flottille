//! The vault (`docs/vault.md`): the user's secrets, kept by the operating system's keyring, that
//! agents use through Flottille's tools and never see. The store keeps the entries' metadata;
//! a secret goes from a client to the keyring, and from the keyring to where a tool puts it,
//! never back out: no method, tool, event, log nor error says one. Every value is masked in what
//! the daemon stores and shows (`secrets::add_vault_value`).

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use flottille_core::approval::{BETWEEN_TURNS, RequestState};
use flottille_core::paths::Paths;
use flottille_core::project::{Project, valid_name};
use flottille_core::secrets::{self, VAULT_SHORTEST};
use flottille_core::store::{Store, now_ms};
use flottille_core::vault::{self as uses, Entry, use_said, use_stops, uses_said};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::daemon::Daemon;
use crate::deliveries;
use crate::keyring::Trouble;
use crate::mcp::{Grant, Outcome, arguments};
use crate::projects::Failure;

/// The file of the daemon's configuration folder that chooses the keyring: `backend = "memory"`
/// keeps the secrets in the daemon's memory, for the tests, which must never reach the user's
/// own keyring; a build for users refuses it (`Keyring::chosen`). A file, not a variable: an agent sets the environment of what it runs, never the
/// daemon's configuration.
const CHOICE: &str = "keyring.toml";

/// The attribute every item of Flottille's has in the keyring, and the one naming its entry.
const APPLICATION: (&str, &str) = ("application", "flottille");
const ENTRY: &str = "flottille-entry";
/// The attribute naming the feature of a feature's key (`docs/vault.md`, "Feature keys").
const FEATURE: &str = "flottille-feature";

/// One item of Flottille's in the keyring: an entry of the vault, or the key of a feature.
#[derive(Clone, Copy)]
pub(crate) enum Item<'a> {
    Entry(&'a str),
    Feature(&'a str),
}

impl Item<'_> {
    fn attributes(&self) -> [(&str, &str); 2] {
        match self {
            Item::Entry(name) => [APPLICATION, (ENTRY, name)],
            Item::Feature(feature) => [APPLICATION, (FEATURE, feature)],
        }
    }

    fn label(&self) -> String {
        match self {
            Item::Entry(name) => format!("Flottille: {name}"),
            Item::Feature(feature) => format!("Flottille: key of {feature}"),
        }
    }

    /// Its key in the memory keyring: a feature is `<kind>:<…>`, and an entry's name never holds
    /// a `:`, so neither is taken for the other.
    fn kept(&self) -> &str {
        match self {
            Item::Entry(name) => name,
            Item::Feature(feature) => feature,
        }
    }
}

/// The writes in progress, one lock per entry name: a Save, a removal and a share each check
/// what the vault holds, await the keyring, then write the store, and two of them on one name
/// would interleave (a share that saw no entry overwriting the one the user just saved).
static WRITES: std::sync::LazyLock<Mutex<HashMap<String, std::sync::Arc<tokio::sync::Mutex<()>>>>> =
    std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));

/// Waits until no other write of the entry `name` is in progress; it is this one's until the
/// guard is dropped.
pub(crate) async fn writing(name: &str) -> tokio::sync::OwnedMutexGuard<()> {
    let lock = {
        let mut writes = WRITES.lock().unwrap();
        // A lock no write holds nor waits for is forgotten: the map keeps the names in use only.
        writes.retain(|_, lock| std::sync::Arc::strong_count(lock) > 1);
        writes.entry(name.to_owned()).or_default().clone()
    };
    lock.lock_owned().await
}

/// As [`writing`], of each of `names`, taken in one order so that two writes of the same two
/// names never wait for each other.
async fn writing_all(names: &[&str]) -> Vec<tokio::sync::OwnedMutexGuard<()>> {
    let mut names = names.to_vec();
    names.sort_unstable();
    names.dedup();
    let mut guards = Vec::new();
    for name in names {
        guards.push(writing(name).await);
    }
    guards
}

/// Where the secrets are.
pub enum Keyring {
    /// The user's own (`keyring.rs`): the Secret Service of the session, or the Keychain.
    Os,
    /// The daemon's memory: lost when it stops. Its file is read again at each use: `locked =
    /// true` there plays a locked keyring, its table `kept` (name = secret) the secrets a keyring
    /// held before the daemon started, for the tests.
    Memory {
        kept: Mutex<HashMap<String, String>>,
        file: PathBuf,
    },
}

/// What a locked keyring answers: nothing waits for the user to unlock it. For whoever reads it,
/// an agent or the command line, who may not know what a keyring is: what it is, that it is
/// locked, and the way that works on any desktop (a save from the window asks for the password,
/// `Keyring::unlock`).
pub const LOCKED: &str = "your computer's password store is locked: open Flottille's window, \
                          Settings, Vault, and save an entry there, which asks for the store's \
                          password; then try again";

/// What the window's own save says when its prompt was dismissed (`unlock: true`): its user is
/// already in the window.
pub const STILL_LOCKED: &str =
    "Your computer's password store is still locked. Save again and give its password.";

/// What a keyring that does not answer within `SECRET_WAIT` says, whatever it was asked.
pub const NO_ANSWER: &str = "your computer's password store did not answer in time";

impl Keyring {
    /// The keyring the configuration chooses: the system's unless the tests' file says otherwise.
    pub fn open(paths: &Paths) -> Keyring {
        let (keyring, said) = Self::chosen(paths.config.join(CHOICE), cfg!(debug_assertions));
        if let Some(said) = said {
            eprintln!("flottille daemon: {said}");
        }
        keyring
    }

    /// The keyring `file` chooses, and what the daemon says of it. The memory is a test
    /// build's alone (`cargo test` builds without optimisation, a release with): a user's file
    /// that asks for it would keep their secrets in plain text, in its table `kept`.
    fn chosen(file: PathBuf, test_build: bool) -> (Keyring, Option<String>) {
        match setting(&file, "backend").as_deref() {
            Some("memory") if !test_build => {
                let said = format!(
                    "{} asks for the memory keyring, which only a test build has: the system's \
                     keyring is used, and no secret is read from that file",
                    file.display()
                );
                (Keyring::Os, Some(said))
            }
            Some("memory") => {
                let said = format!(
                    "the vault's keyring is the daemon's memory ({}): its secrets are lost when \
                     it stops",
                    file.display()
                );
                let keyring = Keyring::Memory {
                    kept: Mutex::new(HashMap::new()),
                    file,
                };
                (keyring, Some(said))
            }
            _ => (Keyring::Os, None),
        }
    }

    /// The memory's map, or `LOCKED` when its file says so.
    fn memory<'a>(
        kept: &'a Mutex<HashMap<String, String>>,
        file: &Path,
    ) -> Result<std::sync::MutexGuard<'a, HashMap<String, String>>, String> {
        if setting(file, "locked").as_deref() == Some("true") {
            return Err(LOCKED.to_owned());
        }
        Ok(kept.lock().unwrap())
    }

    async fn store(&self, name: &str, secret: &str) -> Result<(), String> {
        self.store_item(Item::Entry(name), secret).await
    }

    pub(crate) async fn store_item(&self, item: Item<'_>, secret: &str) -> Result<(), String> {
        let name = item.kept();
        match self {
            Keyring::Memory { kept, file } => {
                // An await, as the system's keyring's call over D-Bus is: two writes that
                // overlap there overlap here too.
                tokio::task::yield_now().await;
                if refuses_a_store(file) {
                    return Err("the keyring refused to store it".to_owned());
                }
                Self::memory(kept, file)?.insert(name.to_owned(), secret.to_owned());
                Ok(())
            }
            Keyring::Os => {
                let secret = crate::keyring::Secret::Text(secret);
                let keyring = os().await?;
                keyring
                    .store(&item.label(), &item.attributes(), secret, true)
                    .await
                    .map_err(said)
            }
        }
    }

    /// Asks the keyring to unlock: the system's shows its own prompt and this waits for the
    /// user's answer. Only for a write the user makes from the window, who is there to answer;
    /// every other write is answered `LOCKED` at once.
    async fn unlock(&self) -> Result<(), String> {
        match self {
            Keyring::Memory { file, .. } => {
                fake_unlock(file);
                Ok(())
            }
            Keyring::Os => os().await?.unlock().await.map_err(said),
        }
    }

    /// Why no secret can be read now, if none can: the keyring is locked, absent or silent. Never
    /// asks for a password, and waits `SECRET_WAIT` at most.
    pub async fn unreadable(&self) -> Option<String> {
        let looked = async {
            match self {
                Keyring::Memory { file, .. } => {
                    (setting(file, "locked").as_deref() == Some("true")).then(|| LOCKED.to_owned())
                }
                Keyring::Os => match os().await {
                    Err(why) => Some(why),
                    Ok(keyring) => match keyring.is_locked().await {
                        Ok(true) => Some(LOCKED.to_owned()),
                        Ok(false) => None,
                        Err(error) => Some(said(error)),
                    },
                },
            }
        };
        tokio::time::timeout(SECRET_WAIT, looked)
            .await
            .unwrap_or_else(|_| Some(NO_ANSWER.into()))
    }

    /// The secret of `name`, or `LOCKED` at once: a locked item is never read, which would ask
    /// the user to unlock it and wait.
    async fn read(&self, name: &str) -> Result<Option<String>, String> {
        self.read_item(Item::Entry(name)).await
    }

    pub(crate) async fn read_item(&self, item: Item<'_>) -> Result<Option<String>, String> {
        let name = item.kept();
        match self {
            Keyring::Memory { kept, file } => {
                // An await, as the system's keyring's search over D-Bus is.
                tokio::task::yield_now().await;
                Ok(Self::memory(kept, file)?
                    .get(name)
                    .cloned()
                    .or_else(|| held_before(file, name)))
            }
            Keyring::Os => {
                let found = os().await?.read(&item.attributes()).await.map_err(said)?;
                let Some(found) = found else {
                    return Ok(None);
                };
                String::from_utf8(found.to_vec())
                    .map(Some)
                    .map_err(|_| "the keyring holds a secret that is not text".to_owned())
            }
        }
    }

    async fn delete(&self, name: &str) -> Result<(), String> {
        self.delete_item(Item::Entry(name)).await
    }

    pub(crate) async fn delete_item(&self, item: Item<'_>) -> Result<(), String> {
        match self {
            Keyring::Memory { kept, file } => {
                if refuses(file, "fail_deletes") {
                    return Err("the keyring refused to delete it".to_owned());
                }
                Self::memory(kept, file)?.remove(item.kept());
                Ok(())
            }
            Keyring::Os => os().await?.delete(&item.attributes()).await.map_err(said),
        }
    }

    /// Makes the item `from` the item `to`, its secret as it is: on the system's keyring only its
    /// label and attributes are rewritten, the secret never read. `false` when there is no `from`.
    pub(crate) async fn move_item(&self, from: Item<'_>, to: Item<'_>) -> Result<bool, String> {
        match self {
            Keyring::Memory { kept, file } => {
                tokio::task::yield_now().await;
                let mut map = Self::memory(kept, file)?;
                let Some(secret) = map
                    .remove(from.kept())
                    .or_else(|| held_before(file, from.kept()))
                else {
                    return Ok(false);
                };
                map.insert(to.kept().to_owned(), secret);
                Ok(true)
            }
            Keyring::Os => {
                let keyring = os().await?;
                let (was, label) = (from.label(), to.label());
                keyring
                    .rename((&from.attributes(), &was), (&to.attributes(), &label))
                    .await
                    .map_err(said)
            }
        }
    }
}

/// Whether the configuration chooses the memory keyring, and this build is a test's: then a
/// client that keeps a key of its own has no keyring (the daemon's memory is not its), and keeps
/// it in a file as on a machine without one (`flottille remote pair`).
pub fn memory_chosen(paths: &Paths) -> bool {
    cfg!(debug_assertions)
        && setting(&paths.config.join(CHOICE), "backend").as_deref() == Some("memory")
}

/// For a test of a keyring that fails to store: `fail_stores = 2` in the memory keyring's file
/// refuses the next two stores, counting down in the file.
fn refuses_a_store(file: &Path) -> bool {
    refuses(file, "fail_stores")
}

/// The same for the count `key` of the memory keyring's file (`fail_deletes` for its deletes).
fn refuses(file: &Path, key: &str) -> bool {
    let Some(left) = setting(file, key)
        .and_then(|left| left.parse::<i64>().ok())
        .filter(|left| *left > 0)
    else {
        return false;
    };
    if let Ok(text) = std::fs::read_to_string(file)
        && let Ok(mut document) = text.parse::<toml_edit::DocumentMut>()
    {
        document[key] = toml_edit::value(left - 1);
        let _ = std::fs::write(file, document.to_string());
    }
    true
}

/// For a test of the keyring's prompt: each unlock asked is counted in the memory keyring's file
/// (`unlocks_asked`), and `unlock = "accepted"` there plays the user who unlocks it (`locked` is
/// then cleared); left out, the user dismisses the prompt and it stays locked.
fn fake_unlock(file: &Path) {
    let Ok(mut document) = std::fs::read_to_string(file)
        .unwrap_or_default()
        .parse::<toml_edit::DocumentMut>()
    else {
        return;
    };
    let asked = document
        .get("unlocks_asked")
        .and_then(|asked| asked.as_integer())
        .unwrap_or(0);
    document["unlocks_asked"] = toml_edit::value(asked + 1);
    if document.get("unlock").and_then(|said| said.as_str()) == Some("accepted") {
        document.remove("locked");
    }
    let _ = std::fs::write(file, document.to_string());
}

/// A key of the keyring's file, as text.
fn setting(file: &Path, key: &str) -> Option<String> {
    let document = std::fs::read_to_string(file)
        .ok()?
        .parse::<toml_edit::DocumentMut>()
        .ok()?;
    let item = document.get(key)?;
    item.as_str()
        .map(str::to_owned)
        .or_else(|| item.as_bool().map(|on| on.to_string()))
        .or_else(|| item.as_integer().map(|number| number.to_string()))
}

/// The secret of `name` in the table `kept` of the memory keyring's file.
fn held_before(file: &Path, name: &str) -> Option<String> {
    let document = std::fs::read_to_string(file)
        .ok()?
        .parse::<toml_edit::DocumentMut>()
        .ok()?;
    document.get("kept")?.get(name)?.as_str().map(str::to_owned)
}

async fn os() -> Result<crate::keyring::Open, String> {
    crate::keyring::Open::reached().await.map_err(said)
}

/// What a machine with no keyring says.
pub use crate::keyring::NONE as NO_KEYRING;

/// A keyring's failure in Flottille's words, which say what to do.
pub(crate) fn said(why: Trouble) -> String {
    match why {
        Trouble::Absent => NO_KEYRING.to_owned(),
        Trouble::Locked => LOCKED.to_owned(),
        Trouble::Withheld => "the Keychain keeps this secret from this build of Flottille, since \
                              another one saved it: remove the entry and save it again"
            .to_owned(),
        Trouble::Several(items) => format!("the keyring: {items} items are the same one"),
        Trouble::Other(why) => format!("the keyring: {why}"),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct List {
    project: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Set {
    name: String,
    /// Left out, an entry that exists keeps the secret the keyring holds: it is never read to do
    /// so, only the metadata is rewritten.
    secret: Option<String>,
    description: Option<String>,
    /// Its address, or the list of them; left out or empty, none.
    url: Option<Uses>,
    username: Option<String>,
    project: Option<String>,
    /// A use, when it is made from a feature: an entry bound to others refuses it; or the list of
    /// its uses, the user's own, which replaces them all (empty, it is unbound). Left out, an
    /// entry keeps the ones it has.
    #[serde(rename = "for")]
    bound: Option<Uses>,
    /// The user's group it is listed under; left out or empty, none.
    group: Option<String>,
    /// Its new name (#1935): its secret moves under it inside the daemon, and every feature that
    /// names it follows. Left out, empty or its name, it keeps its name.
    rename: Option<String>,
    /// The user is in front of the save (the window's): a locked keyring is asked to unlock,
    /// with its own prompt, and the secret written again once. Left out, a locked keyring is
    /// answered `LOCKED` at once: no write that no one watches waits for a human.
    #[serde(default)]
    unlock: bool,
}

/// What `for` says of an entry's uses, or `url` of its addresses: one text, or the list.
#[derive(Deserialize)]
#[serde(untagged)]
enum Uses {
    One(String),
    All(Vec<String>),
}

impl Uses {
    /// The texts it says, trimmed, each once, none empty.
    fn listed(self) -> Vec<String> {
        let all = match self {
            Uses::One(one) => vec![one],
            Uses::All(all) => all,
        };
        let mut listed: Vec<String> = Vec::new();
        for text in all.iter().map(|text| text.trim()).filter(|t| !t.is_empty()) {
            if !listed.iter().any(|kept| kept == text) {
                listed.push(text.to_owned());
            }
        }
        listed
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AskDismiss {
    ask: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ShareWith {
    name: String,
    /// The user's machine it goes to.
    machine: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FromFile {
    project: String,
    /// The file, by its path in the project.
    path: String,
    /// Left out, the name a launch that needs the file asks for (`travelled::entry_for`).
    name: Option<String>,
    /// Whether it takes the file again into the entry made of it before.
    #[serde(default)]
    replace: bool,
}

/// What a client that does not sign is answered for `vault.share`.
pub const NOT_SIGNED: &str = "sharing a vault entry is signed by the user's device: ask it with `flottille vault share`, or from the window's Settings, Vault";

/// `vault.merge`: `remove` folded into `keep` (#1935).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Merge {
    keep: String,
    remove: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Remove {
    name: String,
    /// The user confirmed what stops working: an entry bound to a feature that names it goes.
    #[serde(default)]
    confirmed: bool,
}

pub async fn call(
    daemon: std::sync::Arc<Daemon>,
    method: &str,
    params: Value,
) -> Result<Value, Failure> {
    let params = if params.is_null() { json!({}) } else { params };
    match method {
        "vault.list" => {
            let List { project } = serde_json::from_value(params)?;
            let entries = daemon.read(|store| store.vault_entries())?;
            // Said above the entries, which stay listed: only when there is one to be read.
            let unreadable = match entries.is_empty() {
                true => None,
                false => daemon.vault.unreadable().await,
            };
            let mut listed = json!({"entries": entries
                .iter()
                .filter(|entry| project.as_deref().is_none_or(|project| entry.seen_by(project)))
                .map(|entry| {
                    // The window offers no project Save would refuse (`bound_checked`).
                    let mut json = entry.to_json();
                    json["every_project_only"] = json!(entry.bound.iter().any(
                        |bound| crate::extensions::bound_given_to_server(&daemon, bound, &entry.name)
                            .unwrap_or(true)
                    ));
                    json
                })
                .collect::<Vec<_>>()});
            if let Some(why) = unreadable {
                listed["unreadable"] = json!(why);
            }
            Ok(listed)
        }
        "vault.set" => {
            // Whatever goes wrong is said without the secret the call carried.
            let given = params["secret"].as_str().unwrap_or_default().to_owned();
            set(&daemon, params, None).await.map_err(|failure| Failure {
                message: masked_of(&failure.message, &given),
                ..failure
            })
        }
        "vault.share" => {
            let ShareWith { name, machine } = serde_json::from_value(params)?;
            share(&daemon, &name, &machine).await
        }
        "vault.from_file" => {
            let FromFile {
                project,
                path,
                name,
                replace,
            } = serde_json::from_value(params)?;
            from_file(&daemon, &project, &path, name, replace).await
        }
        "vault.asks" => {
            let cursor: Option<String> = serde_json::from_value(params["cursor"].clone())?;
            crate::fits::made_place(cursor.as_deref())?;
            let open = daemon.read(asks)?.open;
            let mut listed = Vec::new();
            for ask in &open {
                listed.push(ask_said(&daemon, ask).await);
            }
            let page = crate::fits::page(
                listed,
                cursor.as_deref(),
                |ask| crate::fits::made_at(ask["ask"].as_u64().unwrap_or(0), ""),
                Value::clone,
            );
            Ok(crate::fits::answer("asks", page))
        }
        "vault.merge" => {
            let Merge { keep, remove } = serde_json::from_value(params)?;
            merge(&daemon, &keep, &remove, None).await
        }
        "vault.ask_dismiss" => {
            let AskDismiss { ask } = serde_json::from_value(params)?;
            let request = open_ask(&daemon, ask)?;
            answered(&daemon, &request, Answer::Dismissed);
            Ok(json!({"dismissed": request.to_json()}))
        }
        "vault.ask_accept" => {
            // The link given with a leave to follow is said in nothing that goes wrong.
            let given: crate::follows::Given = serde_json::from_value(params)?;
            let ask = given.ask;
            let request = open_ask(&daemon, ask)?;
            if let Some(follow) = &request.follow {
                let (agent, name) = (&request.agent, &request.name);
                let name = crate::follows::accepted(&daemon, agent, name, follow, given).await?;
                // Answered from another device while its link was read: told once.
                if open_ask(&daemon, ask).is_ok() {
                    answered(&daemon, &request, Answer::Followed(&name));
                }
                return Ok(json!({"followed": name}));
            }
            match (request.proposal.as_deref(), &request.merging) {
                (Some("remove"), _) => {
                    let removed = remove(&daemon, &request.name, None, Some(&request)).await?;
                    return Ok(json!({"removed": removed.to_json()}));
                }
                (Some("merge"), Some(other)) => {
                    return merge(&daemon, &request.name, other, Some(ask)).await;
                }
                _ => {}
            }
            let Some(edit) = request.edit.as_ref().and_then(Value::as_object) else {
                return Err(Failure::refused(format!(
                    "the request #{ask} asks for a new entry: it is answered by saving that \
                     entry, from its form"
                )));
            };
            // The entry as it is now, each field the agent proposed changed: the user's own Save
            // of it, its checks included, its secret kept. An entry removed meanwhile has no
            // secret to keep, and Save refuses to make it anew.
            let mut params = json!({"name": request.name});
            if let Some(entry) = daemon
                .read(|store| store.vault_entries())?
                .into_iter()
                .find(|entry| entry.name == request.name)
            {
                params = json!({"name": entry.name, "description": entry.description,
                    "url": entry.urls, "username": entry.username, "project": entry.project,
                    "for": entry.bound, "group": entry.group});
            }
            for (field, change) in edit {
                // The name changed is a rename of the entry, which keeps its own until then.
                let field = match field.as_str() {
                    "name" => "rename",
                    field => field,
                };
                params[field] = change["after"].clone();
            }
            set(&daemon, params, Some(ask)).await
        }
        "vault.remove" => {
            let Remove { name, confirmed } = serde_json::from_value(params)?;
            let removed = remove(&daemon, &name, Some(confirmed), None).await?;
            Ok(json!({"removed": removed.to_json()}))
        }
        method => Err(Failure::new(
            "unknown-method",
            format!("unknown method `{method}`"),
        )),
    }
}

/// Removes the entry `name` and its secret: the user's own removal (`confirmed` said whether they
/// confirmed what stops working), or the Accept of an agent's proposal to remove it
/// (`accepting`), refused while a feature names it, which is answered as accepted.
async fn remove(
    daemon: &std::sync::Arc<Daemon>,
    name: &str,
    confirmed: Option<bool>,
    accepting: Option<&Ask>,
) -> Result<Entry, Failure> {
    let _writing = writing(name).await;
    let entries = daemon.read(|store| store.vault_entries())?;
    let Some(entry) = entries.iter().find(|entry| entry.name == name) else {
        return Err(Failure::new(
            "not-found",
            format!("the vault has no entry {name}"),
        ));
    };
    if let Some(request) = accepting {
        // Read again under the lock: a save in between answered it.
        open_ask(daemon, request.number)?;
        let naming = crate::extensions::naming(daemon, name).map_err(|why| {
            Failure::refused(format!(
                "whether a connection names the vault entry {name} cannot be told ({why}): it \
                 is not removed"
            ))
        })?;
        if !naming.is_empty() {
            return Err(Failure::refused(format!(
                "the vault entry {name} is used by {}: have it name another entry first, then \
                 accept again",
                said_together(&naming)
            )));
        }
    }
    for bound in entry.bound.iter().filter(|_| confirmed == Some(false)) {
        let said = use_said(bound).unwrap_or_else(|| bound.clone());
        let stops = use_stops(bound).unwrap_or_else(|| "that it stops working".into());
        match named_by(daemon, bound, name) {
            Ok(false) => {}
            Ok(true) => {
                return Err(Failure::refused(format!(
                    "the vault entry {name} is bound to {said}, which names it: removing it \
                     means {stops}; have it name another entry first, or confirm the removal"
                )));
            }
            // An unreadable file cannot say the entry is not named: the guard holds.
            Err(why) => {
                return Err(Failure::refused(format!(
                    "the vault entry {name} is bound to {said}, and whether it names it cannot \
                     be told ({why}): removing it may mean {stops}; mend the file, or confirm \
                     the removal"
                )));
            }
        }
    }
    // The secret first: a keyring that refuses (locked) leaves the entry whole, to be removed
    // again once it is unlocked.
    daemon.vault.delete(name).await.map_err(unavailable)?;
    // An accepted connection's write checks the entries it names are there, then writes: the
    // entry goes before or after, never between (`requests::write`).
    let removed =
        crate::extensions::between_writes(|| daemon.write(|store| store.remove_vault_entry(name)))?;
    let Some(removed) = removed else {
        return Err(Failure::new(
            "not-found",
            format!("the vault has no entry {name}"),
        ));
    };
    retool(daemon);
    if let Some(request) = accepting {
        answered(daemon, request, Answer::Accepted(&removed));
    }
    Ok(removed)
}

/// Sentences named together, the last after `and`.
fn said_together(said: &[String]) -> String {
    match said.split_last() {
        None => String::new(),
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
    }
}

/// `vault.merge`: the entry `remove` folded into `keep`, the user's own or the Accept of an
/// agent's proposal (`accepting`): `keep` gains its URLs and its uses, and, when it has none, its
/// group and its description; each feature that names `remove` names `keep`; then `remove` and its
/// secret go. `keep`'s secret is kept; whether the two were the same is said, never either. All
/// of it or nothing.
async fn merge(
    daemon: &std::sync::Arc<Daemon>,
    keep: &str,
    remove: &str,
    accepting: Option<u64>,
) -> Result<Value, Failure> {
    if keep == remove {
        return Err(Failure::refused(format!(
            "an entry is merged into another: {keep} is both"
        )));
    }
    let _writing = writing_all(&[keep, remove]).await;
    if let Some(number) = accepting {
        open_ask(daemon, number).map_err(|_| {
            Failure::refused(format!(
                "the request #{number} was answered meanwhile: nothing is changed"
            ))
        })?;
    }
    let entries = daemon.read(|store| store.vault_entries())?;
    let found = |name: &str| {
        entries
            .iter()
            .find(|entry| entry.name == name)
            .cloned()
            .ok_or_else(|| Failure::new("not-found", format!("the vault has no entry {name}")))
    };
    let (kept, gone) = (found(keep)?, found(remove)?);
    let mut merged = kept.clone();
    for url in &gone.urls {
        if !merged.urls.contains(url) {
            merged.urls.push(url.clone());
        }
    }
    for bound in &gone.bound {
        if !merged.bound.contains(bound) {
            merged.bound.push(bound.clone());
        }
    }
    if merged.group.is_none() {
        merged.group = gone.group.clone();
    }
    if merged.description.is_none() {
        merged.description = gone.description.clone();
    }
    merged.project = checked(
        daemon,
        keep,
        merged.project.clone(),
        &merged.bound,
        &merged.urls,
    )?;
    merged.updated_at = now_ms();
    let read = |name: &'static str, entry: &str| {
        let entry = entry.to_owned();
        async move {
            daemon
                .vault
                .read(&entry)
                .await
                .map_err(unavailable)?
                .map(zeroize::Zeroizing::new)
                .ok_or_else(|| {
                    Failure::refused(format!(
                        "the keyring holds no secret for the vault entry {entry} ({name}): set it \
                         again"
                    ))
                })
        }
    };
    let kept_secret = read("kept", keep).await?;
    let gone_secret = read("removed", remove).await?;
    let same = kept_secret == gone_secret;
    daemon.write(|store| store.replace_vault_entry(remove, &merged))?;
    let undo_store = || {
        let undone = daemon.write(|store| {
            store.put_vault_entry(&kept)?;
            store.put_vault_entry(&gone)
        });
        if let Err(error) = undone {
            eprintln!(
                "flottille daemon: the merge of {remove} into {keep} is half undone: {error}"
            );
        }
    };
    if let Err(why) = daemon.vault.delete(remove).await {
        undo_store();
        return Err(unavailable(why));
    }
    if let Err(failure) = crate::extensions::entry_renamed(daemon, remove, keep).await {
        if let Err(why) = daemon.vault.store(remove, &gone_secret).await {
            eprintln!("flottille daemon: the secret of {remove} could not be put back: {why}");
        }
        undo_store();
        return Err(failure);
    }
    retool(daemon);
    let open = daemon
        .read(asks)
        .map(|state| state.open)
        .unwrap_or_default();
    for request in open.iter().filter(|r| r.follow.is_none() && r.name == keep) {
        let answer = match accepting == Some(request.number) {
            true => Answer::Accepted(&merged),
            false => Answer::Set(&merged),
        };
        answered(daemon, request, answer);
    }
    Ok(json!({"kept": merged.to_json(), "removed": remove, "same_secret": same}))
}

/// Save of an entry: the user's form, `flottille vault set` and `edit`, or the Accept of the
/// agent's proposal `accepting`, which is answered as accepted.
async fn set(
    daemon: &std::sync::Arc<Daemon>,
    params: Value,
    accepting: Option<u64>,
) -> Result<Value, Failure> {
    if !params["secret"].is_string() && !params["secret"].is_null() {
        return Err(Failure::new("invalid-params", "the secret is a text"));
    }
    let asked: Set = serde_json::from_value(params)?;
    let renaming = asked
        .rename
        .as_deref()
        .map(str::trim)
        .filter(|new| !new.is_empty() && *new != asked.name)
        .map(str::to_owned);
    for name in std::iter::once(&asked.name).chain(&renaming) {
        if !valid_name(name) {
            return Err(Failure::refused(format!(
                "an entry's name is letters, digits, . _ and -, starting with a letter or a \
                 digit, 64 at most: {name} is not"
            )));
        }
    }
    if let Some(secret) = &asked.secret
        && secret.chars().count() < VAULT_SHORTEST
    {
        return Err(Failure::refused(format!(
            "a secret is {VAULT_SHORTEST} characters at least: a shorter one could not be masked \
             without masking ordinary words"
        )));
    }
    let given = |text: Option<String>| {
        text.map(|text| text.trim().to_owned())
            .filter(|t| !t.is_empty())
    };
    // Trimmed first: an empty project is every project's, which no project has to load.
    let project = given(asked.project);
    let _writing = writing_all(
        &std::iter::once(asked.name.as_str())
            .chain(renaming.as_deref())
            .collect::<Vec<_>>(),
    )
    .await;
    // Accept read the entry before this lock: a save in between answered the proposal, and what
    // Accept read is not the entry any more. It writes nothing over that save.
    if let Some(number) = accepting {
        open_ask(daemon, number).map_err(|_| {
            Failure::refused(format!(
                "the request #{number} was answered meanwhile (the entry was saved): nothing \
                 is changed"
            ))
        })?;
    }
    let entries = daemon.read(|store| store.vault_entries())?;
    let existing = entries
        .iter()
        .find(|entry| entry.name == asked.name)
        .cloned();
    if let Some(new) = &renaming {
        let Some(existing) = &existing else {
            return Err(Failure::new(
                "not-found",
                format!("the vault has no entry {} to rename", asked.name),
            ));
        };
        rename_checked(existing, new, &entries)?;
    }
    if asked.secret.is_none() && existing.is_none() {
        return Err(Failure::refused(format!(
            "a new entry needs its secret: the vault has no entry {}",
            asked.name
        )));
    }
    // Which username was masked with the secret: an edit without a secret that changes it must
    // mask the new Basic form too.
    let username_was = existing.as_ref().and_then(|entry| entry.username.clone());
    // A copy of another machine's entry stays one while its secret is: a new secret makes it this
    // machine's own.
    let shared_from = existing
        .as_ref()
        .filter(|_| asked.secret.is_none())
        .and_then(|entry| entry.shared_from.clone());
    let before = existing.clone();
    let had = existing.map(|entry| entry.bound).unwrap_or_default();
    let bound = match asked.bound {
        None => had,
        Some(Uses::One(new)) => match given(Some(new)) {
            None => had,
            Some(new) if had.is_empty() => vec![new],
            Some(new) if had.contains(&new) => had,
            Some(_) => {
                return Err(Failure::refused(format!(
                    "the vault entry {} is bound to {}: change its uses from its form, or choose \
                     another name",
                    asked.name,
                    uses_said(&had)
                )));
            }
        },
        Some(all) => all.listed(),
    };
    let urls = asked.url.map(Uses::listed).unwrap_or_default();
    let project = checked(daemon, &asked.name, project, &bound, &urls)?;
    let username = given(asked.username);
    let open = daemon
        .read(asks)
        .map(|state| state.open)
        .unwrap_or_default();
    // The feature that asked for it reads it with its username: an entry without is of no use.
    if username.is_none()
        && open
            .iter()
            .any(|r| r.holds(&asked.name) && r.takes_username)
    {
        return Err(Failure::refused(format!(
            "the vault entry {} needs its username: the feature that asked for it signs in with \
             it",
            asked.name
        )));
    }
    let entry = Entry {
        name: renaming.clone().unwrap_or_else(|| asked.name.clone()),
        description: given(asked.description),
        urls,
        username,
        project,
        updated_at: now_ms(),
        bound,
        shared_from,
        group: given(asked.group),
    };
    if let Some(secret) = &asked.secret {
        // Masked before it is kept anywhere, so that nothing written after can hold it.
        mask_lines(secret, entry.file_use());
        secrets::add_vault_login(entry.username.as_deref(), secret);
        match daemon.vault.store(&entry.name, secret).await {
            Err(why) if why == LOCKED && asked.unlock => {
                daemon.vault.unlock().await.map_err(unavailable)?;
                daemon.vault.store(&entry.name, secret).await
            }
            stored => stored,
        }
        // The user in front of the window's save is not told to open the window.
        .map_err(|why| match asked.unlock && why == LOCKED {
            true => unavailable(STILL_LOCKED.to_owned()),
            false => unavailable(why),
        })?;
    } else if let Some(new) = &renaming {
        // The item moves under its new name: on the system's keyring its label and attributes
        // are rewritten, its secret never read.
        let moved = daemon
            .vault
            .move_item(Item::Entry(&asked.name), Item::Entry(new))
            .await
            .map_err(unavailable)?;
        if !moved {
            return Err(Failure::refused(format!(
                "the keyring holds no secret for the vault entry {}: set it again",
                asked.name
            )));
        }
    }
    if asked.secret.is_none() && entry.username.is_some() && entry.username != username_was {
        // The daemon reads the secret itself, to mask the new login: it goes nowhere else, and a
        // keyring that cannot be read (locked) leaves the edit as it is: the login is masked when
        // a tool uses the entry (`given`). A cleared username leaves no login form to mask.
        match daemon.vault.read(&entry.name).await {
            Ok(Some(secret)) => secrets::add_vault_login(entry.username.as_deref(), &secret),
            Ok(None) => {}
            Err(why) => eprintln!("flottille daemon: vault entry {}: {why}", entry.name),
        }
    }
    match (&renaming, &before) {
        (Some(_), Some(before)) => renamed(daemon, before, &entry, asked.secret.is_some()).await?,
        _ => {
            daemon.write(|store| store.put_vault_entry(&entry))?;
        }
    }
    retool(daemon);
    // However it was set, from the form its request opened or another way, what asked is told:
    // the agents whose project sees it.
    for request in open
        .iter()
        .filter(|r| r.follow.is_none() && (entry.name == r.name || r.name == asked.name))
    {
        let answer = match accepting == Some(request.number) {
            true => Answer::Accepted(&entry),
            false => Answer::Set(&entry),
        };
        answered(daemon, request, answer);
    }
    Ok(entry.to_json())
}

/// Refuses the new name `new` of the entry `entry`, among `entries`: a name taken, or the name of
/// an entry whose name is its use's (a file's, a connection's sign-in).
fn rename_checked(entry: &Entry, new: &str, entries: &[Entry]) -> Result<(), Failure> {
    if !valid_name(new) {
        return Err(Failure::refused(format!(
            "an entry's name is letters, digits, . _ and -, starting with a letter or a digit, \
             64 at most: {new} is not"
        )));
    }
    if entries.iter().any(|other| other.name == new) {
        return Err(Failure::refused(format!(
            "the vault already has an entry {new}: choose another name"
        )));
    }
    if entry.file_use().is_some() || entry.name.ends_with(".oauth") || new.ends_with(".oauth") {
        return Err(Failure::refused(format!(
            "the name of the vault entry {} is its use's: it keeps it",
            entry.name
        )));
    }
    Ok(())
}

/// The entry `before` written as `after`, under its new name, its keyring item already there
/// (moved, or `stored` anew): the store in one write, then each feature that names it; a failure
/// puts the item, the store and the features back as they were, the old entry whole. The other
/// machines its copies went to are told.
async fn renamed(
    daemon: &std::sync::Arc<Daemon>,
    before: &Entry,
    after: &Entry,
    stored: bool,
) -> Result<(), Failure> {
    let (old, new) = (before.name.as_str(), after.name.as_str());
    let item_back = || async {
        let back = match stored {
            true => daemon.vault.delete(new).await,
            false => daemon
                .vault
                .move_item(Item::Entry(new), Item::Entry(old))
                .await
                .map(|_| ()),
        };
        if let Err(why) = back {
            eprintln!("flottille daemon: the secret of {old} stays under {new}: {why}");
        }
    };
    if let Err(error) = daemon.write(|store| store.replace_vault_entry(old, after)) {
        item_back().await;
        return Err(error.into());
    }
    if let Err(failure) = crate::extensions::entry_renamed(daemon, old, new).await {
        if let Err(error) = daemon.write(|store| store.replace_vault_entry(new, before)) {
            eprintln!("flottille daemon: the vault entry {old} stays named {new}: {error}");
        }
        item_back().await;
        return Err(failure);
    }
    // A new secret was stored under the new name: the old item is no entry's any more.
    if stored && let Err(why) = daemon.vault.delete(old).await {
        eprintln!("flottille daemon: the old secret of {new} stays as {old}: {why}");
    }
    // A copy is another machine's entry: that machine tells the others.
    if before.shared_from.is_none() {
        crate::link::vault_renamed(daemon, old, new);
    }
    Ok(())
}

/// The copy of the entry `from` the user's machine `machine` shared with this one, if this one
/// holds it, renamed `to` as that machine renamed its own (`docs/remote.md`, "Vault entries"):
/// through the user's own rename here, every feature of this machine that names it following.
pub async fn copy_renamed(
    daemon: &std::sync::Arc<Daemon>,
    from: &str,
    to: &str,
    machine: &str,
) -> Result<(), String> {
    let copy = daemon
        .read(|store| store.vault_entries())
        .map_err(|error| error.to_string())?
        .into_iter()
        .find(|entry| entry.name == from && entry.shared_from.as_deref() == Some(machine));
    let Some(copy) = copy else {
        return Ok(());
    };
    let params = json!({"name": copy.name, "rename": to, "description": copy.description,
        "url": copy.urls, "username": copy.username, "project": copy.project,
        "for": copy.bound, "group": copy.group});
    set(daemon, params, None)
        .await
        .map(|_| ())
        .map_err(|failure| failure.message)
}

/// The text of the file `path` in the folder `folder` of `project`, for [`from_file`]: on a thread
/// that may wait.
fn text_of_file(
    folder: &Path,
    project: &str,
    path: &str,
) -> Result<zeroize::Zeroizing<String>, Failure> {
    let root = std::fs::canonicalize(folder)
        .map_err(|error| Failure::refused(format!("{}: {error}", folder.display())))?;
    let file = root.join(path);
    let cannot = |why: &str| Failure::refused(format!("{path} of {project} {why}"));
    // Opened once, never through a link: what is checked is the file that is read, whatever is
    // planted at the path between the two.
    let mut opened = {
        use std::os::unix::fs::OpenOptionsExt as _;
        std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&file)
            .map_err(|error| match error.raw_os_error() {
                _ if error.kind() == std::io::ErrorKind::NotFound => cannot("is not there"),
                Some(libc::ELOOP) => {
                    cannot("is not a file: a link or a folder is not made an entry")
                }
                _ => cannot("cannot be read"),
            })?
    };
    let metadata = opened.metadata().map_err(|_| cannot("cannot be read"))?;
    if !metadata.is_file() {
        return Err(cannot(
            "is not a file: a link or a folder is not made an entry",
        ));
    }
    if std::fs::canonicalize(&file).map_or(true, |real| !real.starts_with(&root)) {
        return Err(cannot("leads out of the project"));
    }
    if metadata.len() > crate::travelled::LARGEST_COPIED {
        return Err(cannot(&format!(
            "is more than {} KiB: a vault entry holds less",
            crate::travelled::LARGEST_COPIED / 1024
        )));
    }
    let mut text = Vec::new();
    std::io::Read::read_to_end(
        &mut std::io::Read::take(&mut opened, crate::travelled::LARGEST_COPIED + 1),
        &mut text,
    )
    .map_err(|_| cannot("cannot be read"))?;
    if text.len() as u64 > crate::travelled::LARGEST_COPIED {
        return Err(cannot("grew while it was read"));
    }
    String::from_utf8(text)
        .map(zeroize::Zeroizing::new)
        .map_err(|_| cannot("is not text"))
}

/// The vault entry made from the file `path` of the project `project`, which its setup copies
/// (`docs/remote.md`, "What travels"): the user's act, from a launch on another machine that
/// lacks the file, so that it is shared with that machine through the vault, never as a file. The
/// daemon reads the file only now: inside the project's folder, reached through no link, a text
/// of `LARGEST_COPIED` bytes at most; its text is masked, line by line too, before it is kept,
/// and nothing that is said of it holds a word of it. The entry is bound to the file
/// (`uses::file_use`), the only entry a launch lays it from; an entry of that name is replaced
/// only when it is that file's and `replace` says so, never another entry.
async fn from_file(
    daemon: &std::sync::Arc<Daemon>,
    project: &str,
    path: &str,
    name: Option<String>,
    replace: bool,
) -> Result<Value, Failure> {
    let found = crate::projects::load_project(daemon, project)?;
    if !crate::travelled::fit_path(path) {
        return Err(Failure::refused(format!(
            "{:?} is not a path inside the project {project}",
            path.chars().take(64).collect::<String>()
        )));
    }
    let (folder, of, named) = (found.folder.clone(), project.to_owned(), path.to_owned());
    let read = move || text_of_file(&folder, &of, &named);
    let text = crate::git::held::read_in(&found.folder, crate::git::Class::Read, read)
        .await
        .map_err(|why| Failure::new("unavailable", why))??;
    let bound = uses::file_use(project, path);
    mask_lines(&text, Some(&bound));
    let name = name.unwrap_or_else(|| crate::travelled::entry_for(project, path));
    let existing = daemon
        .read(|store| store.vault_entries())?
        .into_iter()
        .find(|entry| entry.name == name);
    match existing.map(|entry| entry.bound) {
        None => {}
        Some(own) if own == [bound.clone()] => {
            if !replace {
                return Err(Failure::refused(format!(
                    "the vault entry {name} holds {path} of {project} already: replace it to \
                     take the file again"
                )));
            }
        }
        Some(own) => {
            let what = match own.is_empty() {
                true => "holds another secret".to_owned(),
                false => format!("is for {}", uses_said(&own)),
            };
            return Err(Failure::refused(format!(
                "the vault entry {name} {what}: {path} of {project} is not made that entry; \
                 remove it first, or give another name"
            )));
        }
    }
    let made = set(
        daemon,
        json!({"name": name, "secret": *text, "for": bound,
            "description": format!("The file {path} of the project {project}, which its setup copies")}),
        None,
    )
    .await
    .map_err(|failure| Failure {
        message: masked_of(&failure.message, &text),
        ..failure
    })?;
    eprintln!("flottille daemon: the vault entry {name} was made from {path} of {project}");
    Ok(made)
}

/// Whether `entry` is the one a launch from the machine `from` lays its file from: named `name`,
/// made of that very file (bound to `bound`, `uses::file_use`) and shared from `from`. Any other
/// entry of this machine's, whatever its name, is never written into a file.
pub(crate) fn lays_file(entry: &Entry, name: &str, bound: &str, from: &str) -> bool {
    entry.name == name
        && entry.bound.iter().any(|own| own == bound)
        && entry.shared_from.as_deref() == Some(from)
}

/// The secret of the entry `name`, for the file a launch's setup copies (`travelled::lay`): only
/// the entry `lays_file` takes; none when this machine lacks it or its keyring cannot give it now.
pub(crate) async fn of_file(
    daemon: &Daemon,
    name: &str,
    bound: &str,
    from: &str,
) -> Option<zeroize::Zeroizing<String>> {
    let entries = daemon.read(|store| store.vault_entries()).ok()?;
    entries
        .iter()
        .find(|entry| lays_file(entry, name, bound, from))?;
    let secret = daemon.vault.read(name).await.ok().flatten()?;
    Some(zeroize::Zeroizing::new(secret))
}

/// Masks each line of a secret of several lines, or of any secret bound to a file (`file:`), and
/// each line's value, from now on: a file's (`vault.from_file`), of which an agent may come
/// across one line alone. A value is what follows
/// a line's first `=` or `:` (`KEY=v`, `key: v`, `"key": "v",`), its quotes and final comma left
/// out, and the password of an address's `user:password@`. A comment and a part too short to be
/// told from an ordinary word are left.
pub(crate) fn mask_lines(secret: &str, bound: Option<&str>) {
    // A file of one line, with no final newline, is as much a file as any: an agent may read it
    // from an offset.
    if !secret.contains('\n') && !bound.is_some_and(|bound| bound.starts_with("file:")) {
        return;
    }
    for line in secret.lines().map(str::trim) {
        if line.starts_with('#') {
            continue;
        }
        let value = line.find(['=', ':']).map_or(line, |at| {
            line[at + 1..]
                .trim()
                .trim_end_matches(',')
                .trim_end()
                .trim_matches(['"', '\''])
        });
        for part in [line, value].into_iter().chain(password_in(line)) {
            if part.chars().count() >= VAULT_SHORTEST {
                secrets::add_vault_value(part);
            }
        }
    }
}

/// The password of the first address of `line` that has one (`scheme://user:password@host`).
fn password_in(line: &str) -> Option<&str> {
    let after = &line[line.find("://")? + 3..];
    let authority = &after[..after.find(['/', '"', '\'', ' ']).unwrap_or(after.len())];
    let userinfo = &authority[..authority.rfind('@')?];
    Some(&userinfo[userinfo.find(':')? + 1..])
}

/// The entry `name` sent to the user's machine `machine` (`docs/remote.md`, "Vault entries"): only
/// as the request the user's device signed, which goes with it for that machine to check; its
/// secret read from the keyring here and sent with its metadata, in nothing else.
async fn share(daemon: &Daemon, name: &str, machine: &str) -> Result<Value, Failure> {
    let asked = crate::daemon::asked()
        .filter(|asked| {
            serde_json::from_str::<Value>(&asked.signed)
                .is_ok_and(|request| request["signed"]["method"] == "vault.share")
        })
        .ok_or_else(|| Failure::refused(NOT_SIGNED))?;
    let (metadata, secret) = copy_of(daemon, name).await?;
    let message = flottille_link::Share {
        request: serde_json::from_str(&asked.signed)?,
        entry: metadata,
        secret: flottille_link::Secret(secret.clone()),
    };
    crate::link::share(daemon, machine, message)
        .await
        .map_err(|why| Failure::refused(masked_of(&why, &secret)))?;
    eprintln!(
        "flottille daemon: the vault entry {name} was shared with {machine}, asked by {}",
        asked.device
    );
    Ok(json!({"name": name, "machine": machine}))
}

/// The entry `name` as it goes to another machine: its metadata, less where this machine's copy
/// came from (the receiver's to say), and its secret.
pub(crate) async fn copy_of(
    daemon: &Daemon,
    name: &str,
) -> Result<(Value, zeroize::Zeroizing<String>), Failure> {
    // Its metadata and its secret of one moment: a Save of it in progress ends first.
    let _writing = writing(name).await;
    let Some(entry) = daemon
        .read(|store| store.vault_entries())?
        .into_iter()
        .find(|entry| entry.name == name)
    else {
        return Err(Failure::new(
            "not-found",
            format!("the vault has no entry {name}"),
        ));
    };
    let secret = daemon
        .vault
        .read(name)
        .await
        .map_err(unavailable)?
        .ok_or_else(|| {
            Failure::refused(format!(
                "the keyring holds no secret for the vault entry {name}: set it again"
            ))
        })?;
    let secret = zeroize::Zeroizing::new(secret);
    let mut metadata = entry.to_json();
    // Where it came from is the receiver's to say: the sender's own name for it.
    if let Some(object) = metadata.as_object_mut() {
        object.remove("shared_from");
    }
    Ok((metadata, secret))
}

/// The entry `entry` another machine of the user's, `from`, shared with this one, its user's
/// request checked already (`link::Remote::shared`): its metadata checked here as Save checks it
/// (`checked`), never taken on the sender's word; its secret into this machine's keyring, its
/// metadata into the store, marked as shared from `from`. It replaces a copy `from` shared
/// before, never an entry of this machine's own nor another machine's copy. What is refused is
/// said in a sentence that holds no secret, and leaves nothing behind.
pub async fn receive(
    daemon: &std::sync::Arc<Daemon>,
    entry: &Value,
    secret: &str,
    from: &str,
) -> Result<(), String> {
    #[derive(Deserialize)]
    struct Shared {
        name: String,
        description: Option<String>,
        url: Option<String>,
        /// All its addresses; a machine of an older version says its one in `url` alone.
        urls: Option<Vec<String>>,
        username: Option<String>,
        project: Option<String>,
        #[serde(rename = "for")]
        bound: Option<String>,
        /// All its uses; a machine of an older version says its one use in `for` alone.
        uses: Option<Vec<String>>,
        /// The user's group; a machine of an older version says none.
        group: Option<String>,
    }
    let shared: Shared = serde_json::from_value(entry.clone())
        .map_err(|_| "refused: this is not a vault entry's metadata".to_owned())?;
    let name = shared.name;
    if !valid_name(&name) {
        return Err("refused: this is not a vault entry's name".to_owned());
    }
    if secret.chars().count() < VAULT_SHORTEST {
        return Err(format!(
            "refused: a secret is {VAULT_SHORTEST} characters at least"
        ));
    }
    let _writing = writing(&name).await;
    let existing = daemon
        .read(|store| store.vault_entries())
        .map_err(|error| error.to_string())?
        .into_iter()
        .find(|entry| entry.name == name);
    match existing.as_ref().map(|entry| entry.shared_from.as_deref()) {
        Some(None) => {
            return Err(format!(
                "this machine has its own vault entry {name}: remove or rename it here first"
            ));
        }
        Some(Some(other)) if other != from => {
            return Err(format!(
                "the vault entry {name} here was shared from {other}: remove it here first"
            ));
        }
        _ => {}
    }
    let bound = shared
        .uses
        .unwrap_or_else(|| shared.bound.into_iter().collect());
    // What this machine lacks is said as such: the project the entry is for must be here.
    if let Some(project) = &shared.project
        && crate::projects::load_project(daemon, project).is_err()
    {
        return Err(format!(
            "the vault entry {name} is the project {project}'s, which is not on this machine: \
             add the project here first"
        ));
    }
    let urls = shared
        .urls
        .unwrap_or_else(|| shared.url.into_iter().collect());
    let project =
        checked(daemon, &name, shared.project, &bound, &urls).map_err(|failure| failure.message)?;
    let entry = Entry {
        name: name.clone(),
        description: shared.description,
        urls,
        username: shared.username,
        project,
        updated_at: now_ms(),
        bound,
        shared_from: Some(from.to_owned()),
        group: shared
            .group
            .map(|group| group.trim().to_owned())
            .filter(|group| !group.is_empty()),
    };
    // The copy it replaces, to put back if the store refuses the new one.
    let before = match &existing {
        Some(_) => daemon
            .vault
            .read(&name)
            .await
            .map_err(|why| masked_of(&why, secret))?
            .map(zeroize::Zeroizing::new),
        None => None,
    };
    // Masked before it is kept anywhere, so that nothing written after can hold it.
    mask_lines(secret, entry.file_use());
    secrets::add_vault_login(entry.username.as_deref(), secret);
    daemon
        .vault
        .store(&name, secret)
        .await
        .map_err(|why| masked_of(&why, secret))?;
    if let Err(error) = daemon.write(|store| store.put_vault_entry(&entry)) {
        // No secret is left in the keyring that no entry of the store names.
        let undone = match &before {
            Some(before) => daemon.vault.store(&name, before).await,
            None => daemon.vault.delete(&name).await,
        };
        if let Err(why) = undone {
            eprintln!(
                "flottille daemon: the vault entry {name} shared from {from}: {}",
                masked_of(&why, secret)
            );
        }
        return Err(masked_of(&error.to_string(), secret));
    }
    retool(daemon);
    eprintln!("flottille daemon: the vault entry {name} was shared from {from}");
    // An agent that asked for it is told, as when the user sets it here.
    let open = daemon
        .read(asks)
        .map(|state| state.open)
        .unwrap_or_default();
    for request in open
        .iter()
        .filter(|r| r.follow.is_none() && entry.name == r.name)
    {
        answered(daemon, request, Answer::Set(&entry));
    }
    Ok(())
}

/// Removes the copy of the entry `name` that `from` shared, if it is still that copy: a share
/// that kept it and then failed leaves nothing behind (`extensions::receive_connection`).
pub(crate) async fn forget_copy(daemon: &Daemon, name: &str, from: &str) {
    let _writing = writing(name).await;
    let is_copy = daemon
        .read(|store| store.vault_entries())
        .is_ok_and(|entries| {
            entries
                .iter()
                .any(|entry| entry.name == name && entry.shared_from.as_deref() == Some(from))
        });
    if !is_copy {
        return;
    }
    // The secret first, as a removal does: a keyring that refuses leaves the entry whole.
    if let Err(why) = daemon.vault.delete(name).await {
        eprintln!("flottille daemon: the vault entry {name} shared from {from} stays: {why}");
        return;
    }
    let removed =
        crate::extensions::between_writes(|| daemon.write(|store| store.remove_vault_entry(name)));
    if let Err(error) = removed {
        eprintln!("flottille daemon: the vault entry {name} shared from {from} stays: {error}");
    }
    retool(daemon);
}

/// The user's Share of the entry `name` from an agent's connection request: every project's from
/// now on, the rest of it as it was.
pub async fn shared(daemon: &Daemon, name: &str) -> Result<Value, Failure> {
    rewritten(daemon, name, |entry| {
        entry.project = None;
        Ok(())
    })
    .await
}

/// The user's Bind of the entry `name` from an agent's connection request: `origin`, the address
/// the request's connection sends it to, read by the daemon, becomes one of its URLs; the rest of
/// it, its other URLs included, as it was.
pub async fn bound_to(daemon: &Daemon, name: &str, origin: &str) -> Result<Value, Failure> {
    rewritten(daemon, name, |entry| {
        if !entry.urls.iter().any(|url| url == origin) {
            entry.urls.push(origin.to_owned());
        }
        Ok(())
    })
    .await
}

/// The entry `name`'s metadata changed by `change` and written, its secret untouched; after a
/// Save of the same entry in progress, never between its read and its write (which would undo
/// this change).
async fn rewritten(
    daemon: &Daemon,
    name: &str,
    change: impl FnOnce(&mut Entry) -> Result<(), Failure>,
) -> Result<Value, Failure> {
    let _writing = writing(name).await;
    let mut entry = daemon
        .read(|store| store.vault_entries())?
        .into_iter()
        .find(|entry| entry.name == name)
        .ok_or_else(|| Failure::new("not-found", format!("the vault has no entry {name}")))?;
    change(&mut entry)?;
    entry.updated_at = now_ms();
    daemon.write(|store| store.put_vault_entry(&entry))?;
    retool(daemon);
    Ok(entry.to_json())
}

/// The project of the entry `name` whose metadata is `project`, `bound` and `url`, as Save and a
/// share from another machine check it: the project is one of this machine's, and each use is
/// one it fits (`bound_checked`).
fn checked(
    daemon: &Daemon,
    name: &str,
    project: Option<String>,
    bound: &[String],
    urls: &[String],
) -> Result<Option<String>, Failure> {
    let mut project = project;
    // Kept one a line: a line break would make two of one.
    if let Some(url) = urls.iter().find(|url| url.contains(['\n', '\r'])) {
        return Err(Failure::refused(no_web_address(url.trim())));
    }
    if let Some(project) = &project {
        crate::projects::load_project(daemon, project)?;
    }
    for bound in bound {
        project = bound_checked(daemon, name, bound, project.as_deref(), urls)?;
    }
    Ok(project)
}

/// The project an entry bound to `bound` has, if Flottille knows the use and it fits the entry's
/// `project` (a feature's own use is refused: its key is set in its settings); a connection's entry is any project's when its login reads it for the calling
/// agent's project, every project's when its server is given it at its start (that server serves
/// every project's agents), and its `url` is no plain `http` to another machine (its login would
/// type the password there in clear).
fn bound_checked(
    daemon: &Daemon,
    name: &str,
    bound: &str,
    project: Option<&str>,
    urls: &[String],
) -> Result<Option<String>, Failure> {
    if let Some(why) = uses::feature_use_refused(bound) {
        return Err(Failure::refused(why));
    }
    let Some(said) = use_said(bound).filter(|_| !bound.contains('\n')) else {
        return Err(Failure::refused(format!(
            "an entry is bound to connection:<name> or file:<project>/<path>: {bound} is none \
             of them"
        )));
    };
    if !crate::extensions::bound_possible(bound) {
        return Err(Failure::refused(format!(
            "no connection can be named as {bound} says: a connection's name is lowercase \
             letters, digits and _"
        )));
    }
    for url in urls.iter().filter(|_| bound.starts_with("connection:")) {
        if let Some(host) = in_clear(url) {
            return Err(Failure::refused(format!(
                "an entry for {said} cannot be on plain http to {host}, another machine: its \
                 password would travel in clear. Give its https address"
            )));
        }
        // Login reads the URL through `site()`: one it cannot read would be skipped there, long
        // after it was saved.
        if crate::extensions::site_of(url).is_none() {
            return Err(Failure::refused(no_web_address(url)));
        }
    }
    match (bound.split_once(':'), project) {
        (Some(("connection", _)), Some(own)) => {
            match crate::extensions::bound_given_to_server(daemon, bound, name) {
                Ok(false) => Ok(Some(own.to_owned())),
                Ok(true) => Err(Failure::refused(format!(
                    "the server of {said} is given the entry {name} when it starts, and serves \
                     every project's agents: the entry is every project's, not the project \
                     {own}'s alone"
                ))),
                Err(why) => Err(Failure::refused(format!(
                    "whether the server of {said} is given the entry {name} cannot be told, so \
                     it cannot be the project {own}'s alone: {why}"
                ))),
            }
        }
        _ => Ok(project.map(str::to_owned)),
    }
}

/// Whether the feature the use `bound` stands for names the entry `name` now; why it cannot be
/// told when the files that declare it cannot be read.
fn named_by(daemon: &Daemon, bound: &str, name: &str) -> Result<bool, String> {
    crate::extensions::bound_names(daemon, bound, name)
}

/// Why `url` is no address a secret may go to: the words of the ask's refusal and of Save's.
fn no_web_address(url: &str) -> String {
    format!("{url} is no web address a secret may go to: https, or http on this machine")
}

/// The host of `url` when it is plain `http` to another machine.
fn in_clear(url: &str) -> Option<String> {
    crate::extensions::in_clear(url)
}

fn unavailable(why: String) -> Failure {
    Failure::new("unavailable", why)
}

/// `text` with `secret` masked, however short, and whatever the vault masks.
fn masked_of(text: &str, secret: &str) -> String {
    let text = if secret.is_empty() {
        text.to_owned()
    } else {
        text.replace(secret, secrets::MASK)
    };
    secrets::mask(&text, &Default::default())
}

/// The agents of every project get the tools their roles have now: `vault` is listed only to an
/// agent whose project sees an entry.
fn retool(daemon: &Daemon) {
    let projects = daemon.projects.lock().unwrap();
    let Ok(loaded) = projects.registry().load_all() else {
        return;
    };
    for project in &loaded.projects {
        crate::mcp::project_changed(daemon, project);
    }
}

/// Whether the agents of `project` have the `vault` tool: the project sees an entry (an agent
/// that has a connection has it too, `agents::tools_of`).
pub fn listed_to(daemon: &Daemon, project: &Project) -> bool {
    daemon
        .read(|store| store.vault_entries())
        .is_ok_and(|entries| entries.iter().any(|entry| entry.seen_by(&project.name)))
}

/// A request for an entry, open until the user saves it or dismisses the card: its number is the
/// number of its `vault.asked` event. What it holds prefills Settings, Vault's form of a new
/// entry; the user may change all of it.
struct Ask {
    number: u64,
    at: u64,
    agent: String,
    /// The project of the agent that asked: where its card shows.
    project: String,
    name: String,
    why: String,
    description: Option<String>,
    urls: Vec<String>,
    /// The host the secret goes to, as a connection's login reads its first URL.
    host: Option<String>,
    username: Option<String>,
    /// The use it is for, if any.
    bound: Option<String>,
    /// The entry is every project's, not the asking project's alone.
    every: bool,
    /// The connection it is for, declared or asked for.
    connection: Option<String>,
    takes_username: bool,
    /// The agents whose ask joined it while it was open, with their projects.
    joined: Vec<(String, String)>,
    /// An agent's proposed edit of an entry that exists, instead of a new one: each field changed
    /// to its `before` and `after` (`docs/vault.md`, "Proposing an edit of an entry").
    edit: Option<Value>,
    /// The group the agent proposed for the new entry, or an entry's own for a proposal.
    group: Option<String>,
    /// An agent's proposal that is no edit (#1935): `remove` the entry, or `merge` the entry
    /// `merging` into it.
    proposal: Option<String>,
    merging: Option<String>,
    /// The held request of the same agent to write the connection that names the entry, which it is
    /// one with: the key is given with that request's answer, and it has no card of its own.
    request: Option<u64>,
    /// The host each new address sends the secret to, as the daemon reads it.
    hosts: Vec<String>,
    /// A followed address the agent asks to follow (`docs/follows.md`), named `name`, instead of an
    /// entry: its `id` and `kind`, `null` for one whose link the user gives with their leave, and the
    /// `machine` that reads it when it is another, `on` its name.
    follow: Option<Value>,
}

impl Ask {
    fn to_json(&self) -> Value {
        json!({"ask": self.number, "at": self.at, "agent": self.agent, "project": self.project,
            "name": self.name, "why": self.why, "description": self.description,
            "url": self.urls.first(), "urls": self.urls, "host": self.host, "username": self.username, "for": self.bound,
            "every": self.every, "connection": self.connection,
            "takes_username": self.takes_username, "edit": self.edit, "group": self.group,
            "proposal": self.proposal, "remove": self.merging, "hosts": self.hosts,
            "follow": self.follow,
            "joined": self.joined.iter().map(|(agent, _)| agent).collect::<Vec<_>>()})
    }

    /// Whether it is a request for the new entry `name`, by `agent` and no other: another agent
    /// that joined it waits for its own answer.
    fn alone_of(&self, agent: &str, name: &str) -> bool {
        self.agent == agent
            && self.name == name
            && self.edit.is_none()
            && self.proposal.is_none()
            && self.follow.is_none()
            && self.joined.iter().all(|(joined, _)| joined == agent)
    }

    /// Whether it holds the entry `name`: its own, or the one a merge folds into it. One request
    /// a name.
    fn holds(&self, name: &str) -> bool {
        self.follow.is_none() && self.name == name || self.merging.as_deref() == Some(name)
    }
}

/// A request as the user's clients read it (`vault.asks`): of a proposed removal, what uses the
/// entry now; of a proposed merge, whether the two secrets are the same, which the daemon reads
/// and compares itself, and says to the user alone (`null` when the keyring cannot tell now).
async fn ask_said(daemon: &Daemon, ask: &Ask) -> Value {
    let mut said = ask.to_json();
    match (ask.proposal.as_deref(), &ask.merging) {
        (Some("remove"), _) => {
            let mut used: Vec<String> =
                crate::extensions::naming(daemon, &ask.name).unwrap_or_default();
            let bound = daemon
                .read(|store| store.vault_entries())
                .unwrap_or_default()
                .into_iter()
                .find(|entry| entry.name == ask.name)
                .map(|entry| entry.bound)
                .unwrap_or_default();
            for bound in bound {
                let bound = use_said(&bound).unwrap_or(bound);
                if !used.contains(&bound) {
                    used.push(bound);
                }
            }
            said["used_by"] = json!(used);
        }
        (Some("merge"), Some(other)) => {
            let read = |name: &str| {
                let name = name.to_owned();
                async move {
                    let read = tokio::time::timeout(SECRET_WAIT, daemon.vault.read(&name)).await;
                    read.ok()?.ok()?.map(zeroize::Zeroizing::new)
                }
            };
            let same = match (read(&ask.name).await, read(other).await) {
                (Some(kept), Some(gone)) => Some(kept == gone),
                _ => None,
            };
            said["same_secret"] = json!(same);
        }
        _ => {}
    }
    said
}

/// The requests still open, as their events say.
struct Asks {
    open: Vec<Ask>,
    /// Those that are one with an agent's request to write a connection: answered with it, and
    /// never listed, counted nor reminded apart.
    with: Vec<Ask>,
}

/// The agents whose ask for a vault entry waits for the user (`vault.asks`): each session of
/// theirs needs the user, as the window says it.
pub(crate) fn asking(store: &Store) -> flottille_core::Result<Vec<String>> {
    Ok(asks(store)?.open.into_iter().map(|ask| ask.agent).collect())
}

/// A vault ask still open, as one agent asked or joined it.
pub(crate) struct OpenAsk {
    pub agent: String,
    /// The ask's number.
    pub number: u64,
    /// The event of that agent's ask or join.
    pub seq: u64,
    /// When that event was written.
    pub at: u64,
    pub name: String,
    pub why: String,
    /// It asks to follow the address `name`, not for an entry.
    follow: bool,
}

impl OpenAsk {
    /// What it asks for: `a vault entry asked: jira`.
    pub fn said(&self) -> String {
        asked_said(&self.name, self.follow)
    }
}

fn asked_said(name: &str, follow: bool) -> String {
    match follow {
        true => format!("to follow {name}"),
        false => format!("a vault entry asked: {name}"),
    }
}

/// The asks still open, once per agent that asked or joined one, oldest first.
pub(crate) fn open_asks(store: &Store) -> flottille_core::Result<Vec<OpenAsk>> {
    let open = asks(store)?.open;
    let mut asked = Vec::new();
    for event in store.events_named(&["vault.asked", "vault.ask_joined"], 0)? {
        let data = &event.data;
        let number = match event.name.as_str() {
            "vault.asked" => event.seq,
            _ => data["ask"].as_u64().unwrap_or_default(),
        };
        // Only the asks still open: an ask answered, and a join to it, wait for no one. Nor is one
        // that became one with a request asked twice.
        let twice = event.name == "vault.ask_joined" && data["request"].is_u64();
        if !twice && open.iter().any(|ask| ask.number == number) {
            let text = |key: &str| data[key].as_str().unwrap_or_default().to_owned();
            asked.push(OpenAsk {
                agent: text("agent"),
                number,
                seq: event.seq,
                at: event.at,
                name: text("name"),
                why: text("why"),
                follow: data["follow"].is_object(),
            });
        }
    }
    Ok(asked)
}

fn asks(store: &Store) -> flottille_core::Result<Asks> {
    let events = store.events_named(
        &["vault.asked", "vault.ask_joined", "vault.ask_answered"],
        0,
    )?;
    let mut state = Asks {
        open: Vec::new(),
        with: Vec::new(),
    };
    let text = |data: &Value, key: &str| data[key].as_str().unwrap_or_default().to_owned();
    let given = |data: &Value, key: &str| data[key].as_str().map(str::to_owned);
    for event in events {
        let data = &event.data;
        match event.name.as_str() {
            "vault.asked" => state.open.push(Ask {
                number: event.seq,
                at: event.at,
                agent: text(data, "agent"),
                project: text(data, "project"),
                name: text(data, "name"),
                why: text(data, "why"),
                description: given(data, "description"),
                urls: match data["urls"].as_array() {
                    Some(urls) => urls
                        .iter()
                        .filter_map(|url| url.as_str().map(str::to_owned))
                        .collect(),
                    None => given(data, "url").into_iter().collect(),
                },
                host: given(data, "host"),
                username: given(data, "username"),
                bound: given(data, "for"),
                every: data["every"] == true,
                connection: given(data, "connection"),
                takes_username: data["takes_username"] == true,
                joined: Vec::new(),
                edit: data.get("edit").filter(|edit| edit.is_object()).cloned(),
                group: given(data, "group"),
                proposal: given(data, "proposal"),
                merging: given(data, "remove"),
                request: data["request"].as_u64(),
                hosts: data["hosts"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|host| host.as_str().map(str::to_owned))
                    .collect(),
                follow: data.get("follow").filter(|f| f.is_object()).cloned(),
            }),
            "vault.ask_joined" => {
                if let Some(ask) = state.open.iter_mut().find(|a| data["ask"] == a.number) {
                    match data["request"].as_u64() {
                        Some(request) => ask.request = Some(request),
                        None => ask
                            .joined
                            .push((text(data, "agent"), text(data, "project"))),
                    }
                }
            }
            _ => state.open.retain(|ask| data["ask"] != ask.number),
        }
    }
    let (mut with, mut open) = (Vec::new(), Vec::new());
    for ask in state.open {
        // A request cancelled, its agent gone, answers nothing: the ask is its own again.
        let one = match ask.request {
            Some(number) => store
                .request(number)?
                .is_some_and(|request| request.state != RequestState::Cancelled),
            None => false,
        };
        match one {
            true => with.push(ask),
            false => open.push(ask),
        }
    }
    Ok(Asks { open, with })
}

// ── A key given with the connection that names it (#2861) ───────────────────────────────────

/// What an agent said of an entry its request to write a connection names, when it asked for it.
#[derive(Clone)]
pub(crate) struct AskedKey {
    pub why: String,
    pub username: Option<String>,
    pub group: Option<String>,
}

/// What `agent` said of each entry it asked for and waits for, by name.
pub(crate) fn asked_by(daemon: &Daemon, agent: &str) -> BTreeMap<String, AskedKey> {
    let Ok(Asks { open, with }) = daemon.read(asks) else {
        return BTreeMap::new();
    };
    let mut asked = BTreeMap::new();
    for ask in open.into_iter().chain(with) {
        let its = ask.agent == agent || ask.joined.iter().any(|(joined, _)| joined == agent);
        if its && ask.edit.is_none() && ask.proposal.is_none() && ask.follow.is_none() {
            let (why, username, group) = (ask.why, ask.username, ask.group);
            asked.insert(
                ask.name,
                AskedKey {
                    why,
                    username,
                    group,
                },
            );
        }
    }
    asked
}

/// The asks of `agent` for `names`, made before its request `number` to write the connection that
/// names them, are one with it from now on: their cards and their notifications leave.
pub(crate) fn join_request(daemon: &Daemon, agent: &str, number: u64, names: &[String]) {
    let written = daemon.write_all(|store| {
        let open = asks(store)?.open;
        let mut events = Vec::new();
        for ask in open
            .iter()
            .filter(|ask| names.iter().any(|name| ask.alone_of(agent, name)))
        {
            // The event of an ask that joins another: a client of before reads the asks again.
            let data = json!({"agent": agent, "ask": ask.number, "project": ask.project,
                "name": ask.name, "why": ask.why, "request": number});
            events.push(store.append_agent_event(agent, "vault.ask_joined", data, false)?);
        }
        Ok(((), events))
    });
    if let Err(error) = written {
        eprintln!("flottille daemon: request #{number}: its vault asks: {error}");
    }
}

/// The request `number` to write a connection is answered, and the asks that are one with it are
/// too. What its agent is told of them in that one answer: nothing when there was none.
pub(crate) fn answered_with(daemon: &Daemon, number: u64) -> String {
    let with: Vec<Ask> = daemon
        .read(asks)
        .map(|state| state.with)
        .unwrap_or_default()
        .into_iter()
        .filter(|ask| ask.request == Some(number))
        .collect();
    if with.is_empty() {
        return String::new();
    }
    let entries = daemon
        .read(|store| store.vault_entries())
        .unwrap_or_default();
    let mut said = String::new();
    let mut answers = Vec::new();
    for ask in &with {
        // One given with an answer whose write failed is being taken back: no connection names it.
        let set = entries.iter().any(|entry| entry.name == ask.name)
            && (!being_written(&ask.name)
                || crate::extensions::naming(daemon, &ask.name)
                    .is_ok_and(|naming| !naming.is_empty()));
        said.push_str(&match set {
            true => format!(
                " The vault entry {} you asked for with it is set.",
                ask.name
            ),
            false => format!(
                " The vault entry {} you asked for with it is not set: do not ask for it apart.",
                ask.name
            ),
        });
        answers.push(
            json!({"agent": ask.agent, "ask": ask.number, "project": ask.project,
            "name": ask.name, "outcome": if set { "set" } else { "dismissed" },
            "follow": null, "joined": []}),
        );
    }
    let written = daemon.write_all(|store| {
        let mut events = Vec::new();
        for (ask, data) in with.iter().zip(answers) {
            events.push(store.append_agent_event(&ask.agent, "vault.ask_answered", data, false)?);
        }
        Ok(((), events))
    });
    if let Err(error) = written {
        eprintln!("flottille daemon: request #{number}: its vault asks: {error}");
    }
    said
}

/// Whether a write of the entry `name` is in progress.
fn being_written(name: &str) -> bool {
    let writes = WRITES.lock().unwrap();
    writes
        .get(name)
        .is_some_and(|lock| lock.try_lock().is_err())
}

/// A key the user typed where a connection that names it is written: a new entry, for that
/// connection alone.
pub(crate) struct NewKey {
    pub name: String,
    pub secret: zeroize::Zeroizing<String>,
    pub username: Option<String>,
    pub group: Option<String>,
}

/// What the user's yes to a connection allows of an entry that exists: every project's from now
/// on, or sent to one address more (its origin).
pub(crate) struct Allowed {
    pub name: String,
    pub every: bool,
    pub origin: Option<String>,
    /// The address `origin` takes the place of.
    pub instead_of: Option<String>,
}

/// Keys kept for a connection being written, and entries widened for it: of the vault once it is
/// ([`Kept::stay`]), or as they were without it ([`Kept::undo`]). No other write of these entries
/// is made meanwhile.
pub(crate) struct Kept {
    entries: Vec<Entry>,
    /// The entries widened, as they were.
    before: Vec<Entry>,
    _writing: Vec<tokio::sync::OwnedMutexGuard<()>>,
}

/// What is wrong with the key of the entry `name`: the client says it under its field (`data`).
pub(crate) fn key_refused(name: &str, why: impl Into<String>) -> Failure {
    Failure::refused(why).with_data(json!({"key": name}))
}

/// Keeps `keys` for the connection `connection` at `origin` (none for a program): each goes to
/// that address alone and serves that connection alone; and widens the entries it is `allowed`.
/// All of them, or none. `unlock`: the user is there, and a locked keyring may ask them to open it.
pub(crate) async fn keep(
    daemon: &Daemon,
    connection: &str,
    origin: Option<&str>,
    keys: Vec<NewKey>,
    allowed: &[Allowed],
    unlock: bool,
) -> Result<Kept, Failure> {
    let names: Vec<&str> = keys
        .iter()
        .map(|key| key.name.as_str())
        .chain(allowed.iter().map(|allowed| allowed.name.as_str()))
        .collect();
    let writing = writing_all(&names).await;
    let there = daemon.read(|store| store.vault_entries())?;
    let (bound, urls) = (
        vec![uses::connection(connection)],
        origin.map(str::to_owned).into_iter().collect::<Vec<_>>(),
    );
    let mut entries = Vec::new();
    for key in &keys {
        let name = &key.name;
        if !valid_name(name) {
            return Err(key_refused(
                name,
                "an entry's name is letters, digits, . _ and -, starting with a letter or a \
                 digit, 64 at most",
            ));
        }
        if there.iter().any(|entry| &entry.name == name) {
            return Err(key_refused(
                name,
                format!("the vault has an entry {name} already: its secret is not replaced here"),
            ));
        }
        if key.secret.chars().count() < VAULT_SHORTEST {
            return Err(key_refused(
                name,
                format!(
                    "a secret is {VAULT_SHORTEST} characters at least: a shorter one could not \
                     be masked without masking ordinary words"
                ),
            ));
        }
        let project = checked(daemon, name, None, &bound, &urls)
            .map_err(|failure| failure.with_data(json!({"key": name})))?;
        entries.push(Entry {
            name: name.clone(),
            description: None,
            urls: urls.clone(),
            username: key.username.clone(),
            project,
            updated_at: now_ms(),
            bound: bound.clone(),
            shared_from: None,
            group: key.group.clone(),
        });
    }
    let (mut before, mut widened): (Vec<Entry>, Vec<Entry>) = (Vec::new(), Vec::new());
    for Allowed {
        name,
        every,
        origin,
        instead_of,
    } in allowed
    {
        let was = there
            .iter()
            .find(|entry| &entry.name == name)
            .ok_or_else(|| key_refused(name, format!("the vault has no entry {name}")))?;
        let mut entry = was.clone();
        entry.updated_at = now_ms();
        if *every {
            entry.project = None;
        }
        if let Some(origin) = origin.as_ref().filter(|origin| !was.urls.contains(origin)) {
            entry.urls.push(origin.clone());
        }
        entry.urls.retain(|url| Some(url) != instead_of.as_ref());
        before.push(was.clone());
        widened.push(entry);
    }
    let kept = Kept {
        entries,
        before,
        _writing: writing,
    };
    for (at, key) in keys.iter().enumerate() {
        mask_lines(&key.secret, None);
        secrets::add_vault_login(key.username.as_deref(), &key.secret);
        let stored = match daemon.vault.store(&key.name, &key.secret).await {
            Err(why) if why == LOCKED && unlock => match daemon.vault.unlock().await {
                Ok(()) => daemon.vault.store(&key.name, &key.secret).await,
                Err(why) => Err(why),
            },
            stored => stored,
        };
        if let Err(why) = stored {
            kept.take_back(daemon, at).await;
            let why = match unlock && why == LOCKED {
                true => STILL_LOCKED.to_owned(),
                false => why,
            };
            return Err(unavailable(why).with_data(json!({"key": key.name})));
        }
    }
    let written = daemon.write_all(|store| {
        let mut events = Vec::new();
        for entry in kept.entries.iter().chain(&widened) {
            events.push(store.put_vault_entry(entry)?.1);
        }
        Ok(((), events))
    });
    if let Err(error) = written {
        kept.undo(daemon).await;
        return Err(error.into());
    }
    Ok(kept)
}

impl Kept {
    /// The connection is written: the keys stay, and whoever else asked for one of them is told.
    pub(crate) fn stay(self, daemon: &std::sync::Arc<Daemon>) {
        retool(daemon);
        let open = daemon
            .read(asks)
            .map(|state| state.open)
            .unwrap_or_default();
        for entry in &self.entries {
            for request in open
                .iter()
                .filter(|ask| ask.follow.is_none() && ask.name == entry.name)
            {
                answered(daemon, request, Answer::Set(entry));
            }
        }
    }

    /// The connection is not written: no key is kept, and the entries widened are as they were.
    pub(crate) async fn undo(self, daemon: &Daemon) {
        self.take_back(daemon, self.entries.len()).await;
        let written = daemon.write_all(|store| {
            let mut events = Vec::new();
            for entry in &self.before {
                events.push(store.put_vault_entry(entry)?.1);
            }
            Ok(((), events))
        });
        if let Err(error) = written {
            eprintln!("flottille daemon: the vault's entries: {error}");
        }
    }

    /// Takes the secrets of the first `stored` entries out of the keyring, and their entries.
    async fn take_back(&self, daemon: &Daemon, stored: usize) {
        for entry in &self.entries[..stored] {
            let name = &entry.name;
            if let Err(why) = daemon.vault.delete(name).await {
                eprintln!("flottille daemon: vault entry {name}: {why}");
            }
            let removed = crate::extensions::between_writes(|| {
                daemon.write(|store| store.remove_vault_entry(name))
            });
            if let Err(error) = removed {
                eprintln!("flottille daemon: vault entry {name}: {error}");
            }
        }
    }
}

/// `failure` without any of `secrets` in what it says.
pub(crate) fn said_without(failure: Failure, secrets: &[zeroize::Zeroizing<String>]) -> Failure {
    secrets.iter().fold(failure, |failure, secret| Failure {
        message: masked_of(&failure.message, secret),
        ..failure
    })
}

fn open_ask(daemon: &Daemon, number: u64) -> Result<Ask, Failure> {
    daemon
        .read(asks)?
        .open
        .into_iter()
        .find(|ask| ask.number == number)
        .ok_or_else(|| {
            Failure::new(
                "not-found",
                format!("no request #{number} for a vault entry is open"),
            )
        })
}

/// Refuses when the request `number` is open no more.
pub(crate) fn still_asked(daemon: &Daemon, number: u64) -> Result<(), Failure> {
    open_ask(daemon, number).map(drop)
}

/// How the user answered a request.
enum Answer<'a> {
    /// The entry was saved, from the request's form or any other way.
    Set(&'a Entry),
    /// The proposed edit was applied as it was, from the card's Accept.
    Accepted(&'a Entry),
    /// The user lets the agent follow the address it asked for, by this name.
    Followed(&'a str),
    Dismissed,
}

/// The request is answered: its card folds away, and each agent that asked is told what the user
/// did, never the secret; of an entry set, only the agents whose project sees it.
fn answered(daemon: &std::sync::Arc<Daemon>, request: &Ask, answer: Answer) {
    let (outcome, set, followed) = match answer {
        Answer::Set(entry) => ("set", Some(entry), None),
        Answer::Accepted(entry) => ("accepted", Some(entry), None),
        Answer::Followed(name) => ("accepted", None, Some(name)),
        Answer::Dismissed => ("dismissed", None, None),
    };
    // The sessions that joined the ask are named, for a window that follows one of them.
    let data = json!({"agent": request.agent, "ask": request.number, "project": request.project,
        "name": request.name, "outcome": outcome, "follow": request.follow,
        "joined": request.joined.iter().map(|(agent, _)| agent).collect::<Vec<_>>()});
    let written = daemon.write(|store| {
        let event = store.append_agent_event(&request.agent, "vault.ask_answered", data, false)?;
        Ok(((), event))
    });
    if let Err(error) = written {
        eprintln!(
            "flottille daemon: the request for the vault entry {}: {error}",
            request.name
        );
        return;
    }
    let name = &request.name;
    let other = request.merging.as_deref().unwrap_or_default();
    let body = match (outcome, request.proposal.as_deref()) {
        ("accepted", _) if let Some(named) = followed => format!(
            "the user lets you follow {named}: you are woken when something in it changes, and \
             read it with follow {{\"action\": \"read\", \"name\": \"{named}\"}}"
        ),
        (_, _) if request.follow.is_some() => {
            format!("the user does not let you follow {name}: do without it")
        }
        ("accepted", Some("remove")) => format!(
            "the user accepted your proposed removal of the vault entry `{name}`: it is gone, \
             its secret with it"
        ),
        ("accepted", Some("merge")) => format!(
            "the user accepted your proposed merge of the vault entry `{other}` into `{name}`: \
             `{other}` is gone, vault list says what `{name}` holds now"
        ),
        ("set", Some(_)) => format!(
            "the user saved the vault entry `{name}` meanwhile, which closes your proposal: \
             vault list says what it holds now"
        ),
        (_, Some("remove")) => format!(
            "the user dismissed your proposed removal of the vault entry `{name}`: it stays"
        ),
        (_, Some(_)) => format!(
            "the user dismissed your proposed merge of the vault entry `{other}` into `{name}`: \
             both stay as they were"
        ),
        _ => answered_edit(name, outcome, request.edit.is_some()),
    };
    // A rename accepted: the agent is told the name the entry has now.
    let body = match set.filter(|entry| entry.name != request.name) {
        Some(entry) => format!("{body}; it is named `{}` now", entry.name),
        None => body,
    };
    let asked = std::iter::once((&request.agent, &request.project)).chain(
        request
            .joined
            .iter()
            .map(|(agent, project)| (agent, project)),
    );
    // A session and an agent below it that both joined the ask: their leads are told once.
    let mut told = std::collections::HashSet::new();
    for (agent, project) in asked {
        // An entry the agent's project does not see is not said to it, nor to its lead: the lead
        // is told only that the request is answered.
        let seen = set.is_none_or(|entry| entry.seen_by(project));
        if told.insert(crate::tree::root_of(daemon, agent)) {
            crate::subscriptions::request_answered(
                daemon,
                agent,
                "vault",
                request.number,
                None,
                &asked_said(name, request.follow.is_some()),
                &match seen {
                    true => format!("{outcome} it"),
                    false => "answered it".to_owned(),
                },
            );
        }
        if !seen {
            continue;
        }
        deliveries::deliver(
            daemon,
            agent,
            "vault",
            Some(format!("vault-ask-{}-{agent}", request.number)),
            &body,
            BETWEEN_TURNS,
        );
    }
}

/// What an agent is told of its ask for a new entry, or of its proposed edit (`edit`), once the
/// user answered it with `outcome`.
fn answered_edit(name: &str, outcome: &str, edit: bool) -> String {
    match (outcome, edit) {
        ("set", false) => {
            format!(
                "the user set the vault entry `{name}`: give its name to the tool that needs it"
            )
        }
        (_, false) => format!("the user dismissed the request for the vault entry `{name}`"),
        ("accepted", true) => format!(
            "the user accepted your proposed edit of the vault entry `{name}`: vault list says \
             what it holds now"
        ),
        ("set", true) => format!(
            "the user saved the vault entry `{name}` from its form after your proposed edit, \
             changed or not: vault list says what it holds now"
        ),
        (_, true) => format!(
            "the user dismissed your proposed edit of the vault entry `{name}`: nothing of it \
             changed"
        ),
    }
}

/// Masks the value of every entry from the daemon's start: they are read from the keyring once,
/// off the requests' way (the keyring may ask the user to unlock it).
pub async fn load(daemon: &Daemon) {
    crate::follows::load(daemon).await;
    // Before the values are read: an entry the upgrade moves is read as the key it became.
    crate::feature_keys::upgrade(daemon).await;
    crate::feature_keys::load(daemon).await;
    let Ok(entries) = daemon.read(|store| store.vault_entries()) else {
        return;
    };
    for entry in entries {
        match daemon.vault.read(&entry.name).await {
            Ok(Some(secret)) => {
                // A connection's sign-in keeps its tokens in one value: each is masked alone too.
                for inner in crate::extensions::secrets_in(&secret) {
                    secrets::add_vault_value(&inner);
                }
                mask_lines(&secret, entry.file_use());
                secrets::add_vault_login(entry.username.as_deref(), &secret);
            }
            Ok(None) => {}
            Err(why) => eprintln!("flottille daemon: vault entry {}: {why}", entry.name),
        }
    }
}

/// What `vault list` says above the entries when `Keyring::unreadable` gives a reason.
pub fn cannot_be_read(why: &str) -> String {
    format!("Their secrets cannot be read now: {why}")
}

/// How long a tool's use of a secret waits for the keyring: no tool call waits for a human, and a
/// keyring that asks to be unlocked is answered `LOCKED` at once.
pub(crate) const SECRET_WAIT: std::time::Duration = std::time::Duration::from_secs(3);

/// The secret of the entry `name`, for a tool of Flottille's to put where it goes (an HTTP header,
/// a command's standard input) on behalf of an agent of `project` and for the use `bound` (the
/// feature reading it): never to be returned, logged or shown. An entry of another project, or
/// bound to another use, is no entry for it.
pub async fn secret(
    daemon: &Daemon,
    project: &str,
    bound: &str,
    name: &str,
) -> Result<String, String> {
    let entries = daemon
        .read(|store| store.vault_entries())
        .map_err(|error| error.to_string())?;
    given(&entries, &daemon.vault, project, bound, name).await
}

/// Whether the keyring holds a secret for the entry `name`: read and dropped at once, so that a
/// feature refuses an entry it could not use before it starts anything.
pub async fn holds_secret(daemon: &Daemon, name: &str) -> Result<bool, String> {
    tokio::time::timeout(SECRET_WAIT, daemon.vault.read(name))
        .await
        .map_err(|_| NO_ANSWER.to_owned())?
        .map(|secret| secret.is_some_and(|secret| !secret.is_empty()))
}

/// The secret of the entry `name`, which must be every project's (no `project` on it), for the
/// server of the connection `connection`, which the daemon runs for all of them: never to be
/// returned, logged or shown. Masked from now on before it is used: the keyring may have been
/// locked at the daemon's start.
pub async fn every_project_s(
    daemon: &Daemon,
    connection: &str,
    name: &str,
) -> Result<String, String> {
    let entries = daemon
        .read(|store| store.vault_entries())
        .map_err(|error| error.to_string())?;
    match entries.iter().find(|entry| entry.name == name) {
        None => return Err(format!("the vault has no entry {name}")),
        Some(entry) if entry.project.is_some() => {
            return Err(format!(
                "the vault entry {name} is one project's alone, not every project's"
            ));
        }
        Some(entry) => entry.usable_for(&uses::connection(connection))?,
    }
    tokio::time::timeout(SECRET_WAIT, daemon.vault.read(name))
        .await
        .map_err(|_| NO_ANSWER.to_owned())??
        .ok_or_else(|| format!("the keyring no longer holds the secret of {name}"))
        .inspect(|secret| secrets::add_vault_value(secret))
}

/// `secret`, with the entries and the keyring at hand.
async fn given(
    entries: &[Entry],
    keyring: &Keyring,
    project: &str,
    bound: &str,
    name: &str,
) -> Result<String, String> {
    let Some(entry) = entries
        .iter()
        .find(|entry| entry.name == name && entry.seen_by(project))
    else {
        return Err(format!("the vault has no entry {name} for this project"));
    };
    entry.usable_for(bound)?;
    let secret = tokio::time::timeout(SECRET_WAIT, keyring.read(name))
        .await
        .map_err(|_| NO_ANSWER.to_owned())??
        .ok_or_else(|| format!("the keyring no longer holds the secret of {name}"))?;
    // Masked at the moment of use: a login the edit could not mask (a locked keyring, an edit at
    // the same time as another) is masked before the tool writes anything.
    secrets::add_vault_login(entry.username.as_deref(), &secret);
    Ok(secret)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    action: String,
    name: Option<String>,
    why: Option<String>,
    /// An address, or several.
    url: Option<Uses>,
    username: Option<String>,
    #[serde(rename = "for")]
    bound: Option<String>,
    project: Option<String>,
    connection: Option<String>,
    /// propose: what the entry is for, as agents read it.
    description: Option<String>,
    /// list: only the entries of this group; ask: the group the new entry is listed under;
    /// propose: the entry's group, empty for none.
    group: Option<String>,
    /// propose: one address more, or one of its addresses less.
    add_url: Option<String>,
    remove_url: Option<String>,
    /// propose: the entry's new name.
    rename: Option<String>,
    /// propose_merge: the entry kept, and the one folded into it.
    keep: Option<String>,
    remove: Option<String>,
}

/// `vault`: what the agent's project sees of the vault, metadata only. No action gives a secret.
pub async fn tool(daemon: &Daemon, grant: &Grant, args: Value) -> Outcome {
    let asked: Asked = match arguments("vault", args) {
        Ok(asked) => asked,
        Err(refused) => return refused,
    };
    match asked.action.as_str() {
        "ask" => return ask(daemon, grant, asked),
        "propose" => return propose(daemon, grant, asked),
        "propose_remove" => return propose_remove(daemon, grant, asked),
        "propose_merge" => return propose_merge(daemon, grant, asked),
        "list" => {}
        _ => {
            return Outcome::Refused(
                "refused: vault lists the entries, asks the user to add one, or proposes an edit, \
                 a removal or a merge of entries; a secret is never shown: give an entry's name \
                 to the tool that needs it"
                    .into(),
            );
        }
    }
    if asked.rename.is_some()
        || asked.add_url.is_some()
        || asked.remove_url.is_some()
        || asked.keep.is_some()
        || asked.remove.is_some()
    {
        return Outcome::Refused(
            "refused: list takes group alone; rename, add_url and remove_url are propose's, keep \
             and remove propose_merge's"
                .into(),
        );
    }
    let mut entries = match daemon.read(|store| store.vault_entries()) {
        Ok(entries) => entries,
        Err(error) => return Outcome::Failed(error.to_string()),
    };
    flottille_core::vault::listed_order(&mut entries);
    let group = asked
        .group
        .map(|group| group.trim().to_owned())
        .filter(|group| !group.is_empty());
    // A line a field: a URL and a username in one word would read as a URL's password, masked.
    let mut text = String::new();
    for entry in entries.iter().filter(|entry| {
        entry.seen_by(&grant.place.project)
            && group.as_ref().is_none_or(|group| {
                entry
                    .group
                    .as_ref()
                    .is_some_and(|its| its.to_lowercase() == group.to_lowercase())
            })
    }) {
        text.push_str(&format!("- {}", entry.name));
        if let Some(description) = &entry.description {
            text.push_str(&format!(": {description}"));
        }
        let group = entry.group.iter().map(|group| ("group", group));
        let urls = entry.urls.iter().map(|url| ("url", url));
        let username = entry.username.iter().map(|name| ("username", name));
        for (label, value) in group.chain(urls).chain(username) {
            text.push_str(&format!("\n  {label}: {value}"));
        }
        text.push('\n');
    }
    if text.is_empty() {
        return Outcome::Done(match group {
            Some(group) => {
                format!("The vault holds no entry of the group {group} for this project.")
            }
            None => "The vault holds no entry for this project.".into(),
        });
    }
    // Said once, above the entries, which stay listed: the agent tells the user what to do.
    let unreadable = match daemon.vault.unreadable().await {
        Some(why) => format!("{}\n\n", cannot_be_read(&why)),
        None => String::new(),
    };
    Outcome::Done(format!(
        "{unreadable}The vault's entries (give a name to the tool that needs its secret):\n{text}"
    ))
}

/// `vault {action: "ask"}`: the user is offered Settings, Vault's form of a new entry, prefilled
/// with what the agent gave (or, for an entry a feature names, with what the feature says),
/// answered at once; a second ask for a name while one is open joins it.
fn ask(daemon: &Daemon, grant: &Grant, asked: Asked) -> Outcome {
    let given = |text: Option<String>| {
        text.map(|text| text.trim().to_owned())
            .filter(|t| !t.is_empty())
    };
    let (Some(name), Some(why)) = (given(asked.name), given(asked.why)) else {
        return Outcome::Refused(
            "refused: ask needs name, the new entry's, and why, what you need it for".into(),
        );
    };
    if asked.description.is_some() {
        return Outcome::Refused(
            "refused: ask takes no description: what the entry is for is the user's to write"
                .into(),
        );
    }
    if asked.rename.is_some()
        || asked.add_url.is_some()
        || asked.remove_url.is_some()
        || asked.keep.is_some()
        || asked.remove.is_some()
    {
        return Outcome::Refused(
            "refused: ask is for a new entry: rename, add_url and remove_url propose an edit of \
             one that exists, keep and remove a merge"
                .into(),
        );
    }
    if !valid_name(&name) {
        return Outcome::Refused(format!(
            "refused: an entry's name is letters, digits, . _ and -, starting with a letter or a \
             digit, 64 at most: {name} is not"
        ));
    }
    let project = match crate::projects::load_project(daemon, &grant.place.project) {
        Ok(project) => project,
        Err(failure) => return Outcome::Failed(failure.message),
    };
    let entries = match daemon.read(|store| store.vault_entries()) {
        Ok(entries) => entries,
        Err(error) => return Outcome::Failed(error.to_string()),
    };
    // An entry is never replaced from an ask; another project's is not described to this one.
    // A use or a URL asked for one this project sees is an edit of it, held for the user as a
    // proposal is: it widens what reads the secret, or where it may be sent. A URL is one more.
    if let Some(entry) = entries.iter().find(|entry| entry.name == name) {
        if entry.seen_by(&project.name) && (asked.bound.is_some() || asked.url.is_some()) {
            let url = asked.url.map(|url| {
                let mut urls = entry.urls.clone();
                urls.extend(url.listed());
                Uses::All(urls)
            });
            // The group the ask proposed is a new entry's: an entry that exists keeps its own.
            let proposed = Asked {
                action: "propose".to_owned(),
                name: Some(name),
                why: Some(why),
                url,
                group: None,
                ..asked
            };
            return propose(daemon, grant, proposed);
        }
        return Outcome::Refused(if entry.seen_by(&project.name) {
            format!(
                "refused: the vault already has the entry {name}: use it (vault list says what \
                 it is for), propose an edit of it, or ask for another name"
            )
        } else {
            format!("refused: the name {name} is taken in the vault: ask under another name")
        });
    }
    let bound = match given(asked.bound).as_deref() {
        None => None,
        Some("worklog") => {
            let why = uses::feature_use_refused(&uses::worklog(&project.name)).unwrap_or_default();
            return Outcome::Refused(format!("refused: {why}"));
        }
        Some(bound)
            if bound.starts_with("connection:") && crate::extensions::bound_possible(bound) =>
        {
            let connection = &bound["connection:".len()..];
            match crate::extensions::bound_exists(daemon, bound) {
                Ok(true) => Some(bound.to_owned()),
                Ok(false) => {
                    return Outcome::Refused(format!(
                        "refused: there is no connection {connection}: for names one the user \
                         declared"
                    ));
                }
                Err(why) => return Outcome::Failed(why),
            }
        }
        Some(bound) => {
            return Outcome::Refused(format!("refused: for is connection:<name>, not {bound}"));
        }
    };
    // The connection whose server is given the entry: named, or the one this agent's own request
    // waiting for the user names it in. Its entry is every project's, at its address unless the
    // agent gave one. A login's entry (`for`) is not one: its project is left as asked here.
    let connection = match given(asked.connection) {
        Some(connection) => {
            match crate::extensions::asked_for(daemon, &grant.agent, &connection, &name) {
                Ok(Some(origin)) => Some((connection, origin)),
                Ok(None) => {
                    return Outcome::Refused(format!(
                        "refused: there is no connection {connection}, declared or asked for: \
                         connection names one the user declared, or one your request asks to add"
                    ));
                }
                Err(why) => return Outcome::Refused(format!("refused: {why}")),
            }
        }
        // A use asked for a connection whose server is given the entry is that connection's;
        // any other (a login's) keeps the project asked.
        None => crate::extensions::wanting(daemon, &grant.agent, &name).or_else(|| {
            let connection = bound.as_deref()?.strip_prefix("connection:")?;
            match crate::extensions::asked_for(daemon, &grant.agent, connection, &name) {
                Ok(Some(origin)) => Some((connection.to_owned(), origin)),
                Ok(None) | Err(_) => None,
            }
        }),
    };
    let project_asked = given(asked.project);
    if connection.is_some() && project_asked.as_deref() == Some("this") {
        return Outcome::Refused(
            "refused: a connection's entry is every project's, since a connection is given to \
             every project: leave project out"
                .into(),
        );
    }
    // A connection's server is given to every project: its entry is every project's.
    let every = match (project_asked.as_deref(), &bound) {
        (Some("every"), _) => true,
        (None | Some("this"), _) => connection.is_some(),
        (Some(other), _) => {
            return Outcome::Refused(format!("refused: project is this or every, not {other}"));
        }
    };
    let masked = |text: String| crate::mcp::masked(&text, &grant.place);
    let why = masked(why);
    let mut urls: Vec<String> = asked
        .url
        .map(Uses::listed)
        .unwrap_or_default()
        .into_iter()
        .map(masked)
        .collect();
    if urls.is_empty()
        && let Some(origin) = connection.as_ref().and_then(|(_, origin)| origin.clone())
    {
        urls.push(origin);
    }
    let username = given(asked.username).map(masked);
    let group = given(asked.group).map(masked);
    let connection = connection.map(|(connection, _)| connection);
    // Where the secret goes, as a connection's login reads each URL: the card says the first's
    // host, never its own reading of the text.
    let mut hosts = Vec::new();
    for url in &urls {
        match (in_clear(url), crate::extensions::site_of(url)) {
            (Some(host), _) => {
                return Outcome::Refused(format!(
                    "refused: {url} is plain http to {host}, another machine: a secret would \
                     travel in clear; ask with its https address"
                ));
            }
            (None, None) => {
                return Outcome::Refused(format!("refused: {}", no_web_address(url)));
            }
            (None, Some(host)) => hosts.push(host),
        }
    }
    let host = hosts.into_iter().next();
    let for_connection = match &connection {
        Some(connection) => format!(", every project's, for the connection {connection}"),
        None => String::new(),
    };
    // The agent's own request to write a connection that names the entry: the two are one.
    let request = crate::extensions::request_naming(daemon, &grant.agent, &name);
    let written = daemon.write(|store| {
        let state = asks(store)?;
        let held = match request {
            Some(number) => store
                .request(number)?
                .filter(|request| request.state == RequestState::Pending)
                .map(|request| request.number),
            None => None,
        };
        if let Some(number) = held
            && !state
                .open
                .iter()
                .any(|ask| ask.alone_of(&grant.agent, &name))
        {
            let said = state
                .with
                .iter()
                .any(|ask| ask.request == Some(number) && ask.name == name);
            let event = match said {
                true => None,
                false => Some(store.append_agent_event(
                    &grant.agent,
                    "vault.asked",
                    json!({"agent": grant.agent, "project": project.name, "name": name,
                        "why": why, "description": null, "url": urls.first(),
                        "urls": urls, "host": host,
                        "username": username, "for": bound, "every": every,
                        "connection": connection, "takes_username": false, "group": group,
                        "request": number}),
                    false,
                )?),
            };
            return Ok((Some(Asking::With(number)), event));
        }
        let open = state.open.iter().find(|ask| ask.holds(&name));
        // Another project's request is not joined, nor described: its entry would not be this
        // project's.
        // Nor is a proposed edit of an entry removed meanwhile: it is no request for a new one.
        if open.is_some_and(|open| {
            open.edit.is_some() || (!open.every && open.project != project.name)
        }) {
            return Ok((None, None));
        }
        let (event, joined) = match open {
            Some(open) => (
                store.append_agent_event(
                    &grant.agent,
                    "vault.ask_joined",
                    json!({"agent": grant.agent, "ask": open.number, "project": project.name,
                        "name": name, "why": why}),
                    false,
                )?,
                true,
            ),
            None => (
                store.append_agent_event(
                    &grant.agent,
                    "vault.asked",
                    json!({"agent": grant.agent, "project": project.name, "name": name,
                        "why": why, "description": null, "url": urls.first(),
                        "urls": urls, "host": host,
                        "username": username, "for": bound, "every": every,
                        "connection": connection, "takes_username": false, "group": group}),
                    false,
                )?,
                false,
            ),
        };
        let asking = if joined { Asking::Joined } else { Asking::New };
        Ok((Some(asking), Some(event)))
    });
    match written {
        Err(error) => Outcome::Failed(error.to_string()),
        Ok(None) => Outcome::Refused(format!(
            "refused: the name {name} is taken: ask under another name"
        )),
        Ok(Some(Asking::With(number))) => Outcome::Done(format!(
            "The vault entry {name} goes with your request #{number}, for the connection that \
             names it: the user gives its secret as they accept it. One answer comes, the \
             request's. Nothing waits: continue with what does not need it."
        )),
        Ok(Some(Asking::Joined)) => Outcome::Done(format!(
            "The user is already asked for the vault entry {name}: yours joins that request. \
             Nothing waits: continue with what does not need it; a delivery says when the user \
             sets it or dismisses it."
        )),
        Ok(Some(Asking::New)) => Outcome::Done(format!(
            "The user is offered the vault's form of a new entry {name}{for_connection}, \
             prefilled with what you gave. Nothing waits: continue with what does not need it; a delivery says when \
             the user sets it or dismisses it. You never see the secret: once set, give its name \
             to the tool that needs it."
        )),
    }
}

/// What an ask for an entry became.
enum Asking {
    New,
    Joined,
    /// One with the agent's request of this number.
    With(u64),
}

/// The agent of `grant` asks the user to let it follow the address named `name`, `follow` saying
/// which: whether it is asked now, or was already and waits (`docs/follows.md`, "Who follows"). A
/// request as one for an entry: its path, its card, its reminder and its answer. One the user
/// dismissed is not asked again before a day.
pub(crate) fn ask_to_follow(
    daemon: &Daemon,
    grant: &Grant,
    name: &str,
    why: &str,
    follow: Value,
) -> Result<bool, String> {
    let written = daemon.write(|store| {
        let same = |agent: &str, named: &str| {
            agent == grant.agent && named.to_lowercase() == name.to_lowercase()
        };
        let waits = asks(store)?
            .open
            .iter()
            .any(|ask| ask.follow.is_some() && same(&ask.agent, &ask.name));
        if waits {
            return Ok((Ok(false), None));
        }
        let text = |data: &Value, key: &str| data[key].as_str().unwrap_or_default().to_owned();
        let answers = store.events_named(&["vault.ask_answered"], 0)?;
        let refused = answers.iter().any(|event| {
            let data = &event.data;
            data["follow"].is_object()
                && data["outcome"] == "dismissed"
                && event.at + REFUSED_MS > now_ms()
                && same(&text(data, "agent"), &text(data, "name"))
        });
        if refused {
            let why = format!(
                "the user did not let you follow {name}: do without it, and ask again in a day at \
                 the earliest"
            );
            return Ok((Err(why), None));
        }
        let data = json!({"agent": grant.agent, "project": grant.place.project, "name": name,
            "why": why, "proposal": "follow", "follow": follow});
        let event = store.append_agent_event(&grant.agent, "vault.asked", data, false)?;
        Ok((Ok(true), Some(event)))
    });
    written.map_err(|error| error.to_string())?
}

/// How long an agent does not ask again to follow what the user refused it.
const REFUSED_MS: u64 = 24 * 3_600_000;

/// The fields of an entry a proposal may change, in the order the card says them.
const PROPOSED: [&str; 7] = [
    "name",
    "url",
    "username",
    "description",
    "project",
    "for",
    "group",
];

/// The entry `name` the agent's project sees, for a proposal of `what`; another project's is no
/// entry for it.
fn proposed_entry(entries: &[Entry], name: &str, project: &str) -> Result<Entry, Outcome> {
    entries
        .iter()
        .find(|entry| entry.name == name && entry.seen_by(project))
        .cloned()
        .ok_or_else(|| {
            Outcome::Refused(format!(
                "refused: the vault has no entry {name}: vault list says the entries; to add \
                 one, ask for it"
            ))
        })
}

/// Each field of `PROPOSED` that differs from `before` in `after`, as `before` → `after`.
fn changes(before: &Entry, after: &Entry) -> serde_json::Map<String, Value> {
    let fields = |of: &Entry| {
        [
            json!(of.name),
            // One address on each side reads as before: a text.
            match (before.urls.len().max(after.urls.len()), of.urls.first()) {
                (0 | 1, first) => json!(first),
                _ => json!(of.urls),
            },
            json!(of.username),
            json!(of.description),
            json!(of.project),
            // One use at most on each side reads as before: a text.
            match (before.bound.len().max(after.bound.len()), of.bound.first()) {
                (0 | 1, first) => json!(first),
                _ => json!(of.bound),
            },
            json!(of.group),
        ]
    };
    let mut edit = serde_json::Map::new();
    for ((field, was), now) in PROPOSED.iter().zip(fields(before)).zip(fields(after)) {
        if was != now {
            edit.insert((*field).to_owned(), json!({"before": was, "after": now}));
        }
    }
    edit
}

/// The host each address of `after` that `before` lacks sends the secret to, as an ask reads it:
/// never one in clear.
fn new_hosts(before: &Entry, after: &Entry) -> Result<Vec<String>, Outcome> {
    let mut hosts = Vec::new();
    for url in after.urls.iter().filter(|url| !before.urls.contains(url)) {
        match (in_clear(url), crate::extensions::site_of(url)) {
            (Some(host), _) => {
                return Err(Outcome::Refused(format!(
                    "refused: {url} is plain http to {host}, another machine: a secret would \
                     travel in clear; propose its https address"
                )));
            }
            (None, None) => {
                return Err(Outcome::Refused(format!(
                    "refused: {}",
                    no_web_address(url)
                )));
            }
            (None, Some(found)) => {
                if !hosts.contains(&found) {
                    hosts.push(found);
                }
            }
        }
    }
    Ok(hosts)
}

/// Writes the proposal `data` of the agent of `grant` on the entries `names`, held for the user;
/// refused while a request holds one of them. Answered at once with `held`.
fn proposed(daemon: &Daemon, grant: &Grant, names: &[&str], data: Value, held: String) -> Outcome {
    let written = daemon.write(|store| {
        // One request a name: a second proposal would hide what the first one said.
        if asks(store)?
            .open
            .iter()
            .any(|open| names.iter().any(|name| open.holds(name)))
        {
            return Ok((false, None));
        }
        let event = store.append_agent_event(&grant.agent, "vault.asked", data, false)?;
        Ok((true, Some(event)))
    });
    match written {
        Err(error) => Outcome::Failed(error.to_string()),
        Ok(false) => Outcome::Refused(format!(
            "refused: a proposal for the vault entry {} already waits for the user: a delivery \
             says how they answer it; propose again after",
            names.join(" or ")
        )),
        Ok(true) => Outcome::Done(format!(
            "{held} Nothing waits: continue with what does not need it; a delivery says how they \
             answered. A proposal never touches the secret."
        )),
    }
}

/// `vault {action: "propose"}`: an edit of an entry the agent's project sees, its metadata only,
/// held for the user in every mode, Full included, and answered at once. The card says each field
/// changed as before → after; Accept is the user's own Save of it (`vault.ask_accept`), Edit opens
/// the entry's form with it, Dismiss changes nothing. A text left empty clears its field.
fn propose(daemon: &Daemon, grant: &Grant, asked: Asked) -> Outcome {
    let trimmed = |text: Option<String>| text.map(|text| text.trim().to_owned());
    let (Some(name), Some(why)) = (
        trimmed(asked.name).filter(|t| !t.is_empty()),
        trimmed(asked.why).filter(|t| !t.is_empty()),
    ) else {
        return Outcome::Refused(
            "refused: propose needs name, the entry's, and why, what is wrong with it".into(),
        );
    };
    if asked.connection.is_some() || asked.keep.is_some() || asked.remove.is_some() {
        return Outcome::Refused(
            "refused: propose changes rename, url, add_url, remove_url, username, description, \
             project, for and group; connection is for asking a new entry, keep and remove for \
             propose_merge"
                .into(),
        );
    }
    let project = match crate::projects::load_project(daemon, &grant.place.project) {
        Ok(project) => project,
        Err(failure) => return Outcome::Failed(failure.message),
    };
    let entries = match daemon.read(|store| store.vault_entries()) {
        Ok(entries) => entries,
        Err(error) => return Outcome::Failed(error.to_string()),
    };
    let entry = match proposed_entry(&entries, &name, &project.name) {
        Ok(entry) => entry,
        Err(refused) => return refused,
    };
    let masked = |text: String| crate::mcp::masked(&text, &grant.place);
    // A text given is the field's new value, an empty one clears it.
    let text =
        |given: Option<String>| trimmed(given).map(|t| Some(masked(t)).filter(|t| !t.is_empty()));
    let mut after = entry.clone();
    if let Some(new) = trimmed(asked.rename) {
        // A name is checked as a new entry's: the user's Save checks it again at Accept.
        if let Err(failure) = rename_checked(&entry, &new, &entries) {
            return Outcome::Refused(format!("refused: {}", failure.message));
        }
        if asks_holding(daemon, &new) {
            return Outcome::Refused(format!(
                "refused: the name {new} is asked for already: propose another"
            ));
        }
        after.name = new;
    }
    // One text is the URL now, a list all of them: an empty one clears them.
    if let Some(url) = asked.url {
        after.urls = url.listed().into_iter().map(masked).collect();
    }
    if let Some(url) = trimmed(asked.add_url).filter(|url| !url.is_empty()) {
        let url = masked(url);
        if !after.urls.contains(&url) {
            after.urls.push(url);
        }
    }
    if let Some(url) = trimmed(asked.remove_url) {
        let Some(at) = after.urls.iter().position(|kept| *kept == url) else {
            return Outcome::Refused(format!(
                "refused: the vault entry {name} has no URL {url}: vault list says its URLs"
            ));
        };
        after.urls.remove(at);
    }
    if let Some(username) = text(asked.username) {
        after.username = username;
    }
    if let Some(description) = text(asked.description) {
        after.description = description;
    }
    if let Some(group) = text(asked.group) {
        after.group = group;
    }
    match trimmed(asked.project).as_deref() {
        None => {}
        Some("this") => after.project = Some(project.name.clone()),
        Some("every") => after.project = None,
        Some(other) => {
            return Outcome::Refused(format!("refused: project is this or every, not {other}"));
        }
    }
    // A use proposed is one more: the entry keeps the ones it has.
    let mut add = |bound: String| {
        if !after.bound.contains(&bound) {
            after.bound.push(bound);
        }
    };
    match trimmed(asked.bound).as_deref() {
        None => {}
        Some("worklog") => {
            let why = uses::feature_use_refused(&uses::worklog(&project.name)).unwrap_or_default();
            return Outcome::Refused(format!("refused: {why}"));
        }
        Some(bound)
            if bound.starts_with("connection:") && crate::extensions::bound_possible(bound) =>
        {
            match crate::extensions::bound_exists(daemon, bound) {
                Ok(true) => add(bound.to_owned()),
                Ok(false) => {
                    return Outcome::Refused(format!(
                        "refused: there is no connection {}: for names one the user declared",
                        &bound["connection:".len()..]
                    ));
                }
                Err(why) => return Outcome::Failed(why),
            }
        }
        Some(bound) => {
            return Outcome::Refused(format!("refused: for is connection:<name>, not {bound}"));
        }
    }
    let edit = changes(&entry, &after);
    if edit.is_empty() {
        return Outcome::Refused(format!(
            "refused: the proposal changes nothing of the vault entry {name}: give the fields to \
             change (rename, url, add_url, remove_url, username, description, project, for, \
             group)"
        ));
    }
    // A new address is read as an ask reads it: the card says each host the secret would go to,
    // and never one in clear. The user's Save checks it again at Accept.
    let hosts = match new_hosts(&entry, &after) {
        Ok(hosts) => hosts,
        Err(refused) => return refused,
    };
    let why = masked(why);
    let data = json!({"agent": grant.agent, "project": project.name, "name": name, "why": why,
        "description": after.description, "url": after.urls.first(),
        "urls": after.urls, "host": hosts.first(), "hosts": hosts,
        "username": after.username, "for": after.bound.first(),
        "every": after.project.is_none(), "group": after.group,
        "connection": null, "takes_username": false, "edit": edit});
    proposed(
        daemon,
        grant,
        &[&name],
        data,
        format!(
            "Your proposed edit of the vault entry {name} is held for the user, who accepts, \
             edits or dismisses it; nothing changes before."
        ),
    )
}

/// Whether a request open holds the name `name`.
fn asks_holding(daemon: &Daemon, name: &str) -> bool {
    daemon
        .read(asks)
        .is_ok_and(|state| state.open.iter().any(|open| open.holds(name)))
}

/// `vault {action: "propose_remove"}`: the removal of an entry the agent's project sees, held for
/// the user as a proposed edit is. The card says the entry and what uses it; Accept removes it,
/// its secret with it, refused while a feature names it.
fn propose_remove(daemon: &Daemon, grant: &Grant, asked: Asked) -> Outcome {
    let trimmed = |text: Option<String>| {
        text.map(|text| text.trim().to_owned())
            .filter(|t| !t.is_empty())
    };
    let (Some(name), Some(why)) = (trimmed(asked.name.clone()), trimmed(asked.why.clone())) else {
        return Outcome::Refused(
            "refused: propose_remove needs name, the entry's, and why, for the user".into(),
        );
    };
    let Asked {
        url: None,
        username: None,
        bound: None,
        project: None,
        connection: None,
        description: None,
        group: None,
        add_url: None,
        remove_url: None,
        rename: None,
        keep: None,
        remove: None,
        ..
    } = asked
    else {
        return Outcome::Refused("refused: propose_remove takes name and why alone".into());
    };
    let project = match crate::projects::load_project(daemon, &grant.place.project) {
        Ok(project) => project,
        Err(failure) => return Outcome::Failed(failure.message),
    };
    let entries = match daemon.read(|store| store.vault_entries()) {
        Ok(entries) => entries,
        Err(error) => return Outcome::Failed(error.to_string()),
    };
    let entry = match proposed_entry(&entries, &name, &project.name) {
        Ok(entry) => entry,
        Err(refused) => return refused,
    };
    let why = crate::mcp::masked(&why, &grant.place);
    let data = json!({"agent": grant.agent, "project": project.name, "name": name, "why": why,
        "description": entry.description, "url": entry.urls.first(), "urls": entry.urls,
        "username": entry.username, "for": entry.bound.first(),
        "every": entry.project.is_none(), "group": entry.group, "connection": null,
        "takes_username": false, "proposal": "remove"});
    proposed(
        daemon,
        grant,
        &[&name],
        data,
        format!(
            "Your proposed removal of the vault entry {name} is held for the user, who accepts \
             or dismisses it; nothing changes before."
        ),
    )
}

/// `vault {action: "propose_merge"}`: the entry `remove` folded into `keep`, both seen by the
/// agent's project, held for the user as a proposed edit is. The card says what `keep` becomes
/// and whether the two secrets are the same, which only the user is told.
fn propose_merge(daemon: &Daemon, grant: &Grant, asked: Asked) -> Outcome {
    let trimmed = |text: Option<String>| {
        text.map(|text| text.trim().to_owned())
            .filter(|t| !t.is_empty())
    };
    let (Some(keep), Some(remove), Some(why)) = (
        trimmed(asked.keep.clone()),
        trimmed(asked.remove.clone()),
        trimmed(asked.why.clone()),
    ) else {
        return Outcome::Refused(
            "refused: propose_merge needs keep, the entry kept, remove, the one folded into it, \
             and why, for the user"
                .into(),
        );
    };
    let Asked {
        name: None,
        url: None,
        username: None,
        bound: None,
        project: None,
        connection: None,
        description: None,
        group: None,
        add_url: None,
        remove_url: None,
        rename: None,
        ..
    } = asked
    else {
        return Outcome::Refused("refused: propose_merge takes keep, remove and why alone".into());
    };
    if keep == remove {
        return Outcome::Refused(format!(
            "refused: an entry is merged into another: {keep} is both"
        ));
    }
    let project = match crate::projects::load_project(daemon, &grant.place.project) {
        Ok(project) => project,
        Err(failure) => return Outcome::Failed(failure.message),
    };
    let entries = match daemon.read(|store| store.vault_entries()) {
        Ok(entries) => entries,
        Err(error) => return Outcome::Failed(error.to_string()),
    };
    let (kept, gone) = match (
        proposed_entry(&entries, &keep, &project.name),
        proposed_entry(&entries, &remove, &project.name),
    ) {
        (Ok(kept), Ok(gone)) => (kept, gone),
        (Err(refused), _) | (_, Err(refused)) => return refused,
    };
    // What `keep` becomes, as `vault.merge` makes it.
    let mut after = kept.clone();
    for url in &gone.urls {
        if !after.urls.contains(url) {
            after.urls.push(url.clone());
        }
    }
    for bound in &gone.bound {
        if !after.bound.contains(bound) {
            after.bound.push(bound.clone());
        }
    }
    if after.group.is_none() {
        after.group = gone.group.clone();
    }
    if after.description.is_none() {
        after.description = gone.description.clone();
    }
    let edit = changes(&kept, &after);
    let hosts = match new_hosts(&kept, &after) {
        Ok(hosts) => hosts,
        Err(refused) => return refused,
    };
    let why = crate::mcp::masked(&why, &grant.place);
    let data = json!({"agent": grant.agent, "project": project.name, "name": keep, "why": why,
        "description": after.description, "url": after.urls.first(), "urls": after.urls,
        "host": hosts.first(), "hosts": hosts, "username": after.username,
        "for": after.bound.first(), "every": after.project.is_none(), "group": after.group,
        "connection": null, "takes_username": false, "edit": edit, "proposal": "merge",
        "remove": remove});
    proposed(
        daemon,
        grant,
        &[&keep, &remove],
        data,
        format!(
            "Your proposed merge of the vault entry {remove} into {keep} is held for the user, \
             who accepts or dismisses it; nothing changes before."
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, project: Option<&str>) -> Entry {
        Entry {
            name: name.into(),
            description: None,
            urls: Vec::new(),
            username: None,
            project: project.map(str::to_owned),
            updated_at: 0,
            bound: Vec::new(),
            shared_from: None,
            group: None,
        }
    }

    fn memory(file: &Path) -> Keyring {
        Keyring::Memory {
            kept: Mutex::new(HashMap::from([(
                "deploy".to_owned(),
                "dep10y-key".to_owned(),
            )])),
            file: file.to_owned(),
        }
    }

    #[test]
    fn the_memory_keyring_is_refused_outside_tests() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("keyring.toml");
        std::fs::write(
            &file,
            "backend = \"memory\"\n[kept]\ndeploy = \"dep10y-key\"\n",
        )
        .unwrap();

        let (keyring, said) = Keyring::chosen(file.clone(), false);
        assert!(
            matches!(keyring, Keyring::Os),
            "a build for users keeps nothing in a file"
        );
        let said = said.unwrap();
        assert!(said.contains("only a test build"), "{said}");
        assert!(!said.contains("dep10y-key"), "{said}");

        let (keyring, _) = Keyring::chosen(file, true);
        assert!(matches!(keyring, Keyring::Memory { .. }));
    }

    #[tokio::test]
    async fn another_project_s_entry_is_not_given_to_a_tool() {
        let dir = tempfile::tempdir().unwrap();
        let keyring = memory(&dir.path().join("keyring.toml"));
        let entries = [entry("deploy", Some("app"))];

        let refused = given(&entries, &keyring, "other", "worklog:other", "deploy")
            .await
            .unwrap_err();
        assert!(refused.contains("no entry deploy"), "{refused}");
        assert!(!refused.contains("dep10y-key"), "{refused}");
        assert_eq!(
            given(&entries, &keyring, "app", "worklog:app", "deploy")
                .await
                .unwrap(),
            "dep10y-key"
        );
        assert!(
            given(&entries, &keyring, "app", "worklog:app", "unknown")
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn an_entry_bound_to_a_worklog_and_a_connection_is_read_by_both() {
        let dir = tempfile::tempdir().unwrap();
        let keyring = memory(&dir.path().join("keyring.toml"));
        let mut deploy = entry("deploy", Some("app"));
        deploy.bound = vec![uses::worklog("app"), uses::connection("jira_api")];
        let entries = [deploy];

        for bound in ["worklog:app", "connection:jira_api"] {
            assert_eq!(
                given(&entries, &keyring, "app", bound, "deploy")
                    .await
                    .unwrap(),
                "dep10y-key",
                "{bound}"
            );
        }
        // Any other use is refused, naming both, never the value.
        let refused = given(&entries, &keyring, "app", "connection:wiki", "deploy")
            .await
            .unwrap_err();
        assert_eq!(
            refused,
            "the vault entry deploy is bound to the worklog of the project app and the \
             connection jira_api and serves no other use"
        );
    }

    #[tokio::test]
    async fn a_locked_keyring_is_answered_at_once_never_waited_for() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("keyring.toml");
        std::fs::write(&file, "backend = \"memory\"\nlocked = true\n").unwrap();
        let keyring = memory(&file);
        let entries = [entry("deploy", None)];

        let asked = std::time::Instant::now();
        let refused = given(&entries, &keyring, "app", "worklog:app", "deploy")
            .await
            .unwrap_err();
        assert!(asked.elapsed() < SECRET_WAIT, "answered at once");
        assert_eq!(refused, LOCKED);
    }

    #[test]
    fn a_save_to_a_locked_keyring_says_the_locked_sentence_not_the_dbus_error() {
        assert_eq!(said(Trouble::Locked), LOCKED);
    }

    /// A daemon on temporary folders whose keyring is its memory.
    fn a_daemon(dir: &Path) -> std::sync::Arc<Daemon> {
        let paths = Paths {
            runtime: dir.join("runtime"),
            state: dir.join("state"),
            config: dir.join("config"),
            data: dir.join("data"),
        };
        std::fs::create_dir_all(&paths.config).unwrap();
        std::fs::write(paths.config.join(CHOICE), "backend = \"memory\"\n").unwrap();
        let mut store = flottille_core::store::Store::open_in_memory().unwrap();
        crate::extensions::migrate(&mut store).unwrap();
        let projects = crate::projects::Projects::open(&paths).unwrap();
        std::sync::Arc::new(Daemon::new(&paths, store, projects, 0, None))
    }

    /// The value of a call that succeeded; a failure says its message.
    fn ok<T>(result: Result<T, Failure>) -> T {
        result.unwrap_or_else(|failure| panic!("{}", failure.message))
    }

    async fn listed(daemon: &std::sync::Arc<Daemon>) -> Vec<Entry> {
        daemon.read(|store| store.vault_entries()).unwrap()
    }

    #[tokio::test]
    async fn bind_adds_the_origin_and_keeps_the_entry_s_other_urls() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path());
        ok(call(
            daemon.clone(),
            "vault.set",
            json!({"name": "sso", "secret": "ss0-s3cret-value",
                "url": ["https://dev.example.com/", "https://staging.example.com/"]}),
        )
        .await);
        ok(bound_to(&daemon, "sso", "https://notes.example.com").await);
        assert_eq!(
            listed(&daemon).await[0].urls,
            [
                "https://dev.example.com/",
                "https://staging.example.com/",
                "https://notes.example.com"
            ]
        );
        // One it has already is not added twice.
        ok(bound_to(&daemon, "sso", "https://staging.example.com/").await);
        assert_eq!(listed(&daemon).await[0].urls.len(), 3);
    }

    #[tokio::test]
    async fn editing_an_entry_without_a_secret_keeps_it() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path());
        ok(call(
            daemon.clone(),
            "vault.set",
            json!({"name": "jira", "secret": "k3pt-s3cret-value", "description": "Logs time",
                "url": "https://tracker.example.com"}),
        )
        .await);

        // The keyring refuses every store from here on: an edit that stored the secret again
        // would fail, so the edits below prove that nothing is stored.
        std::fs::write(
            dir.path().join("config/keyring.toml"),
            "backend = \"memory\"\nfail_stores = 1000\n",
        )
        .unwrap();
        // The secret is absent, or null: the metadata is rewritten, the keyring item stays.
        for absent in [json!({}), json!({"secret": null})] {
            let mut params = json!({"name": "jira", "description": "Logs time on Jira",
                "url": "https://tracker.example.org"});
            params
                .as_object_mut()
                .unwrap()
                .extend(absent.as_object().unwrap().clone());
            ok(call(daemon.clone(), "vault.set", params).await);
            let entries = listed(&daemon).await;
            assert_eq!(entries.len(), 1);
            assert_eq!(entries[0].description.as_deref(), Some("Logs time on Jira"));
            assert_eq!(
                entries[0].urls.first().map(String::as_str),
                Some("https://tracker.example.org")
            );
            assert_eq!(
                secret(&daemon, "any", "worklog:any", "jira").await.unwrap(),
                "k3pt-s3cret-value"
            );
        }
    }

    #[tokio::test]
    async fn accepting_a_proposal_keeps_the_secret_item() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path());
        ok(call(
            daemon.clone(),
            "vault.set",
            json!({"name": "example-dev-login", "secret": "r3alm-l0gin-passw0rd",
                "url": "https://id.example.invalid/realms/dev/"}),
        )
        .await);
        // An agent's proposal, as the tool writes it.
        let proposed = daemon
            .write(|store| {
                store.create_agent(
                    &crate::daemon::tests::an_agent("a1"),
                    ("agent.created", json!({})),
                )?;
                let event = store.append_agent_event(
                    "a1",
                    "vault.asked",
                    json!({"agent": "a1", "project": "app", "name": "example-dev-login",
                        "why": "the root shows no form", "every": true,
                        "url": "https://id.example.invalid/realms/dev/account",
                        "edit": {"url": {"before": "https://id.example.invalid/realms/dev/",
                            "after": "https://id.example.invalid/realms/dev/account"}}}),
                    false,
                )?;
                Ok((event.seq, event))
            })
            .unwrap();
        // The keyring refuses every store: an Accept that wrote the secret again would fail.
        std::fs::write(
            dir.path().join("config/keyring.toml"),
            "backend = \"memory\"\nfail_stores = 1000\n",
        )
        .unwrap();
        ok(call(daemon.clone(), "vault.ask_accept", json!({"ask": proposed})).await);
        assert_eq!(
            listed(&daemon).await[0].urls.first().map(String::as_str),
            Some("https://id.example.invalid/realms/dev/account")
        );
        // The same item, the same secret.
        assert_eq!(
            secret(&daemon, "any", "worklog:any", "example-dev-login")
                .await
                .unwrap(),
            "r3alm-l0gin-passw0rd"
        );
    }

    #[tokio::test]
    async fn an_accept_read_before_the_user_s_save_writes_nothing_over_it() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path());
        ok(call(
            daemon.clone(),
            "vault.set",
            json!({"name": "example-dev-login", "secret": "r3alm-l0gin-passw0rd",
                "url": "https://id.example.invalid/realms/dev/"}),
        )
        .await);
        let proposed = daemon
            .write(|store| {
                store.create_agent(
                    &crate::daemon::tests::an_agent("a1"),
                    ("agent.created", json!({})),
                )?;
                let event = store.append_agent_event(
                    "a1",
                    "vault.asked",
                    json!({"agent": "a1", "project": "app", "name": "example-dev-login",
                        "why": "the root shows no form", "every": true,
                        "url": "https://id.example.invalid/realms/dev/account",
                        "edit": {"url": {"before": "https://id.example.invalid/realms/dev/",
                            "after": "https://id.example.invalid/realms/dev/account"}}}),
                    false,
                )?;
                Ok((event.seq, event))
            })
            .unwrap();
        // What Accept read of the entry before the user saved it, the proposal applied.
        let read_before = json!({"name": "example-dev-login",
            "url": "https://id.example.invalid/realms/dev/account"});
        // The user saves the entry first (from the card's Edit): that answers the proposal.
        ok(call(
            daemon.clone(),
            "vault.set",
            json!({"name": "example-dev-login", "url": "https://id.example.invalid/realms/dev/login"}),
        )
        .await);
        let accepted = set(&daemon, read_before, Some(proposed)).await;
        assert!(
            accepted.is_err(),
            "the accept was written over the user's save"
        );
        assert_eq!(
            listed(&daemon).await[0].urls.first().map(String::as_str),
            Some("https://id.example.invalid/realms/dev/login")
        );
    }

    #[tokio::test]
    async fn editing_an_entry_with_a_secret_replaces_it() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path());
        for (secret_of, url) in [
            ("f1rst-s3cret-value", "https://a.example.com"),
            ("n3xt-s3cret-value", "https://b.example.com"),
        ] {
            call(
                daemon.clone(),
                "vault.set",
                json!({"name": "jira", "secret": secret_of, "url": url}),
            )
            .await
            .map_err(|failure| failure.message)
            .unwrap();
        }
        assert_eq!(
            listed(&daemon).await[0].urls.first().map(String::as_str),
            Some("https://b.example.com")
        );
        assert_eq!(
            secret(&daemon, "any", "worklog:any", "jira").await.unwrap(),
            "n3xt-s3cret-value"
        );
    }

    #[tokio::test]
    async fn editing_only_the_username_masks_the_new_basic_form() {
        use base64::Engine as _;
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path());
        let secret_of = "gr4ce-only-s3cret-value";
        let form_of = |user: &str| {
            base64::engine::general_purpose::STANDARD.encode(format!("{user}:{secret_of}"))
        };
        ok(call(
            daemon.clone(),
            "vault.set",
            json!({"name": "jira", "secret": secret_of, "username": "ada"}),
        )
        .await);
        let written = |form: &str| {
            flottille_core::secrets::mask(
                // Not in an `Authorization` header, which is masked whatever it holds: the
                // form alone is what the vault's own masks have to catch.
                &format!("the tool sent {form} and went on"),
                &Default::default(),
            )
        };
        assert!(!written(&form_of("ada")).contains(&form_of("ada")));
        assert!(
            written(&form_of("grace")).contains(&form_of("grace")),
            "the form of a username nobody set yet is not masked"
        );

        // No secret is typed: the daemon reads the one it keeps, to mask the new login.
        ok(call(
            daemon.clone(),
            "vault.set",
            json!({"name": "jira", "username": "grace"}),
        )
        .await);
        assert!(!written(&form_of("grace")).contains(&form_of("grace")));
    }

    #[tokio::test]
    async fn a_username_edit_while_the_keyring_is_locked_is_masked_at_use() {
        use base64::Engine as _;
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path());
        let keyring_file = dir.path().join("config/keyring.toml");
        let secret_of = "l0cked-edit-s3cret-value";
        let form_of = |user: &str| {
            base64::engine::general_purpose::STANDARD.encode(format!("{user}:{secret_of}"))
        };
        let written = |form: &str| {
            flottille_core::secrets::mask(
                // Not in an `Authorization` header, which is masked whatever it holds.
                &format!("the tool sent {form} and went on"),
                &Default::default(),
            )
        };
        ok(call(
            daemon.clone(),
            "vault.set",
            json!({"name": "jira", "secret": secret_of, "username": "ada"}),
        )
        .await);

        // The keyring is locked during the edit: it is saved, but the secret cannot be read to
        // mask the new login.
        std::fs::write(&keyring_file, "backend = \"memory\"\nlocked = true\n").unwrap();
        ok(call(
            daemon.clone(),
            "vault.set",
            json!({"name": "jira", "username": "grace"}),
        )
        .await);
        assert_eq!(listed(&daemon).await[0].username.as_deref(), Some("grace"));
        assert!(
            written(&form_of("grace")).contains(&form_of("grace")),
            "nothing could mask the new form yet"
        );

        // Unlocked, a tool uses the entry: the secret is read, and the form is masked from then.
        std::fs::write(&keyring_file, "backend = \"memory\"\n").unwrap();
        assert_eq!(
            secret(&daemon, "any", "worklog:any", "jira").await.unwrap(),
            secret_of
        );
        assert!(!written(&form_of("grace")).contains(&form_of("grace")));
    }

    #[tokio::test]
    async fn clearing_the_username_reads_no_secret() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path());
        let secret_of = "n3ver-read-s3cret-value";
        // The secret is in the keyring from before the daemon started, so that nothing has
        // masked it: only a read of it would.
        std::fs::write(
            dir.path().join("config/keyring.toml"),
            format!("backend = \"memory\"\n[kept]\njira = \"{secret_of}\"\n"),
        )
        .unwrap();
        daemon
            .write(|store| {
                store.put_vault_entry(&Entry {
                    username: Some("ada".into()),
                    ..entry("jira", None)
                })
            })
            .unwrap();
        let written =
            || flottille_core::secrets::mask(&format!("it said {secret_of}"), &Default::default());
        assert!(written().contains(secret_of), "nothing masks it yet");

        ok(call(
            daemon.clone(),
            "vault.set",
            json!({"name": "jira", "username": ""}),
        )
        .await);
        assert_eq!(listed(&daemon).await[0].username, None);
        assert!(
            written().contains(secret_of),
            "the secret was read though no login form was left to mask"
        );
    }

    /// A secret another machine shares, invented.
    const SHARED: &str = "sh4red-t0ken-9Qx2";

    #[tokio::test]
    async fn a_share_does_not_replace_this_machine_s_own_entry() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path());
        ok(call(
            daemon.clone(),
            "vault.set",
            json!({"name": "tracker", "secret": "own-t0ken-Zr81", "url": "https://own.example.com"}),
        )
        .await);

        let refused = receive(
            &daemon,
            &json!({"name": "tracker", "url": "https://theirs.example.com"}),
            SHARED,
            "pc",
        )
        .await
        .unwrap_err();

        assert!(
            refused.contains(
                "this machine has its own vault entry tracker: remove or rename it here first"
            ),
            "{refused}"
        );
        let entries = listed(&daemon).await;
        assert_eq!(
            entries[0].urls.first().map(String::as_str),
            Some("https://own.example.com")
        );
        assert_eq!(entries[0].shared_from, None);
        assert_eq!(
            daemon.vault.read("tracker").await.unwrap().as_deref(),
            Some("own-t0ken-Zr81")
        );
    }

    #[tokio::test]
    async fn a_share_replaces_a_copy_from_the_same_machine_only() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path());
        receive(&daemon, &json!({"name": "tracker"}), SHARED, "pc")
            .await
            .unwrap();

        // Shared again from pc: the copy is replaced.
        receive(
            &daemon,
            &json!({"name": "tracker", "description": "Again"}),
            "s3cond-t0ken-Lm4P",
            "pc",
        )
        .await
        .unwrap();
        assert_eq!(
            listed(&daemon).await[0].description.as_deref(),
            Some("Again")
        );
        // From laptop: pc's copy is not laptop's to replace.
        let refused = receive(&daemon, &json!({"name": "tracker"}), SHARED, "laptop")
            .await
            .unwrap_err();
        assert!(
            refused.contains("the vault entry tracker here was shared from pc"),
            "{refused}"
        );
        assert_eq!(listed(&daemon).await[0].shared_from.as_deref(), Some("pc"));
        assert_eq!(
            daemon.vault.read("tracker").await.unwrap().as_deref(),
            Some("s3cond-t0ken-Lm4P")
        );
    }

    /// What this machine refuses of the metadata another machine sent: what Save would refuse.
    #[tokio::test]
    async fn a_share_s_metadata_is_checked_as_save_checks_it() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path());
        let cases = [
            (
                json!({"name": "wiki", "url": "http://wiki.example.com/", "for": "connection:wiki"}),
                "cannot be on plain http to wiki.example.com",
            ),
            (
                json!({"name": "jira", "for": "worklog:gone"}),
                "the tracker's key of the project gone is set in the project's Settings",
            ),
            (
                json!({"name": "notes", "project": "gone"}),
                "the vault entry notes is the project gone's, which is not on this machine: add \
                 the project here first",
            ),
            (
                json!({"name": "odd", "for": "bogus"}),
                "bogus is none of them",
            ),
        ];
        for (entry, said) in cases {
            let refused = receive(&daemon, &entry, SHARED, "pc").await.unwrap_err();
            assert!(refused.contains(said), "{entry}: {refused}");
            let name = entry["name"].as_str().unwrap();
            assert_eq!(daemon.vault.read(name).await.unwrap(), None, "{name}");
        }
        assert!(listed(&daemon).await.is_empty(), "nothing was kept");
    }

    #[tokio::test]
    async fn a_share_the_store_refuses_leaves_no_secret_behind() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("store.db");
        let paths = Paths {
            runtime: dir.path().join("runtime"),
            state: dir.path().join("state"),
            config: dir.path().join("config"),
            data: dir.path().join("data"),
        };
        std::fs::create_dir_all(&paths.config).unwrap();
        std::fs::write(paths.config.join(CHOICE), "backend = \"memory\"\n").unwrap();
        let store = flottille_core::store::Store::open(&file).unwrap();
        let projects = crate::projects::Projects::open(&paths).unwrap();
        let daemon = std::sync::Arc::new(Daemon::new(&paths, store, projects, 0, None));
        // A disk that refuses the write, played by the store's own refusal.
        rusqlite::Connection::open(&file)
            .unwrap()
            .execute_batch(
                "CREATE TRIGGER full BEFORE INSERT ON vault_entries \
                 BEGIN SELECT RAISE(ABORT, 'the disk is full'); END",
            )
            .unwrap();

        let refused = receive(&daemon, &json!({"name": "tracker"}), SHARED, "pc")
            .await
            .unwrap_err();

        assert!(refused.contains("the disk is full"), "{refused}");
        assert_eq!(daemon.vault.read("tracker").await.unwrap(), None);
    }

    #[tokio::test]
    async fn a_share_at_the_moment_of_a_save_keeps_the_user_s_entry() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path());
        let mut set = std::pin::pin!(call(
            daemon.clone(),
            "vault.set",
            json!({"name": "tracker", "secret": "own-t0ken-Zr81", "url": "https://own.example.com"}),
        ));
        let theirs = json!({"name": "tracker", "url": "https://theirs.example.com"});
        let mut share = std::pin::pin!(receive(&daemon, &theirs, SHARED, "pc",));
        // The user's Save waits on the keyring when the share comes, which waits on it too.
        assert!(futures::poll!(set.as_mut()).is_pending());
        assert!(futures::poll!(share.as_mut()).is_pending());
        ok(set.await);
        let shared = share.await;

        assert!(
            shared.is_err_and(|refused| refused.contains("this machine has its own vault entry")),
            "the share is refused"
        );
        let entries = listed(&daemon).await;
        assert_eq!(
            entries[0].urls.first().map(String::as_str),
            Some("https://own.example.com")
        );
        assert_eq!(entries[0].shared_from, None);
        assert_eq!(
            daemon.vault.read("tracker").await.unwrap().as_deref(),
            Some("own-t0ken-Zr81")
        );
    }

    #[tokio::test]
    async fn a_bind_at_the_moment_of_a_save_keeps_the_user_s_bind() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path());
        ok(call(
            daemon.clone(),
            "vault.set",
            json!({"name": "tracker", "secret": "own-t0ken-Zr81"}),
        )
        .await);
        // The user saves a new secret while they bind the entry from a connection's request.
        let mut set = std::pin::pin!(call(
            daemon.clone(),
            "vault.set",
            json!({"name": "tracker", "secret": "new-t0ken-Qd52"}),
        ));
        assert!(futures::poll!(set.as_mut()).is_pending());
        let mut bound = std::pin::pin!(bound_to(&daemon, "tracker", "https://notes.example.com"));
        assert!(futures::poll!(bound.as_mut()).is_pending());
        ok(set.await);
        ok(bound.await);

        let entries = listed(&daemon).await;
        assert_eq!(
            entries[0].urls.first().map(String::as_str),
            Some("https://notes.example.com"),
            "the Save did not undo the bind"
        );
    }

    #[tokio::test]
    async fn a_share_sent_at_the_moment_of_a_save_is_one_entry_s_copy() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path());
        ok(call(
            daemon.clone(),
            "vault.set",
            json!({"name": "tracker", "secret": "old-t0ken-Zr81", "url": "https://old.example.com"}),
        )
        .await);
        let mut set = std::pin::pin!(call(
            daemon.clone(),
            "vault.set",
            json!({"name": "tracker", "secret": "new-t0ken-Qd52", "url": "https://new.example.com"}),
        ));
        let mut copy = std::pin::pin!(copy_of(&daemon, "tracker"));
        assert!(futures::poll!(set.as_mut()).is_pending());
        assert!(futures::poll!(copy.as_mut()).is_pending());
        ok(set.await);
        let (metadata, secret) = ok(copy.await);

        let pair = (metadata["url"].as_str().unwrap(), secret.as_str());
        assert!(
            pair == ("https://new.example.com", "new-t0ken-Qd52")
                || pair == ("https://old.example.com", "old-t0ken-Zr81"),
            "the metadata and the secret of one entry: {}",
            pair.0
        );
    }

    #[tokio::test]
    async fn a_share_answers_the_ask_waiting_for_its_entry() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path());
        daemon
            .write(|store| {
                store.create_agent(
                    &crate::daemon::tests::an_agent("a1"),
                    ("agent.created", json!({})),
                )?;
                let event = store.append_event(
                    "vault.asked",
                    json!({"agent": "a1", "project": "app", "name": "tracker",
                        "why": "read the tracker"}),
                )?;
                Ok(((), event))
            })
            .unwrap();
        assert_eq!(daemon.read(asks).unwrap().open.len(), 1);

        receive(&daemon, &json!({"name": "tracker"}), SHARED, "pc")
            .await
            .unwrap();

        assert!(
            daemon.read(asks).unwrap().open.is_empty(),
            "the ask is answered"
        );
    }

    #[tokio::test]
    async fn a_new_entry_still_needs_its_secret() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path());
        let refused = call(
            daemon.clone(),
            "vault.set",
            json!({"name": "jira", "url": "https://a.example.com"}),
        )
        .await
        .unwrap_err();
        assert!(refused.message.contains("secret"), "{}", refused.message);
        assert!(listed(&daemon).await.is_empty(), "nothing was kept");
    }

    #[test]
    fn a_file_s_lines_are_masked_whatever_their_format() {
        mask_lines(
            "token: plainyamlvalue\n  \"json_key\": \"plainjsonvalue\",\n\
             url = https://alice:plainurlpassword@example.test/x\n\
             DATABASE_URL=postgres://bob:plainpgpassword@db.example.test/ledger\n",
            None,
        );
        let env = std::collections::BTreeMap::new();
        for value in [
            "plainyamlvalue",
            "plainjsonvalue",
            "plainurlpassword",
            "plainpgpassword",
        ] {
            let said = secrets::mask(&format!("it is {value} now"), &env);
            assert_eq!(said, "it is [masked] now", "{value}");
        }
    }

    #[test]
    fn a_one_line_file_s_value_is_masked_alone_without_a_final_newline() {
        mask_lines("API_TOKEN=oneline-Value-41", Some("file:app/.env"));
        let env = std::collections::BTreeMap::new();
        let said = secrets::mask("it is oneline-Value-41 now", &env);
        assert_eq!(said, "it is [masked] now");
    }

    #[tokio::test]
    async fn a_new_secret_set_for_a_file_s_entry_is_masked_line_by_line_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path());
        ok(call(
            daemon.clone(),
            "vault.set",
            json!({"name": "app-.env", "secret": "API_TOKEN=setfile-Value-52",
                "for": "file:app/.env"}),
        )
        .await);
        let env = std::collections::BTreeMap::new();
        let said = secrets::mask("it is setfile-Value-52 now", &env);
        assert_eq!(said, "it is [masked] now");
    }

    #[tokio::test]
    async fn a_file_is_laid_only_from_its_own_entry_shared_by_the_launch_s_machine() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path());
        // The machine's own entry, of no use: never a file, whatever its name.
        ok(call(
            daemon.clone(),
            "vault.set",
            json!({"name": "github-token", "secret": "own-t0ken-Zr81"}),
        )
        .await);
        // The file's entry, shared from another machine than the launch's.
        receive(
            &daemon,
            &json!({"name": "app-.env", "for": "file:app/.env"}),
            SHARED,
            "laptop",
        )
        .await
        .unwrap();

        assert!(
            of_file(&daemon, "github-token", "file:github/token", "pc")
                .await
                .is_none()
        );
        assert!(
            of_file(&daemon, "app-.env", "file:app/.env", "pc")
                .await
                .is_none()
        );
        assert!(
            of_file(&daemon, "app-.env", "file:app/other", "laptop")
                .await
                .is_none()
        );
        assert_eq!(
            of_file(&daemon, "app-.env", "file:app/.env", "laptop")
                .await
                .as_deref()
                .map(String::as_str),
            Some(SHARED)
        );
    }

    /// #1935: a rename moves the keyring item under the new name, read and written by the daemon
    /// alone; the old name holds nothing after.
    #[tokio::test]
    async fn a_rename_moves_the_keyring_item() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path());
        ok(call(
            daemon.clone(),
            "vault.set",
            json!({"name": "sso", "secret": "ss0-s3cret-value", "group": "Dev SSO"}),
        )
        .await);
        let renamed = ok(call(
            daemon.clone(),
            "vault.set",
            // A Save is whole: what it keeps is said again.
            json!({"name": "sso", "rename": "dev-sso", "group": "Dev SSO"}),
        )
        .await);
        assert!(
            !renamed.to_string().contains("ss0-s3cret-value"),
            "{renamed}"
        );
        let entries = listed(&daemon).await;
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "dev-sso");
        assert_eq!(entries[0].group.as_deref(), Some("Dev SSO"));
        assert_eq!(
            daemon.vault.read("dev-sso").await.unwrap().as_deref(),
            Some("ss0-s3cret-value")
        );
        assert_eq!(daemon.vault.read("sso").await.unwrap(), None);
    }

    /// #1935: a rename the keyring refuses leaves the old entry whole.
    #[tokio::test]
    async fn a_rename_the_keyring_refuses_leaves_the_old_entry_whole() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path());
        ok(call(
            daemon.clone(),
            "vault.set",
            json!({"name": "sso", "secret": "ss0-s3cret-value"}),
        )
        .await);
        std::fs::write(
            dir.path().join("config/keyring.toml"),
            "backend = \"memory\"\nlocked = true\n",
        )
        .unwrap();
        let refused = call(
            daemon.clone(),
            "vault.set",
            json!({"name": "sso", "rename": "dev-sso"}),
        )
        .await;
        assert!(refused.is_err());
        std::fs::write(
            dir.path().join("config/keyring.toml"),
            "backend = \"memory\"\n",
        )
        .unwrap();
        let entries = listed(&daemon).await;
        assert_eq!(entries[0].name, "sso");
        assert_eq!(
            daemon.vault.read("sso").await.unwrap().as_deref(),
            Some("ss0-s3cret-value")
        );
        assert_eq!(daemon.vault.read("dev-sso").await.unwrap(), None);
    }

    /// #1935: a merge keeps `keep`'s secret, deletes `remove`'s item, and says whether the two
    /// were the same, never either secret.
    #[tokio::test]
    async fn a_merge_keeps_keep_s_secret_and_deletes_the_other_item() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path());
        for (name, secret, url) in [
            ("sso", "ss0-s3cret-value", "https://dev.example.com"),
            ("sso-2", "an0ther-s3cret", "https://staging.example.com"),
        ] {
            ok(call(
                daemon.clone(),
                "vault.set",
                json!({"name": name, "secret": secret, "url": url}),
            )
            .await);
        }
        let merged = ok(call(
            daemon.clone(),
            "vault.merge",
            json!({"keep": "sso", "remove": "sso-2"}),
        )
        .await);
        assert_eq!(merged["same_secret"], false, "{merged}");
        assert!(!merged.to_string().contains("s3cret"), "{merged}");
        let entries = listed(&daemon).await;
        assert_eq!(entries.len(), 1);
        assert_eq!(
            entries[0].urls,
            ["https://dev.example.com", "https://staging.example.com"]
        );
        assert_eq!(
            daemon.vault.read("sso").await.unwrap().as_deref(),
            Some("ss0-s3cret-value")
        );
        assert_eq!(daemon.vault.read("sso-2").await.unwrap(), None);
    }

    /// #2780: a request to follow an address is answered by no entry of its name.
    #[tokio::test]
    async fn an_entry_of_the_name_of_an_address_closes_no_request_to_follow_it() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path());
        let asked = daemon
            .write(|store| {
                store.create_agent(
                    &crate::daemon::tests::an_agent("a1"),
                    ("agent.created", json!({})),
                )?;
                let event = store.append_agent_event(
                    "a1",
                    "vault.asked",
                    json!({"agent": "a1", "project": "app", "name": "work", "why": "to prepare",
                        "proposal": "follow", "follow": {"id": null}}),
                    false,
                )?;
                Ok((event.seq, event))
            })
            .unwrap();
        receive(&daemon, &json!({"name": "work"}), "w0rk-s3cret", "server")
            .await
            .unwrap();
        assert!(open_ask(&daemon, asked).is_ok(), "shared");
        let other = json!({"name": "home", "secret": "h0me-s3cret"});
        ok(call(daemon.clone(), "vault.set", other).await);
        let merging = json!({"keep": "work", "remove": "home"});
        ok(call(daemon.clone(), "vault.merge", merging).await);
        assert!(open_ask(&daemon, asked).is_ok(), "merged");
    }

    /// #1935: an accepted proposal to remove an entry deletes its keyring item.
    #[tokio::test]
    async fn accepting_a_removal_deletes_the_keyring_item() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path());
        ok(call(
            daemon.clone(),
            "vault.set",
            json!({"name": "sso", "secret": "ss0-s3cret-value"}),
        )
        .await);
        let proposed = daemon
            .write(|store| {
                store.create_agent(
                    &crate::daemon::tests::an_agent("a1"),
                    ("agent.created", json!({})),
                )?;
                let event = store.append_agent_event(
                    "a1",
                    "vault.asked",
                    json!({"agent": "a1", "project": "app", "name": "sso",
                        "why": "unused", "every": true, "proposal": "remove"}),
                    false,
                )?;
                Ok((event.seq, event))
            })
            .unwrap();
        ok(call(daemon.clone(), "vault.ask_accept", json!({"ask": proposed})).await);
        assert!(listed(&daemon).await.is_empty());
        assert_eq!(daemon.vault.read("sso").await.unwrap(), None);
    }

    /// The connection `notes`, off, whose requests carry the entry `entry`.
    async fn notes_naming(daemon: &std::sync::Arc<Daemon>, entry: &str) {
        ok(crate::extensions::call(
            daemon.clone(),
            "connection.add",
            json!({"name": "notes", "about": "The user's notes.", "enabled": false,
                "url": "https://notes.example.invalid/mcp",
                "secrets": [{"in": "header", "name": "Authorization", "prefix": "Bearer ",
                    "entry": entry}]}),
        )
        .await);
    }

    fn keyring_says(dir: &Path, extra: &str) {
        std::fs::write(
            dir.join("config/keyring.toml"),
            format!("backend = \"memory\"\n{extra}"),
        )
        .unwrap();
    }

    /// The entries by name and uses, the secret of each name asked, and the entries `notes` names.
    async fn state_of(
        daemon: &std::sync::Arc<Daemon>,
        names: &[&str],
    ) -> (Vec<(String, Vec<String>)>, Vec<Option<String>>, Vec<String>) {
        let entries = listed(daemon)
            .await
            .into_iter()
            .map(|entry| (entry.name, entry.bound))
            .collect();
        let mut secrets = Vec::new();
        for name in names {
            secrets.push(daemon.vault.read(name).await.unwrap());
        }
        let naming = names
            .iter()
            .filter(|name| {
                crate::extensions::naming(daemon, name)
                    .unwrap()
                    .contains(&"the connection notes".to_owned())
            })
            .map(|name| (*name).to_owned())
            .collect();
        (entries, secrets, naming)
    }

    /// #1935: a rename the keyring refuses changes no connection either.
    #[tokio::test]
    async fn a_rename_the_keyring_refuses_leaves_the_connections_as_they_were() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path());
        ok(call(
            daemon.clone(),
            "vault.set",
            json!({"name": "sso", "secret": "ss0-s3cret-value"}),
        )
        .await);
        notes_naming(&daemon, "sso").await;
        let before = state_of(&daemon, &["sso", "dev-sso"]).await;
        keyring_says(dir.path(), "locked = true\n");
        let refused = call(
            daemon.clone(),
            "vault.set",
            json!({"name": "sso", "rename": "dev-sso"}),
        )
        .await;
        assert!(refused.is_err());
        keyring_says(dir.path(), "");
        assert_eq!(state_of(&daemon, &["sso", "dev-sso"]).await, before);
    }

    /// #1935: a rename whose connection edit is refused, after the keyring item moved and the
    /// store wrote the new name, puts the item and the row back: the old entry is whole.
    #[tokio::test]
    async fn a_rename_a_connection_refuses_leaves_the_old_entry_whole() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path());
        ok(call(
            daemon.clone(),
            "vault.set",
            json!({"name": "sso", "secret": "ss0-s3cret-value"}),
        )
        .await);
        notes_naming(&daemon, "sso").await;
        let before = state_of(&daemon, &["sso", "dev-sso"]).await;
        assert_eq!(before.1[0].as_deref(), Some("ss0-s3cret-value"));
        assert_eq!(before.2, ["sso"]);
        // Bound to another connection alone, the renamed entry is refused by notes' edit.
        let refused = call(
            daemon.clone(),
            "vault.set",
            json!({"name": "sso", "rename": "dev-sso", "for": ["connection:other"]}),
        )
        .await;
        let refused = refused
            .expect_err("the connection's edit should refuse it")
            .message;
        assert!(refused.contains("serves no other use"), "{refused}");
        assert_eq!(state_of(&daemon, &["sso", "dev-sso"]).await, before);
    }

    /// #1935: a merge whose delete of the other item the keyring refuses changes nothing.
    #[tokio::test]
    async fn a_merge_the_keyring_refuses_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path());
        for (name, secret) in [("sso", "ss0-s3cret-value"), ("sso-2", "an0ther-s3cret")] {
            ok(call(
                daemon.clone(),
                "vault.set",
                json!({"name": name, "secret": secret, "url": format!("https://{name}.example.com")}),
            )
            .await);
        }
        notes_naming(&daemon, "sso-2").await;
        let listed_before = listed(&daemon).await;
        let before = state_of(&daemon, &["sso", "sso-2"]).await;
        keyring_says(dir.path(), "fail_deletes = 1\n");
        let refused = call(
            daemon.clone(),
            "vault.merge",
            json!({"keep": "sso", "remove": "sso-2"}),
        )
        .await;
        let refused = refused.expect_err("the delete is refused").message;
        assert!(refused.contains("refused to delete"), "{refused}");
        let mut after = listed(&daemon).await;
        for entry in after.iter_mut() {
            entry.updated_at = listed_before
                .iter()
                .find(|was| was.name == entry.name)
                .unwrap()
                .updated_at;
        }
        assert_eq!(after, listed_before);
        assert_eq!(state_of(&daemon, &["sso", "sso-2"]).await, before);
    }

    /// #1935: a merge whose connection edit is refused, after the store and the keyring changed,
    /// puts both entries and both secrets back.
    #[tokio::test]
    async fn a_merge_a_connection_refuses_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path());
        ok(call(
            daemon.clone(),
            "vault.set",
            json!({"name": "sso", "secret": "ss0-s3cret-value", "for": ["connection:other"]}),
        )
        .await);
        ok(call(
            daemon.clone(),
            "vault.set",
            json!({"name": "sso-2", "secret": "an0ther-s3cret"}),
        )
        .await);
        notes_naming(&daemon, "sso-2").await;
        let listed_before = listed(&daemon).await;
        let before = state_of(&daemon, &["sso", "sso-2"]).await;
        assert_eq!(before.2, ["sso-2"]);
        let refused = call(
            daemon.clone(),
            "vault.merge",
            json!({"keep": "sso", "remove": "sso-2"}),
        )
        .await;
        let refused = refused
            .expect_err("notes' edit should refuse sso, bound to another")
            .message;
        assert!(refused.contains("serves no other use"), "{refused}");
        let mut after = listed(&daemon).await;
        for entry in after.iter_mut() {
            entry.updated_at = listed_before
                .iter()
                .find(|was| was.name == entry.name)
                .unwrap()
                .updated_at;
        }
        assert_eq!(after, listed_before);
        assert_eq!(state_of(&daemon, &["sso", "sso-2"]).await, before);
    }
}

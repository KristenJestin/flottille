//! The keys of Flottille's own features (`docs/vault.md`, "Feature keys"): the tracker's Jira API
//! token, set in the tracker's settings, and the web search's Brave Search API key, set in the web
//! tool's. Each is an item of the keyring of its own, never a vault
//! entry: agents never see it, the `vault` tool never lists it, and the vault shows it read-only.
//! Its secret follows the vault's rules: write-only, masked from the moment it is set, never in an
//! answer, an event, a log or an error.

use std::sync::Arc;

use flottille_core::declared::ProjectTracker;
use flottille_core::secrets::{self, VAULT_SHORTEST};
use flottille_core::store::now_ms;
use flottille_core::vault::{
    self as uses, FeatureKey, feature_said, feature_setting, feature_use_refused,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::daemon::Daemon;
use crate::projects::Failure;
use crate::vault::{Item, LOCKED, writing};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Set {
    feature: String,
    /// The account that goes with it; left out or empty, none.
    account: Option<String>,
    /// Left out, the key that is set keeps its secret, which is never read to do so.
    secret: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Named {
    feature: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Lend {
    feature: String,
    /// The new vault entry's name.
    name: String,
    /// The use the entry is lent to.
    #[serde(rename = "for")]
    bound: String,
}

pub async fn call(daemon: Arc<Daemon>, method: &str, params: Value) -> Result<Value, Failure> {
    let params = if params.is_null() { json!({}) } else { params };
    match method {
        "key.list" => {
            // A key of a project that is gone is no key of any feature: never listed.
            let projects = project_names(&daemon);
            let kept: Vec<FeatureKey> = daemon
                .read(|store| store.feature_keys())?
                .into_iter()
                .filter(|key| {
                    feature_setting(&key.feature)
                        .and_then(|setting| setting["project"].as_str().map(str::to_owned))
                        .is_none_or(|project| projects.contains(&project))
                })
                .collect();
            let mut keys: Vec<Value> = kept.iter().map(FeatureKey::to_json).collect();
            for feature in features(&daemon) {
                if !kept.iter().any(|key| key.feature == feature) {
                    keys.push(json!({"feature": feature, "said": feature_said(&feature),
                        "setting": feature_setting(&feature), "state": "missing"}));
                }
            }
            keys.sort_by(|a, b| a["feature"].as_str().cmp(&b["feature"].as_str()));
            Ok(json!({"keys": keys}))
        }
        "key.set" => {
            // Whatever goes wrong is said without the secret the call carried.
            let given = params["secret"].as_str().unwrap_or_default().to_owned();
            set(&daemon, params).await.map_err(|failure| Failure {
                message: masked_of(&failure.message, &given),
                ..failure
            })
        }
        "key.remove" => {
            let Named { feature } = serde_json::from_value(params)?;
            let _writing = writing(&feature).await;
            if !kept(&daemon, &feature)?.is_some() {
                return Err(Failure::new(
                    "not-found",
                    format!("no key is set for {feature}"),
                ));
            }
            // The secret first: a keyring that refuses (locked) leaves the key whole.
            daemon
                .vault
                .delete_item(Item::Feature(&feature))
                .await
                .map_err(unavailable)?;
            daemon.write(|store| store.remove_feature_key(&feature))?;
            Ok(json!({"removed": feature}))
        }
        "key.lend" => {
            let Lend {
                feature,
                name,
                bound,
            } = serde_json::from_value(params)?;
            lend(&daemon, &feature, &name, &bound).await
        }
        "key.told" => {
            let Named { feature } = serde_json::from_value(params)?;
            let _writing = writing(&feature).await;
            let Some(mut key) = kept(&daemon, &feature)? else {
                return Err(Failure::new(
                    "not-found",
                    format!("no key is set for {feature}"),
                ));
            };
            key.moved_from = None;
            key.made_from = None;
            key.left.clear();
            daemon.write(|store| store.put_feature_key(&key))?;
            Ok(key.to_json())
        }
        method => Err(Failure::new(
            "unknown-method",
            format!("unknown method `{method}`"),
        )),
    }
}

/// The names of the projects this machine has.
fn project_names(daemon: &Daemon) -> Vec<String> {
    let projects = daemon.projects.lock().unwrap();
    projects
        .registry()
        .load_all()
        .map(|loaded| loaded.projects.into_iter().map(|p| p.name).collect())
        .unwrap_or_default()
}

/// How long the removal of a project waits for the keyring, its name held meanwhile.
const KEYRING_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

/// The key of the tracker of the project `project` goes with it: its keyring item first, then its
/// row. A keyring that refuses, or that waits for the user to unlock it, leaves both, said in the
/// log; the list never shows it.
pub async fn forget_project(daemon: &Daemon, project: &str) {
    let feature = uses::tracker(project);
    let _writing = writing(&feature).await;
    if !has(daemon, &feature) {
        return;
    }
    let deleting = daemon.vault.delete_item(Item::Feature(&feature));
    let deleted = tokio::time::timeout(KEYRING_WAIT, deleting).await;
    if let Err(why) = deleted.unwrap_or_else(|_| Err("it does not answer".to_owned())) {
        eprintln!("flottille daemon: the key of {feature} stays in the keyring: {why}");
        return;
    }
    if let Err(error) = daemon.write(|store| store.remove_feature_key(&feature)) {
        eprintln!("flottille daemon: the key of {feature}: {error}");
    }
}

/// The features that take a key now: the web search, and the tracker of each project whose
/// tracker is Jira.
fn features(daemon: &Daemon) -> Vec<String> {
    let mut features = vec![crate::web::BRAVE_KEY.to_owned()];
    let projects = daemon.projects.lock().unwrap();
    let Ok(loaded) = projects.registry().load_all() else {
        return features;
    };
    features.extend(
        loaded
            .projects
            .iter()
            .filter(|project| matches!(project.tracker, Some(ProjectTracker::Jira { .. })))
            .map(|project| uses::tracker(&project.name)),
    );
    features
}

/// The key of `feature` the store keeps, if any.
fn kept(daemon: &Daemon, feature: &str) -> Result<Option<FeatureKey>, Failure> {
    Ok(daemon
        .read(|store| store.feature_keys())?
        .into_iter()
        .find(|key| key.feature == feature))
}

/// Whether `feature` has a key set: a feature that reads it refuses before anyone is asked when it
/// has none.
pub fn has(daemon: &Daemon, feature: &str) -> bool {
    kept(daemon, feature).is_ok_and(|key| key.is_some())
}

/// The key of `feature` from its setting: its secret into the keyring, masked before it is kept
/// anywhere; its account and state into the store.
async fn set(daemon: &Daemon, params: Value) -> Result<Value, Failure> {
    if !params["secret"].is_string() && !params["secret"].is_null() {
        return Err(Failure::new("invalid-params", "the secret is a text"));
    }
    let asked: Set = serde_json::from_value(params)?;
    let feature = asked.feature.trim().to_owned();
    if !features(daemon).contains(&feature) {
        return Err(Failure::refused(format!(
            "no feature of Flottille takes a key as {feature}: the web search's is web:brave, \
             a project's tracker is tracker:<project>, and its tracker is Jira"
        )));
    }
    if let Some(secret) = &asked.secret
        && secret.chars().count() < VAULT_SHORTEST
    {
        return Err(Failure::refused(format!(
            "a key is {VAULT_SHORTEST} characters at least: a shorter one could not be masked \
             without masking ordinary words"
        )));
    }
    let account = asked
        .account
        .map(|account| account.trim().to_owned())
        .filter(|account| !account.is_empty());
    let _writing = writing(&feature).await;
    let existing = kept(daemon, &feature)?;
    if asked.secret.is_none() && existing.is_none() {
        return Err(Failure::refused(format!(
            "{} has no key yet: type it",
            feature_said(&feature).unwrap_or_else(|| feature.clone())
        )));
    }
    if account.is_none() && feature.starts_with("tracker:") {
        return Err(Failure::refused(
            "the tracker's key needs its account, the Jira account's e-mail: Jira's API takes it \
             with the token",
        ));
    }
    let account_was = existing.as_ref().and_then(|key| key.account.clone());
    if let Some(secret) = &asked.secret {
        secrets::add_vault_login(account.as_deref(), secret);
        daemon
            .vault
            .store_item(Item::Feature(&feature), secret)
            .await
            .map_err(unavailable)?;
    } else if account != account_was {
        // Read by the daemon alone, to mask the new Basic form; a locked keyring masks it when
        // the key is used.
        if let Ok(Some(secret)) = daemon.vault.read_item(Item::Feature(&feature)).await {
            secrets::add_vault_login(account.as_deref(), &secret);
        }
    }
    let key = FeatureKey {
        feature,
        account,
        updated_at: now_ms(),
        // A new secret has not been refused yet; an account changed may make the old one work.
        refused: asked.secret.is_none()
            && account_was == existing.as_ref().and_then(|key| key.account.clone())
            && existing.as_ref().is_some_and(|key| key.refused),
        moved_from: existing.as_ref().and_then(|key| key.moved_from.clone()),
        made_from: existing.as_ref().and_then(|key| key.made_from.clone()),
        left: existing.map(|key| key.left).unwrap_or_default(),
    };
    daemon.write(|store| store.put_feature_key(&key))?;
    Ok(key.to_json())
}

/// "Lend it to agents too": a vault entry `name` made by the daemon from the key of `feature`,
/// bound to `bound`, its secret copied in the keyring without any client seeing it. A second
/// secret: changing one never changes the other.
async fn lend(
    daemon: &Arc<Daemon>,
    feature: &str,
    name: &str,
    bound: &str,
) -> Result<Value, Failure> {
    if let Some(why) = feature_use_refused(bound) {
        return Err(Failure::refused(why));
    }
    let Some(key) = kept(daemon, feature)? else {
        return Err(Failure::new(
            "not-found",
            format!("no key is set for {feature}"),
        ));
    };
    if daemon
        .read(|store| store.vault_entries())?
        .iter()
        .any(|entry| entry.name == name)
    {
        return Err(Failure::refused(format!(
            "the vault already has an entry {name}: choose another name"
        )));
    }
    let secret = read(daemon, feature).await.map_err(unavailable)?;
    let params = json!({"name": name, "secret": secret, "username": key.account,
        "description": format!("Lent from the key of {}", feature_said(feature)
            .map(|said| said.to_lowercase())
            .unwrap_or_else(|| feature.to_owned())),
        "for": [bound]});
    crate::vault::call(daemon.clone(), "vault.set", params)
        .await
        .map_err(|failure| Failure {
            message: masked_of(&failure.message, &secret),
            ..failure
        })
}

/// How long a feature's use of its key waits for the keyring: no tool call waits for a human.
const SECRET_WAIT: std::time::Duration = std::time::Duration::from_secs(3);

/// The secret of the key of `feature`, read by the daemon for the feature itself to put where it
/// goes: never to be returned, logged or shown.
async fn read(daemon: &Daemon, feature: &str) -> Result<String, String> {
    tokio::time::timeout(SECRET_WAIT, daemon.vault.read_item(Item::Feature(feature)))
        .await
        .map_err(|_| format!("the keyring did not answer in time: {LOCKED}"))??
        .ok_or_else(|| {
            format!(
                "the keyring no longer holds the key of {}: set it again in its settings",
                feature_said(feature)
                    .map(|said| said.to_lowercase())
                    .unwrap_or_else(|| feature.to_owned())
            )
        })
}

/// The account and the secret of the key of `feature`, for that feature's own use; masked at the
/// moment of use.
pub async fn secret(daemon: &Daemon, feature: &str) -> Result<(Option<String>, String), String> {
    let key = kept(daemon, feature)
        .map_err(|failure| failure.message)?
        .ok_or_else(|| format!("no key is set for {feature}"))?;
    let secret = read(daemon, feature).await?;
    secrets::add_vault_login(key.account.as_deref(), &secret);
    Ok((key.account, secret))
}

/// Says whether the service of `feature` refused its key the last time it was used: the setting
/// shows it beside the key. Written only when it changes.
fn answered(daemon: &Daemon, feature: &str, refused: bool) {
    let Ok(Some(mut key)) = kept(daemon, feature) else {
        return;
    };
    if key.refused != refused {
        key.refused = refused;
        if let Err(failure) = daemon.write(|store| store.put_feature_key(&key)) {
            eprintln!("flottille daemon: the key of {feature}: {}", failure);
        }
    }
}

/// What the service of `feature` answered to its key: `401` marks it refused, a success clears
/// that; any other answer says nothing of the key.
pub fn heard(daemon: &Daemon, feature: &str, status: http::StatusCode) {
    if status == http::StatusCode::UNAUTHORIZED {
        answered(daemon, feature, true);
    } else if status.is_success() {
        answered(daemon, feature, false);
    }
}

/// Masks the value of every feature's key from the daemon's start, as the vault's.
pub async fn load(daemon: &Daemon) {
    let Ok(keys) = daemon.read(|store| store.feature_keys()) else {
        return;
    };
    for key in keys {
        match daemon.vault.read_item(Item::Feature(&key.feature)).await {
            Ok(Some(secret)) => secrets::add_vault_login(key.account.as_deref(), &secret),
            Ok(None) => {}
            Err(why) => eprintln!("flottille daemon: the key of {}: {why}", key.feature),
        }
    }
}

/// The upgrade to feature keys (#1808), once for each project's tracker: the entry the project's
/// file names as `worklog_token` (seen by the project), or else the first bound to its worklog,
/// becomes the tracker's key. Bound to that worklog alone, its keyring item is moved as it is (no
/// secret read); bound to more, or to nothing, the daemon copies it into a second item and the
/// entry stays. Every entry bound to the worklog loses that use; one neither moved nor copied stays
/// in the vault, never deleted, named in the key's `left` for the window to say once. A keyring
/// that refuses (locked) leaves the project for the next start; once done, it is never done again,
/// so a key removed afterwards is not made anew.
pub async fn upgrade(daemon: &Daemon) {
    let (Ok(entries), Ok(done)) = (
        daemon.read(|store| store.vault_entries()),
        daemon.read(|store| store.features_upgraded()),
    ) else {
        return;
    };
    let projects = {
        let projects = daemon.projects.lock().unwrap();
        projects
            .registry()
            .load_all()
            .map(|loaded| loaded.projects)
            .unwrap_or_default()
    };
    for project in projects {
        let feature = uses::tracker(&project.name);
        let worklog = uses::worklog(&project.name);
        let named = match &project.tracker {
            Some(ProjectTracker::Jira { worklog_token, .. }) => worklog_token.clone(),
            _ => None,
        };
        let bound = entries.iter().any(|entry| entry.bound.contains(&worklog));
        if done.contains(&feature) || (!bound && named.is_none()) {
            continue;
        }
        match upgraded(daemon, &project.name, named.as_deref(), &entries).await {
            Ok(()) => {
                if let Err(error) = daemon.write(|store| store.feature_upgraded(&feature)) {
                    eprintln!("flottille daemon: the upgrade of {feature}: {error}");
                }
            }
            Err(why) => eprintln!(
                "flottille daemon: the tracker of the project {} is upgraded at the next start: \
                 {why}",
                project.name
            ),
        }
    }
}

async fn upgraded(
    daemon: &Daemon,
    project: &str,
    named: Option<&str>,
    entries: &[flottille_core::vault::Entry],
) -> Result<(), String> {
    let feature = uses::tracker(project);
    let worklog = uses::worklog(project);
    let _writing = writing(&feature).await;
    let fits = |entry: &&flottille_core::vault::Entry| {
        entry.seen_by(project) && (entry.bound.is_empty() || entry.bound.contains(&worklog))
    };
    // The one the worklog read: the file's, when the project sees it; else the first bound.
    let chosen = named
        .and_then(|name| entries.iter().filter(fits).find(|entry| entry.name == name))
        .or_else(|| {
            entries
                .iter()
                .filter(fits)
                .find(|entry| entry.bound.contains(&worklog))
        });
    let keyed = kept(daemon, &feature)
        .map_err(|failure| failure.message)?
        .is_some();
    let (mut moved, mut made) = (None, None);
    if let (Some(chosen), false) = (chosen, keyed) {
        if chosen.bound == [worklog.clone()] {
            let found = daemon
                .vault
                .move_item(Item::Entry(&chosen.name), Item::Feature(&feature))
                .await?;
            // Moved by a start cut before it wrote the key's row: the item is the key already.
            if !found
                && daemon
                    .vault
                    .read_item(Item::Feature(&feature))
                    .await?
                    .is_none()
            {
                return Err(format!(
                    "the keyring holds no secret for the vault entry {}",
                    chosen.name
                ));
            }
            moved = Some(chosen.name.clone());
        } else {
            let secret = daemon
                .vault
                .read_item(Item::Entry(&chosen.name))
                .await?
                .ok_or_else(|| {
                    format!(
                        "the keyring holds no secret for the vault entry {}",
                        chosen.name
                    )
                })?;
            daemon
                .vault
                .store_item(Item::Feature(&feature), &secret)
                .await?;
            made = Some(chosen.name.clone());
        }
    }
    let mut left = Vec::new();
    for entry in entries
        .iter()
        .filter(|entry| entry.bound.contains(&worklog))
    {
        if moved.as_ref() == Some(&entry.name) {
            continue;
        }
        let mut kept = entry.clone();
        kept.bound.retain(|bound| bound != &worklog);
        daemon
            .write(|store| store.put_vault_entry(&kept))
            .map_err(|error| error.to_string())?;
        if made.as_ref() != Some(&entry.name) {
            left.push(entry.name.clone());
        }
    }
    if let Some(chosen) = chosen.filter(|_| moved.is_some() || made.is_some()) {
        let key = FeatureKey {
            feature: feature.clone(),
            account: chosen.username.clone(),
            updated_at: now_ms(),
            refused: false,
            moved_from: moved.clone(),
            made_from: made,
            left,
        };
        daemon
            .write(|store| store.put_feature_key(&key))
            .map_err(|error| error.to_string())?;
    } else if let (Some(mut key), false) = (
        kept(daemon, &feature).map_err(|failure| failure.message)?,
        left.is_empty(),
    ) {
        key.left = left;
        daemon
            .write(|store| store.put_feature_key(&key))
            .map_err(|error| error.to_string())?;
    }
    // The moved entry's item is the key's now: its row goes last, so that a start cut before
    // finds it again.
    if let Some(name) = moved {
        daemon
            .write(|store| store.remove_vault_entry(&name))
            .map_err(|error| error.to_string())?;
    }
    Ok(())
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

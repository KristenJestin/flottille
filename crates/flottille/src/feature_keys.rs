//! The keys of Flottille's own features (`docs/vault.md`, "Feature keys"): the tracker's Jira API
//! token, set in the tracker's settings. Each is an item of the keyring of its own, never a vault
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
            let kept = daemon.read(|store| store.feature_keys())?;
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
            daemon.write(|store| store.put_feature_key(&key))?;
            Ok(key.to_json())
        }
        method => Err(Failure::new(
            "unknown-method",
            format!("unknown method `{method}`"),
        )),
    }
}

/// The features that take a key now: the tracker of each project whose tracker is Jira.
fn features(daemon: &Daemon) -> Vec<String> {
    let projects = daemon.projects.lock().unwrap();
    let Ok(loaded) = projects.registry().load_all() else {
        return Vec::new();
    };
    loaded
        .projects
        .iter()
        .filter(|project| matches!(project.tracker, Some(ProjectTracker::Jira { .. })))
        .map(|project| uses::tracker(&project.name))
        .collect()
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
            "no feature of Flottille takes a key as {feature}: a project's tracker is \
             tracker:<project>, and its tracker is Jira"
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
        made_from: existing.and_then(|key| key.made_from),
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
pub fn answered(daemon: &Daemon, feature: &str, refused: bool) {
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

/// The upgrade to feature keys (#1808), at each start until nothing is left of it: an entry of a
/// worklog's alone becomes the tracker's key, its keyring item moved as it is (no secret read);
/// an entry the worklog shares with a connection, or an unbound one a tracker names, stays in the
/// vault and the key is made from it, a second keyring item the daemon writes. A keyring that
/// refuses (locked) leaves it for the next start.
pub async fn upgrade(daemon: &Daemon) {
    let Ok(entries) = daemon.read(|store| store.vault_entries()) else {
        return;
    };
    let named: Vec<(String, String)> = {
        let projects = daemon.projects.lock().unwrap();
        projects
            .registry()
            .load_all()
            .map(|loaded| loaded.projects)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|project| match project.tracker {
                Some(ProjectTracker::Jira {
                    worklog_token: Some(entry),
                    ..
                }) => Some((uses::tracker(&project.name), entry)),
                _ => None,
            })
            .collect()
    };
    for entry in entries {
        let worklogs: Vec<String> = entry
            .bound
            .iter()
            .filter_map(|bound| bound.strip_prefix("worklog:"))
            .map(uses::tracker)
            .chain(
                named
                    .iter()
                    .filter(|(_, name)| entry.bound.is_empty() && name == &entry.name)
                    .map(|(feature, _)| feature.clone()),
            )
            .collect();
        if worklogs.is_empty() {
            continue;
        }
        if let Err(why) = upgraded(daemon, &entry, &worklogs).await {
            eprintln!(
                "flottille daemon: the vault entry {} stays as it is until the next start: {why}",
                entry.name
            );
        }
    }
}

async fn upgraded(
    daemon: &Daemon,
    entry: &flottille_core::vault::Entry,
    features: &[String],
) -> Result<(), String> {
    let _writing = writing(&entry.name).await;
    let lent: Vec<String> = entry
        .bound
        .iter()
        .filter(|bound| !bound.starts_with("worklog:"))
        .cloned()
        .collect();
    let keys = daemon
        .read(|store| store.feature_keys())
        .map_err(|error| error.to_string())?;
    let missing: Vec<&String> = features
        .iter()
        .filter(|feature| !keys.iter().any(|key| &key.feature == *feature))
        .collect();
    let key = |feature: &str, moved: bool| FeatureKey {
        feature: feature.to_owned(),
        account: entry.username.clone(),
        updated_at: now_ms(),
        refused: false,
        moved_from: moved.then(|| entry.name.clone()),
        made_from: (!moved).then(|| entry.name.clone()),
    };
    // Bound to one worklog and nothing else: the item itself becomes the key.
    if let ([feature], true, false) = (missing.as_slice(), lent.is_empty(), entry.bound.is_empty())
    {
        if !daemon
            .vault
            .move_item(Item::Entry(&entry.name), Item::Feature(feature))
            .await?
        {
            return Err("the keyring holds no secret for it".into());
        }
        daemon
            .write(|store| store.put_feature_key(&key(feature, true)))
            .map_err(|error| error.to_string())?;
        daemon
            .write(|store| store.remove_vault_entry(&entry.name))
            .map_err(|error| error.to_string())?;
        return Ok(());
    }
    if !missing.is_empty() {
        let secret = daemon
            .vault
            .read_item(Item::Entry(&entry.name))
            .await?
            .ok_or("the keyring holds no secret for it")?;
        for feature in &missing {
            daemon
                .vault
                .store_item(Item::Feature(feature), &secret)
                .await?;
            daemon
                .write(|store| store.put_feature_key(&key(feature, false)))
                .map_err(|error| error.to_string())?;
        }
    }
    // What is left of the entry is what it lends; one that lent nothing else goes.
    if entry.bound.is_empty() {
        return Ok(());
    }
    if lent.is_empty() {
        daemon.vault.delete_item(Item::Entry(&entry.name)).await?;
        daemon
            .write(|store| store.remove_vault_entry(&entry.name))
            .map_err(|error| error.to_string())?;
    } else {
        let mut kept = entry.clone();
        kept.bound = lent;
        daemon
            .write(|store| store.put_vault_entry(&kept))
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

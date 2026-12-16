//! The settings of all machines (`docs/remote.md`, "Settings for all machines"): those a machine
//! often overrides (new sessions' provider, model and effort and their title rule, the judge's, compactor's and review's
//! models, Sessions, the workspaces folder when it is a `~/…` template, the check for updates and
//! the `https://` connections), then the guidance and the rest of "Shared, personal" (the rules
//! for every project, the judge's, the compaction's and Review's guidance, long tool results,
//! Specs' language and mode, the automatic subscriptions, Review's passes and the shade). Each is a
//! value of all machines as About you is (`crate::shared`),
//! text under its name, changed by `settings.share`, which the user's device signs, and read by
//! the setting's own loader while this machine chose none. `settings.shared` says what all
//! machines hold, what this machine overrides and what it lacks; `settings.use_all` drops its own.
//!
//! No secret is a value: nothing here takes a vault value, a token, a key or a project's
//! `[variables]`, and a connection that names a vault entry, runs a program or is reached in
//! clear is not shared. Each machine signs in to a shared connection for itself. A guidance is
//! free text: one that holds a secret (what masking would change) is refused when it is shared and
//! when a machine receives it.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use flottille_core::provider::{self, Settings};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::daemon::Daemon;
use crate::extensions;
use crate::projects::Failure;
use crate::{appearance, compaction, inactive, judge, providers, results, rules, updates};

/// The method whose signed request changes these values for all machines.
pub const SHARE: &str = "settings.share";

/// The passes of a review whose model is one of the values, as `review.<pass>_model`.
const PASSES: [&str; 5] = ["spec", "bugs", "standards", "security", "verifier"];

const CONNECTIONS: &str = extensions::SHARED_CONNECTIONS;

/// The guidance texts among these values, free text each: none may hold a secret.
const TEXTS: [&str; 8] = [
    rules::SHARED,
    judge::SHARED,
    compaction::SHARED_GUIDANCE,
    "review.guidance",
    "review.guidance.spec",
    "review.guidance.bugs",
    "review.guidance.standards",
    "review.guidance.security",
];

/// The settings of an extension among these values, `<extension>.<key>`, each the JSON text of
/// what `extension.set` takes.
const EXTENSION_SETTINGS: [&str; 6] = [
    "specs.language",
    "specs.mode",
    "autosubscriptions.created_pull",
    "autosubscriptions.branch_pull",
    "autosubscriptions.ticket",
    "review.passes",
];

/// The names of these values: each is also in `flottille_link::SHARED_NAMES`, which the hub keeps
/// to.
pub const NAMES: [&str; 34] = [
    provider::NEW_SESSION,
    provider::TITLE_RULE,
    provider::JUDGE,
    compaction::SHARED,
    "review.spec_model",
    "review.bugs_model",
    "review.standards_model",
    "review.security_model",
    "review.verifier_model",
    inactive::SHARED_DAYS,
    inactive::SHARED_RESUME,
    inactive::SHARED_REMIND,
    flottille_core::place::SHARED,
    updates::SHARED,
    CONNECTIONS,
    rules::SHARED,
    judge::SHARED,
    compaction::SHARED_GUIDANCE,
    "review.guidance",
    "review.guidance.spec",
    "review.guidance.bugs",
    "review.guidance.standards",
    "review.guidance.security",
    results::SHARED_LIMIT,
    results::SHARED_UNCHANGED,
    results::SHARED_OUTLINE,
    results::SHARED_FILTERS,
    appearance::SHARED_SHADE,
    "specs.language",
    "specs.mode",
    "autosubscriptions.created_pull",
    "autosubscriptions.branch_pull",
    "autosubscriptions.ticket",
    "review.passes",
];

/// The guidance of an extension's (Review's) the value `name` is, and its part.
fn guidance_of(name: &str) -> Option<(&str, Option<&str>)> {
    let (extension, rest) = name.split_once(".guidance")?;
    match rest.strip_prefix('.') {
        Some(part) => Some((extension, Some(part))),
        None if rest.is_empty() => Some((extension, None)),
        None => None,
    }
}

/// Why a text holds a secret, if it does: what masking would change, a vault value or a token.
fn holds_a_secret(name: &str, value: &str) -> Result<(), String> {
    match flottille_core::secrets::mask(value, &Default::default()) == value {
        true => Ok(()),
        false => Err(format!(
            "{name} holds a secret: keep secrets in the vault and name the entry instead"
        )),
    }
}

/// Why `value` cannot be the value `name`. The empty text clears a value, and is always taken.
/// Only what is true on every machine is checked here: what one machine lacks (a model, a
/// provider) is ignored there.
fn check(name: &str, value: &str) -> Result<(), String> {
    if !NAMES.contains(&name) {
        return Err(format!("{name} is no value of all machines"));
    }
    if value.is_empty() {
        return Ok(());
    }
    if TEXTS.contains(&name) {
        holds_a_secret(name, value)?;
    }
    match name {
        rules::SHARED => rules::check(value),
        judge::SHARED => judge::check(value),
        compaction::SHARED_GUIDANCE => compaction::check_guidance(value),
        results::SHARED_LIMIT => results::shared_limit(value).map(drop),
        results::SHARED_UNCHANGED | results::SHARED_OUTLINE | results::SHARED_FILTERS => {
            results::shared_unchanged(value).map(drop)
        }
        appearance::SHARED_SHADE => appearance::shared_shade(value),
        name if TEXTS.contains(&name) => {
            let (extension, _) = guidance_of(name).expect("a guidance's name");
            extensions::guidance::check(extension, value)
        }
        name if EXTENSION_SETTINGS.contains(&name) => {
            let (extension, key) = name.split_once('.').expect("<extension>.<key>");
            extensions::shared_value(extension, key, value).map(drop)
        }
        provider::NEW_SESSION => provider::shared_new_session(value).map(drop),
        // Free text as the rules are: masked before it is sealed, so one holding a secret is
        // refused, on sending and on receipt.
        provider::TITLE_RULE => {
            holds_a_secret(name, value)?;
            provider::check_title_rule(value).map(drop)
        }
        provider::JUDGE => provider::shared_judge(value).map(drop),
        compaction::SHARED => compaction::shared_compactor(value).map(drop),
        inactive::SHARED_DAYS => inactive::shared_days(value).map(drop),
        inactive::SHARED_RESUME => inactive::shared_resume(value).map(drop),
        inactive::SHARED_REMIND => inactive::shared_remind(value).map(drop),
        updates::SHARED => updates::shared_check(value).map(drop),
        flottille_core::place::SHARED => {
            // A folder this very machine cannot take (inside one of its own) is said where it
            // is read: only the form is every machine's.
            let home = std::path::Path::new("/home/anyone");
            let avoid = flottille_core::place::Avoid {
                config: None,
                data: std::path::Path::new("/data"),
                home: Some(home),
            };
            flottille_core::place::shared(value, &avoid).map(drop)
        }
        CONNECTIONS => extensions::shared_connections(value).map(drop),
        _ => extensions::shared_model(value).map(drop),
    }
    .map_err(|why| format!("{name}: {why}"))
}

/// The value `name` as a machine keeps it from another: none when `settings.share` would refuse
/// it, a guidance holding a secret among them.
pub(crate) fn received(name: &str, value: &str) -> Option<String> {
    check(name, value).ok().map(|()| value.to_owned())
}

/// All machines' text of the guidance `name` this machine follows while it has none of its own:
/// none without a hub, while none is shared, or when it holds a secret (a vault entry added since
/// it was checked).
pub fn text(paths: &flottille_core::paths::Paths, name: &str) -> Option<String> {
    if !TEXTS.contains(&name) {
        return None;
    }
    flottille_core::all_machines::value(paths, name)
        .filter(|text| !text.trim().is_empty() && holds_a_secret(name, text).is_ok())
}

/// Flottille's default of each value of the guidance and the rest, as its value says it: what All
/// machines shows while no value of all machines is there.
fn defaults() -> Map<String, Value> {
    let mut defaults = Map::new();
    defaults.insert(rules::SHARED.into(), json!(rules::DEFAULT));
    // No rule: Flottille's title guidance alone.
    defaults.insert(provider::TITLE_RULE.into(), json!(""));
    defaults.insert(judge::SHARED.into(), json!(judge::DEFAULT));
    defaults.insert(
        compaction::SHARED_GUIDANCE.into(),
        json!(compaction::DEFAULT),
    );
    for name in TEXTS {
        if let Some((extension, part)) = guidance_of(name) {
            let default = match part {
                Some(_) => String::new(),
                None => extensions::guidance::default_of(extension).unwrap_or_default(),
            };
            defaults.insert(name.into(), json!(default));
        }
    }
    defaults.insert(
        results::SHARED_LIMIT.into(),
        json!(results::DEFAULT_LIMIT.to_string()),
    );
    defaults.insert(results::SHARED_UNCHANGED.into(), json!("false"));
    defaults.insert(results::SHARED_OUTLINE.into(), json!("true"));
    defaults.insert(results::SHARED_FILTERS.into(), json!("true"));
    defaults.insert(appearance::SHARED_SHADE.into(), json!("dark"));
    for name in EXTENSION_SETTINGS {
        let (extension, key) = name.split_once('.').expect("<extension>.<key>");
        if let Some(default) = extensions::default_value(extension, key) {
            defaults.insert(name.into(), json!(default));
        }
    }
    defaults
}

/// All machines' values of these settings, by name; none without a hub.
fn all(daemon: &Daemon) -> Option<BTreeMap<String, String>> {
    let link = daemon.link()?.ok()?;
    let values = link.control.get()?.shared()?;
    Some(
        values
            .into_iter()
            .filter(|(name, kept)| NAMES.contains(&name.as_str()) && !kept.value.is_empty())
            .map(|(name, kept)| (name, kept.value))
            .collect(),
    )
}

/// The names this machine holds itself among those all machines have a value of: each of its
/// connections of its own that differs from the shared one is `connections.<name>`. A choice
/// Flottille picked is none of the user's. Beside them, why each value whose file of this
/// machine's cannot be read is ignored here: that file fails its value alone.
fn own(
    daemon: &Daemon,
    all: &BTreeMap<String, String>,
) -> Result<(Vec<String>, Map<String, Value>), Failure> {
    let paths = &daemon.paths;
    let invalid = |why| Failure::new("invalid-config", why);
    let providers = Settings::own(paths).map_err(invalid)?;
    let compaction = compaction::Settings::own(paths).map_err(invalid)?;
    let sessions = inactive::own(paths).map_err(invalid)?;
    let mut own = Vec::new();
    let mut unread = Map::new();
    let mut read = |name: &str, holds: Result<bool, String>| {
        holds.unwrap_or_else(|why| {
            unread.insert(name.to_owned(), json!(format!("{why}: it is ignored here")));
            false
        })
    };
    for name in all.keys() {
        let holds = match name.as_str() {
            provider::NEW_SESSION => providers.new_session.is_some(),
            provider::TITLE_RULE => providers.new_session_title_rule.is_some(),
            provider::JUDGE => {
                providers.judge_set && !providers.judge.as_ref().is_some_and(|judge| judge.picked)
            }
            compaction::SHARED => {
                compaction.compactor_set && !compaction.compactor.as_ref().is_some_and(|c| c.picked)
            }
            inactive::SHARED_DAYS => sessions.days.is_some(),
            inactive::SHARED_RESUME => sessions.resume.is_some(),
            inactive::SHARED_REMIND => sessions.remind.is_some(),
            flottille_core::place::SHARED => {
                flottille_core::place::says_a_place(&paths.workspaces_place())
            }
            updates::SHARED => updates::own_check(paths).map_err(invalid)?.is_some(),
            // A `rules.md` is this machine's own even empty: its agents follow "no rules", as
            // `rules.set` with an empty text chose.
            rules::SHARED => rules::global(paths)
                .map_err(|failure| invalid(failure.message))?
                .is_some(),
            judge::SHARED => written(&paths.judge()),
            compaction::SHARED_GUIDANCE => written(&compaction::guidance_file(paths)),
            results::SHARED_LIMIT => read(name, results::own_keys(paths).map(|keys| keys.0)),
            results::SHARED_UNCHANGED => read(name, results::own_keys(paths).map(|keys| keys.1)),
            results::SHARED_OUTLINE => read(name, results::own_keys(paths).map(|keys| keys.2)),
            results::SHARED_FILTERS => read(name, results::own_keys(paths).map(|keys| keys.3)),
            appearance::SHARED_SHADE => read(name, appearance::own_shade(paths)),
            name if TEXTS.contains(&name) => {
                let (extension, part) = guidance_of(name).expect("a guidance's name");
                written(&extensions::guidance::file_of(paths, extension, part))
            }
            CONNECTIONS => {
                own.extend(
                    extensions::overridden_connections(paths)
                        .map_err(invalid)?
                        .into_iter()
                        .map(|connection| format!("{CONNECTIONS}.{connection}")),
                );
                false
            }
            review => review
                .split_once('.')
                .is_some_and(|(extension, key)| extensions::own_setting(paths, extension, key)),
        };
        if holds {
            own.push(name.clone());
        }
    }
    Ok((own, unread))
}

/// Whether a guidance file holds a text: one blank is no guidance.
fn written(file: &std::path::Path) -> bool {
    std::fs::read_to_string(file).is_ok_and(|text| !text.trim().is_empty())
}

/// The provider and the model a value names, when it names any.
fn named(name: &str, value: &str) -> Option<(String, Option<String>)> {
    match name {
        provider::NEW_SESSION => provider::shared_new_session(value)
            .ok()
            .map(|chosen| (chosen.provider, chosen.model)),
        provider::JUDGE => provider::shared_judge(value)
            .ok()
            .flatten()
            .map(|judge| (judge.provider, judge.model)),
        compaction::SHARED => compaction::shared_compactor(value)
            .ok()
            .flatten()
            .map(|compactor| (compactor.provider, compactor.model)),
        _ if PASSES
            .iter()
            .any(|pass| name == format!("review.{pass}_model")) =>
        {
            let slot = extensions::shared_model(value).ok()?;
            Some((
                slot["provider"].as_str()?.to_owned(),
                slot["model"].as_str().map(str::to_owned),
            ))
        }
        _ => None,
    }
}

/// `{"all", "own", "ignored", "defaults"}`: all machines' values (`null` without a hub), the
/// names this machine holds itself, why each value this machine cannot follow is ignored here, and
/// Flottille's default of the guidance and the rest, which All machines shows while none is
/// shared.
fn shown(daemon: &Daemon) -> Result<Value, Failure> {
    let Some(all) = all(daemon) else {
        return Ok(json!({"all": null, "own": [], "ignored": {}, "defaults": defaults()}));
    };
    let (own, unread) = own(daemon, &all)?;
    let mut ignored: Map<String, Value> = all
        .iter()
        .filter(|(name, _)| !own.contains(name))
        .filter_map(|(name, value)| {
            let (provider, model) = named(name, value)?;
            let why = providers::lacks(daemon, &provider, model.as_deref())?;
            Some((name.clone(), json!(format!("{why}: it is ignored here"))))
        })
        .collect();
    ignored.extend(unread);
    Ok(json!({"all": all, "own": own, "ignored": ignored, "defaults": defaults()}))
}

/// Why `settings.share` is refused unless the user's device signed it here.
const NOT_SIGNED: &str = "the values of all machines change only as a request signed by the user's \
                          device: change them in the window, on All machines";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Share {
    values: BTreeMap<String, String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UseAll {
    names: Vec<String>,
}

/// Answers a `settings.*` request of the user: `settings.shared`, `settings.check`,
/// `settings.share`, `settings.use_all`. No tool of an agent reaches them.
pub fn call(daemon: &Arc<Daemon>, method: &str, params: Value) -> Result<Value, Failure> {
    match method {
        "settings.shared" => shown(daemon),
        // What `settings.share` would refuse of each value, sent alone as the window sends it:
        // a change of several values is checked whole before any is shared.
        "settings.check" => {
            let Share { values } = serde_json::from_value(params)?;
            let control = daemon
                .link()
                .and_then(Result::ok)
                .and_then(|link| link.control.get().cloned());
            for (name, value) in &values {
                check(name, value).map_err(Failure::refused)?;
                if let Some(control) = &control {
                    control
                        .fits(name, &json!({"values": {name: value}}))
                        .map_err(Failure::refused)?;
                }
            }
            Ok(json!({}))
        }
        SHARE => {
            let Share { values } = serde_json::from_value(params)?;
            if values.is_empty() {
                return Err(Failure::new("invalid-params", "values: none to change"));
            }
            for (name, value) in &values {
                check(name, value).map_err(Failure::refused)?;
            }
            let asked = crate::daemon::asked()
                .filter(|asked| {
                    serde_json::from_str::<Value>(&asked.signed)
                        .is_ok_and(|request| request["signed"]["method"] == SHARE)
                })
                .ok_or_else(|| Failure::refused(NOT_SIGNED))?;
            let control = daemon
                .link()
                .and_then(Result::ok)
                .and_then(|link| link.control.get().cloned())
                .ok_or_else(|| {
                    Failure::refused(
                        "this machine has no hub: turn remote on and pair it to share a value \
                         with all machines",
                    )
                })?;
            let (delivery, lacked) = control.share(&asked.signed).map_err(Failure::refused)?;
            for name in &lacked {
                match values.get(name).map(String::as_str) {
                    // Emptied on a hub that does not keep it: this machine's own choice goes.
                    Some("") => use_all(daemon, name)?,
                    Some(value) => keep_here(daemon, name, value)?,
                    None => {}
                }
            }
            applied(daemon, &values.into_keys().collect::<Vec<_>>());
            let mut answer = shown(daemon)?;
            answer["hub"] = json!(delivery);
            Ok(answer)
        }
        "settings.use_all" => {
            let UseAll { names } = serde_json::from_value(params)?;
            for name in &names {
                use_all(daemon, name)?;
            }
            let changed: Vec<String> = names
                .iter()
                .map(|name| match name.split_once('.') {
                    Some((CONNECTIONS, _)) => CONNECTIONS.to_owned(),
                    _ => name.clone(),
                })
                .collect();
            applied(daemon, &changed);
            shown(daemon)
        }
        method => Err(Failure::new(
            "unknown-method",
            format!("unknown method `{method}`"),
        )),
    }
}

/// The values this machine shared for all machines that the hub open now does not keep (shared
/// while the hub was out of reach, one of before them answering): each is what the same save
/// makes of it online, this machine's own (an empty one drops this machine's own), unless the
/// machine's own was changed after it was shared, which stays. Only once that is written does
/// the value leave the values of all machines, and the user is told which value stays here (as
/// `settings.share_refused`, `kept_here`); one that could not be written waits where it was.
pub fn kept_here(daemon: &Arc<Daemon>, values: crate::shared::Values) {
    // What takes them out, first: with none (a link going), nothing is written, and they wait.
    let Some(control) = daemon
        .link()
        .and_then(Result::ok)
        .and_then(|link| link.control.get().cloned())
    else {
        return;
    };
    let all: BTreeMap<String, String> = values
        .iter()
        .map(|(name, kept)| (name.clone(), kept.value.clone()))
        .collect();
    let held = own(daemon, &all).map_or_else(|_| Vec::new(), |(own, _)| own);
    let mut kept = Vec::new();
    for (name, value) in &values {
        let newer_here = held.contains(name)
            && changed_here(&daemon.paths, name).is_some_and(|changed| changed > value.at);
        let written = if newer_here {
            Ok(())
        } else if value.value.is_empty() {
            use_all(daemon, name)
        } else {
            keep_here(daemon, name, &value.value)
        };
        match written {
            Ok(()) => kept.push((name.clone(), value.at, newer_here)),
            Err(failure) => eprintln!(
                "flottille daemon: {name} is not kept on this machine: {}",
                failure.message
            ),
        }
    }
    if kept.is_empty() {
        return;
    }
    let taken: Vec<(String, u64)> = kept
        .iter()
        .map(|(name, at, _)| (name.clone(), *at))
        .collect();
    control.taken_here(&taken);
    applied(
        daemon,
        &taken
            .iter()
            .map(|(name, _)| name.clone())
            .collect::<Vec<_>>(),
    );
    for (name, _, newer_here) in kept {
        let stays = if newer_here { "own" } else { "shared" };
        let refused = json!({"name": name, "why": HUB_LACKS, "answered": true, "kept_here": stays});
        if let Err(error) = daemon.emit("settings.share_refused", refused) {
            eprintln!("flottille daemon: settings.share_refused was not stored: {error}");
        }
    }
}

/// When this machine's own value of `name` last changed, in milliseconds since the Unix epoch:
/// when the file that holds it was last written (with the other keys of the same file), none for
/// a name `keep_here` writes nothing of, or a file that cannot be read.
fn changed_here(paths: &flottille_core::paths::Paths, name: &str) -> Option<u64> {
    let file = match name {
        rules::SHARED => paths.rules(),
        judge::SHARED => paths.judge(),
        compaction::SHARED_GUIDANCE => compaction::guidance_file(paths),
        results::SHARED_LIMIT
        | results::SHARED_UNCHANGED
        | results::SHARED_OUTLINE
        | results::SHARED_FILTERS => results::config(paths),
        appearance::SHARED_SHADE => appearance::config(paths),
        name if TEXTS.contains(&name) => {
            let (extension, part) = guidance_of(name)?;
            extensions::guidance::file_of(paths, extension, part)
        }
        name if EXTENSION_SETTINGS.contains(&name) => extensions::file(paths),
        _ => return None,
    };
    let changed = std::fs::metadata(file).and_then(|m| m.modified()).ok()?;
    let since = changed.duration_since(std::time::UNIX_EPOCH).ok()?;
    u64::try_from(since.as_millis()).ok()
}

/// Why a value the hub does not keep was not shared.
const HUB_LACKS: &str = "the hub does not keep it";

/// Writes `value` as this machine's own `name`, through the setting's own method: what a hub
/// that does not keep the name for all machines (one of a version before it) leaves to this
/// machine alone. An empty value is no choice, and writes nothing.
fn keep_here(daemon: &Arc<Daemon>, name: &str, value: &str) -> Result<(), Failure> {
    if value.is_empty() {
        return Ok(());
    }
    let refused = |why: String| Failure::refused(format!("{name}: {why}"));
    let written = match name {
        provider::TITLE_RULE => return providers::keep_title_rule(&daemon.paths, value),
        rules::SHARED => rules::call(daemon, "rules.set", json!({"text": value})),
        judge::SHARED => judge::call(daemon, "judge.set", json!({"text": value})),
        compaction::SHARED_GUIDANCE => {
            compaction::call(daemon, "compaction.set_guidance", json!({"text": value}))
        }
        results::SHARED_LIMIT => {
            let limit = match results::shared_limit(value).map_err(refused)? {
                Some(limit) => json!(limit),
                None => json!("off"),
            };
            results::call(daemon, "tool_results.set", json!({"limit": limit}))
        }
        results::SHARED_UNCHANGED => {
            let unchanged = results::shared_unchanged(value).map_err(refused)?;
            results::call(daemon, "tool_results.set", json!({"unchanged": unchanged}))
        }
        results::SHARED_OUTLINE => {
            let outline = results::shared_unchanged(value).map_err(refused)?;
            results::call(daemon, "tool_results.set", json!({"outline": outline}))
        }
        results::SHARED_FILTERS => {
            let filters = results::shared_unchanged(value).map_err(refused)?;
            results::call(daemon, "tool_results.set", json!({"filters": filters}))
        }
        appearance::SHARED_SHADE => {
            appearance::call(daemon, "appearance.set", json!({"shade": value}))
        }
        name if TEXTS.contains(&name) => {
            let (extension, part) = guidance_of(name).expect("a guidance's name");
            return extensions::set_guidance(daemon, extension, part, value);
        }
        name if EXTENSION_SETTINGS.contains(&name) => {
            let (extension, key) = name.split_once('.').expect("<extension>.<key>");
            let value = serde_json::from_str(value).map_err(|error| refused(error.to_string()))?;
            return extensions::set_setting(daemon, extension, key, value);
        }
        // #1514's names, which every hub that keeps a value of all machines keeps.
        _ => return Ok(()),
    };
    written.map(drop)
}

/// Drops this machine's own choice of `name`: it follows all machines again.
fn use_all(daemon: &Arc<Daemon>, name: &str) -> Result<(), Failure> {
    let paths = &daemon.paths;
    let unavailable = |why| Failure::new("unavailable", why);
    if let Some((CONNECTIONS, connection)) = name.split_once('.') {
        return extensions::drop_own_connection(daemon, connection);
    }
    if !NAMES.contains(&name) || name == CONNECTIONS {
        return Err(Failure::new(
            "invalid-params",
            format!("{name} is no setting this machine overrides"),
        ));
    }
    match name {
        provider::NEW_SESSION => providers::forget_new_session(paths),
        provider::TITLE_RULE => providers::forget_title_rule(paths),
        provider::JUDGE => providers::forget_judge(paths),
        compaction::SHARED => compaction::forget_compactor(paths),
        inactive::SHARED_DAYS | inactive::SHARED_RESUME | inactive::SHARED_REMIND => {
            let mut own = inactive::own(paths).map_err(unavailable)?;
            match name {
                inactive::SHARED_DAYS => own.days = None,
                inactive::SHARED_REMIND => own.remind = None,
                _ => own.resume = None,
            }
            inactive::write(paths, own).map_err(unavailable)
        }
        flottille_core::place::SHARED => match std::fs::remove_file(paths.workspaces_place()) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                Err(unavailable(format!("workspaces.toml: {error}")))
            }
            _ => Ok(()),
        },
        updates::SHARED => updates::forget_check(paths).map_err(unavailable),
        rules::SHARED => removed(&paths.rules()),
        judge::SHARED => removed(&paths.judge()),
        compaction::SHARED_GUIDANCE => removed(&compaction::guidance_file(paths)),
        results::SHARED_LIMIT
        | results::SHARED_UNCHANGED
        | results::SHARED_OUTLINE
        | results::SHARED_FILTERS => results::forget(paths, name).map_err(unavailable),
        appearance::SHARED_SHADE => appearance::forget_shade(paths).map_err(unavailable),
        name if TEXTS.contains(&name) => {
            let (extension, part) = guidance_of(name).expect("a guidance's name");
            removed(&extensions::guidance::file_of(paths, extension, part))
        }
        review => match review.split_once('.') {
            Some((extension, key)) => extensions::forget_setting(daemon, extension, key),
            None => Ok(()),
        },
    }
}

/// Removes a guidance file this machine holds: all machines' text applies again.
fn removed(file: &std::path::Path) -> Result<(), Failure> {
    match std::fs::remove_file(file) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(Failure::new(
            "unavailable",
            format!("{}: {error}", file.display()),
        )),
        _ => Ok(()),
    }
}

/// Says what changed of the values of all machines, `settings.shared_changed` and each setting
/// as its own change is said, and gives the connections of all machines to agents: after a change
/// of all machines made here or taken from the hub, or a machine's own choice dropped.
///
/// The judge is not said as `provider.judge_changed`: that one is what this machine chose, which
/// is remembered (`providers::pick_judge`).
pub fn applied(daemon: &Arc<Daemon>, names: &[String]) {
    if names.is_empty() {
        return;
    }
    if let Err(error) = daemon.emit("settings.shared_changed", json!({"names": names})) {
        eprintln!("flottille daemon: settings.shared_changed was not stored: {error}");
    }
    let mut said = BTreeSet::new();
    for name in names {
        let event = match name.as_str() {
            provider::NEW_SESSION => "provider.new_session_changed",
            provider::TITLE_RULE => "provider.new_session_title_rule_changed",
            compaction::SHARED => "compaction",
            inactive::SHARED_DAYS | inactive::SHARED_RESUME | inactive::SHARED_REMIND => {
                "sessions.changed"
            }
            flottille_core::place::SHARED => "workspaces_folder.changed",
            updates::SHARED => "update",
            CONNECTIONS => "connections",
            rules::SHARED => "rules.changed",
            judge::SHARED => "judge.changed",
            compaction::SHARED_GUIDANCE => "compaction",
            results::SHARED_LIMIT
            | results::SHARED_UNCHANGED
            | results::SHARED_OUTLINE
            | results::SHARED_FILTERS => "tool_results.changed",
            appearance::SHARED_SHADE => "appearance.changed",
            name if TEXTS.contains(&name) => {
                // Review's change of that part, as `review.set {part}` says it.
                match guidance_of(name) {
                    Some((_, Some(part))) => {
                        said.insert(REVIEW_PART.to_owned() + part);
                        continue;
                    }
                    _ => "review.changed",
                }
            }
            "specs.language" | "specs.mode" => "specs",
            "autosubscriptions.created_pull"
            | "autosubscriptions.branch_pull"
            | "autosubscriptions.ticket" => "autosubscriptions",
            name if name.starts_with("review.") => "extension.changed",
            name if name.starts_with("about.") => "about.changed",
            _ => continue,
        };
        said.insert(event.to_owned());
    }
    for event in said {
        if let Err(error) = say(daemon, &event) {
            eprintln!(
                "flottille daemon: a change of all machines could not be said: {}",
                error.message
            );
        }
    }
}

/// What `applied` says for a change of a check's guidance, then the check's name.
const REVIEW_PART: &str = "review.changed:";

fn say(daemon: &Arc<Daemon>, event: &str) -> Result<(), Failure> {
    let emit = |name: &str, data: Value| {
        daemon
            .emit(name, data)
            .map(drop)
            .map_err(|error| Failure::new("unavailable", error.to_string()))
    };
    let invalid = |why| Failure::new("invalid-config", why);
    match event {
        "provider.new_session_changed" => {
            let settings = Settings::load(&daemon.paths).map_err(invalid)?;
            emit(event, json!({"new_session": settings.new_session}))
        }
        "provider.new_session_title_rule_changed" => {
            let settings = Settings::load(&daemon.paths).map_err(invalid)?;
            emit(
                event,
                json!({"title_rule": settings.new_session_title_rule}),
            )
        }
        "compaction" => compaction::announce(daemon),
        "sessions.changed" => {
            let shown = inactive::call(daemon, "sessions.show", json!({}))?;
            emit(event, shown)
        }
        "workspaces_folder.changed" => emit(event, json!({"project": null})),
        "update" => {
            updates::changed(daemon);
            Ok(())
        }
        "connections" => {
            extensions::shared_connections_changed(daemon);
            Ok(())
        }
        "extension.changed" => emit(event, json!({"name": "review", "project": null})),
        // An extension's setting: `extension.changed` with the extension's name.
        "specs" | "autosubscriptions" => {
            emit("extension.changed", json!({"name": event, "project": null}))
        }
        "rules.changed" => emit(event, json!({"project": null})),
        event if event.starts_with(REVIEW_PART) => emit(
            "review.changed",
            json!({"part": &event[REVIEW_PART.len()..]}),
        ),
        "tool_results.changed" => results::announce(daemon).map_err(invalid),
        "appearance.changed" => appearance::announce(daemon).map_err(invalid),
        event => emit(event, json!({})),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_guidance_holding_a_token_is_refused_and_never_received() {
        let token = format!("ghp_{}", "a1B2c3D4e5".repeat(4));
        let leaked = format!("Push with {token}.");
        for name in TEXTS {
            let refused = check(name, &leaked).unwrap_err();
            assert!(
                refused.contains("holds a secret: keep secrets in the vault"),
                "{name}: {refused}"
            );
            assert!(received(name, &leaked).is_none(), "{name}");
            assert!(
                received(name, "Push with the vault's entry.").is_some(),
                "{name}"
            );
        }
    }

    #[test]
    fn the_hub_keeps_every_name_of_these_values() {
        for name in NAMES {
            assert!(
                flottille_link::SHARED_NAMES.contains(&name),
                "{name} is not in SHARED_NAMES"
            );
        }
    }
}

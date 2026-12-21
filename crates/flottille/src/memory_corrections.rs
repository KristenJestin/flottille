//! The user's corrections of the memory and its types (`docs/memory.md`, "Who writes", "Stale and
//! wrong entries", "On disk", #1904): `memory.write`, `.edit`, `.move`, `.remove`, `.pin`,
//! `memory.types`, `.type_set`, `.type_retire`, and the cut the retention settings ask, from the
//! sweep, at most once an hour.
//!
//! A global entry is read in every project: the user's global write, edit of a global entry and
//! move to global pass the clean check, as the writer's (`docs/memory.md`, "Global or project",
//! D9).

use std::sync::Arc;
use std::sync::atomic::Ordering;

use flottille_core::memory::{
    BODY_MAX, Edit, FIELD_MAX, Source, UserWritten, title_of, type_name_ok,
};
use flottille_core::store::now_ms;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::daemon::Daemon;
use crate::projects::Failure;

/// How long a cut waits for the next.
const CUT_EVERY_MS: u64 = 3_600_000;
const SOURCES_MAX: usize = 20;
const SOURCE_CHARS: usize = 300;
const WHEN_MAX: usize = 400;

fn invalid(why: impl Into<String>) -> Failure {
    Failure::new("invalid-params", why)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceAsked {
    kind: String,
    value: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Write {
    project: Option<String>,
    /// The bot of an entry of the `bot` scope: its own memory.
    bot: Option<String>,
    scope: String,
    #[serde(rename = "type")]
    kind: String,
    title: String,
    body: Option<String>,
    fields: Option<Map<String, Value>>,
    at: Option<String>,
    sources: Option<Vec<SourceAsked>>,
    replaces: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EditAsked {
    id: String,
    title: Option<String>,
    body: Option<String>,
    fields: Option<Map<String, Value>>,
    at: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Move {
    id: String,
    scope: String,
    project: Option<String>,
    bot: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Id {
    id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pin {
    id: String,
    pinned: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TypeSet {
    name: String,
    when: String,
    writers: Option<String>,
    scopes: Option<String>,
    fields: Option<Vec<FieldAsked>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FieldAsked {
    name: String,
    #[serde(default)]
    required: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Name {
    name: String,
}

/// Answers a `memory.*` method of the user's corrections.
pub fn call(daemon: &Arc<Daemon>, method: &str, asked: Value) -> Result<Value, Failure> {
    match method {
        "memory.write" => write(daemon, serde_json::from_value(asked)?),
        "memory.edit" => edit(daemon, serde_json::from_value(asked)?),
        "memory.move" => move_to(daemon, serde_json::from_value(asked)?),
        "memory.remove" => {
            let asked: Id = serde_json::from_value(asked)?;
            known(daemon, &asked.id)?;
            daemon.write_all(|store| Ok(((), store.remove_memory(&asked.id)?)))?;
            Ok(json!({"removed": asked.id}))
        }
        "memory.pin" => {
            let asked: Pin = serde_json::from_value(asked)?;
            known(daemon, &asked.id)?;
            let entry = daemon.write(|store| store.pin_memory(&asked.id, asked.pinned))?;
            Ok(json!({"entry": entry.to_json()}))
        }
        "memory.types" => {
            if !asked.is_null() && asked != json!({}) {
                return Err(invalid("memory.types takes no parameter"));
            }
            Ok(json!({"types": daemon.read(|store| store.memory_types())?}))
        }
        "memory.type_set" => type_set(daemon, serde_json::from_value(asked)?),
        "memory.type_retire" => {
            let asked: Name = serde_json::from_value(asked)?;
            let kind = type_of(daemon, &asked.name)?;
            if kind["by"] == "built-in" {
                return Err(Failure::refused(format!(
                    "{} is a built-in type: its sentence may be edited, it is never retired",
                    asked.name
                )));
            }
            let kind = daemon.write(|store| store.retire_memory_type(&asked.name))?;
            Ok(json!({"type": kind}))
        }
        _ => Err(Failure::new(
            "unknown-method",
            format!("unknown method `{method}`"),
        )),
    }
}

/// The entry `id`, `not-found` when there is none.
fn known(daemon: &Daemon, id: &str) -> Result<flottille_core::memory::Entry, Failure> {
    daemon
        .read(|store| store.memory_entry(id))?
        .ok_or_else(|| Failure::new("not-found", format!("no entry {id}")))
}

fn type_of(daemon: &Daemon, name: &str) -> Result<Value, Failure> {
    daemon
        .read(|store| store.memory_type(name))?
        .ok_or_else(|| invalid(format!("there is no type {name} (memory.types lists them)")))
}

fn masked(text: &str) -> String {
    crate::forge::masked(text)
}

/// The fields `asked` of the type `kind`, checked against its own, masked; with `whole`, every
/// required one is there.
fn fields_of(kind: &Value, asked: Map<String, Value>, whole: bool) -> Result<Value, Failure> {
    let own: Vec<(&str, bool)> = kind["fields"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|field| {
            Some((
                field["name"].as_str()?,
                field["required"].as_bool().unwrap_or(false),
            ))
        })
        .collect();
    let mut fields = Map::new();
    for (name, value) in asked {
        if !own.iter().any(|(own, _)| *own == name) {
            return Err(invalid(format!(
                "{} has no field {name}",
                kind["name"].as_str().unwrap_or_default()
            )));
        }
        let Some(text) = value.as_str() else {
            return Err(invalid(format!("fields: {name} is a text")));
        };
        let text = text.trim();
        if text.chars().count() > FIELD_MAX {
            return Err(invalid(format!(
                "fields: {name} is {FIELD_MAX} characters at most"
            )));
        }
        if !text.is_empty() {
            fields.insert(name, json!(masked(text)));
        }
    }
    if whole
        && let Some((name, _)) = own
            .iter()
            .find(|(name, required)| *required && !fields.contains_key(*name))
    {
        return Err(invalid(format!(
            "a {} says its {name}: fields.{name} is required",
            kind["name"].as_str().unwrap_or_default()
        )));
    }
    Ok(Value::Object(fields))
}

fn title(text: &str) -> Result<String, Failure> {
    let title = title_of(&masked(text));
    match title.is_empty() {
        true => Err(invalid("title is one line, 120 characters at most")),
        false => Ok(title),
    }
}

fn body(text: &str) -> Result<String, Failure> {
    if text.chars().count() > BODY_MAX {
        return Err(invalid(format!("body is {BODY_MAX} characters at most")));
    }
    Ok(masked(text.trim()))
}

/// The project a scope names: `None` for the global scope.
fn place(daemon: &Daemon, scope: &str, project: Option<String>) -> Result<Option<String>, Failure> {
    match (scope, project) {
        ("project", Some(project)) => {
            Ok(Some(crate::projects::load_project(daemon, &project)?.name))
        }
        ("project", None) => Err(invalid("a project entry names its project")),
        ("global", None) => Ok(None),
        ("global", Some(_)) => Err(invalid(
            "a global entry names no project: leave project out",
        )),
        (other, _) => Err(invalid(format!("scope is project or global, not {other}"))),
    }
}

/// Refused when the type `kind` takes no entry of the user's in `project`'s scope.
fn open_to_user(kind: &Value, project: Option<&str>) -> Result<(), Failure> {
    let name = kind["name"].as_str().unwrap_or_default();
    if kind["writers"] == "flottille" {
        return Err(Failure::refused(format!(
            "{name} is recorded by Flottille only, from what it sees: pick another type"
        )));
    }
    if kind["retired"] == true {
        return Err(Failure::refused(format!(
            "the type {name} is retired: it takes no new entry"
        )));
    }
    let scope = if project.is_some() {
        "project"
    } else {
        "global"
    };
    let scopes = kind["scopes"].as_str().unwrap_or("both");
    if scopes != "both" && scopes != scope {
        return Err(Failure::refused(format!(
            "{name} is a {scopes} type: its entries are never of the {scope} scope"
        )));
    }
    Ok(())
}

fn sources_of(asked: Vec<SourceAsked>) -> Result<Vec<Source>, Failure> {
    if asked.len() > SOURCES_MAX {
        return Err(invalid(format!("sources: {SOURCES_MAX} at most")));
    }
    asked
        .into_iter()
        .map(|source| {
            if !matches!(
                source.kind.as_str(),
                "session" | "ticket" | "pull" | "file" | "commit"
            ) {
                return Err(invalid(format!(
                    "sources: a source is a session, a ticket, a pull, a file or a commit, not {}",
                    source.kind
                )));
            }
            let value = source.value.trim();
            if value.is_empty() || value.chars().count() > SOURCE_CHARS {
                return Err(invalid(format!(
                    "sources: a {} is named in 1 to {SOURCE_CHARS} characters",
                    source.kind
                )));
            }
            Ok(Source::new(&source.kind, masked(value)))
        })
        .collect()
}

/// The clean check as the store runs it in the transaction that writes: what this machine knows
/// of its projects, read before, and the refusal without its `refused: `, which the code says.
fn checker(daemon: &Daemon) -> impl Fn(&[&str]) -> Option<String> + use<> {
    let known = crate::memory_clean::known(daemon);
    move |texts: &[&str]| {
        flottille_core::memory_clean::refusal(&flottille_core::memory_clean::found(&known, texts))
            .map(|why| why.strip_prefix("refused: ").unwrap_or(&why).to_owned())
    }
}

/// Refused when a global entry of `title`, `body` and `fields` would name what is proper to a
/// project, saying each thing found by its kind.
fn clean(daemon: &Daemon, title: &str, body: &str, fields: &Value) -> Result<(), Failure> {
    let mut texts = vec![title, body];
    texts.extend(
        fields
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(_, v)| v.as_str()),
    );
    match crate::memory_clean::refused(daemon, &texts) {
        Some(why) => Err(Failure::refused(
            why.strip_prefix("refused: ").unwrap_or(&why).to_owned(),
        )),
        None => Ok(()),
    }
}

/// Refused when a global entry of `plain`, sealed for every machine, would pass what the hub keeps
/// of one (`docs/memory.md`, "Machines and the hub", D16): it would never reach the other machines.
fn fits_the_hub(daemon: &Daemon, plain: &Value) -> Result<(), Failure> {
    match crate::memory_hub::too_large(daemon, plain) {
        Some(why) => Err(Failure::refused(
            why.strip_prefix("refused: ").unwrap_or(&why).to_owned(),
        )),
        None => Ok(()),
    }
}

fn write(daemon: &Arc<Daemon>, asked: Write) -> Result<Value, Failure> {
    let bot = match (asked.scope.as_str(), asked.bot) {
        ("bot", Some(bot)) if asked.project.is_none() => {
            if !crate::bots::is_bot(daemon, &bot) {
                return Err(Failure::new("not-found", format!("there is no bot {bot}")));
            }
            Some(bot)
        }
        ("bot", _) => {
            return Err(invalid(
                "an entry of a bot's own memory names its bot, and no project",
            ));
        }
        (_, Some(_)) => return Err(invalid("only an entry of the bot scope names a bot")),
        (_, None) => None,
    };
    let project = match &bot {
        Some(_) => None,
        None => place(daemon, &asked.scope, asked.project)?,
    };
    let kind = type_of(daemon, &asked.kind)?;
    open_to_user(&kind, project.as_deref())?;
    let sources = sources_of(asked.sources.unwrap_or_default())?;
    if project.is_none() && bot.is_none() && !sources.is_empty() {
        return Err(invalid(
            "a global entry has no source inside a project: leave sources out",
        ));
    }
    if let Some(replaced) = &asked.replaces {
        let old = known(daemon, replaced)?;
        if old.project != project || old.bot != bot || old.kind != asked.kind {
            return Err(invalid(format!(
                "{replaced} is not a {} of the same scope: an entry replaces one of its own kind",
                asked.kind
            )));
        }
    }
    let written = UserWritten {
        project,
        bot,
        kind: asked.kind,
        at: match &asked.at {
            Some(at) => crate::memory::instant(at, false)?,
            None => now_ms(),
        },
        title: title(&asked.title)?,
        body: body(asked.body.as_deref().unwrap_or_default())?,
        fields: fields_of(&kind, asked.fields.unwrap_or_default(), true)?,
        sources,
        replaces: asked.replaces,
    };
    if written.project.is_none() && written.bot.is_none() {
        clean(daemon, &written.title, &written.body, &written.fields)?;
        let links = written
            .replaces
            .iter()
            .map(|old| json!({"kind": "replaces", "entry": old}))
            .collect();
        fits_the_hub(
            daemon,
            &crate::memory_hub::draft_plain(
                &written.kind,
                written.at,
                &written.title,
                &written.body,
                &written.fields,
                links,
            ),
        )?;
    }
    let entry = daemon.write_all(|store| store.user_write_memory(&written))?;
    Ok(json!({"entry": entry.to_json()}))
}

fn edit(daemon: &Arc<Daemon>, asked: EditAsked) -> Result<Value, Failure> {
    if asked.title.is_none() && asked.body.is_none() && asked.fields.is_none() && asked.at.is_none()
    {
        return Err(invalid("say what changes: title, body, fields or at"));
    }
    let entry = known(daemon, &asked.id)?;
    let fields = match asked.fields {
        Some(fields) => {
            let kind = type_of(daemon, &entry.kind)?;
            // The fields not named stay as they are.
            let mut whole = entry.fields.as_object().cloned().unwrap_or_default();
            whole.extend(fields);
            Some(fields_of(&kind, whole, true)?)
        }
        None => None,
    };
    let edited = Edit {
        title: asked.title.as_deref().map(title).transpose()?,
        body: asked.body.as_deref().map(body).transpose()?,
        fields,
        at: asked
            .at
            .as_deref()
            .map(|at| crate::memory::instant(at, false))
            .transpose()?,
    };
    if entry.global() {
        let mut changed = entry.clone();
        changed.title = edited.title.clone().unwrap_or(changed.title);
        changed.body = edited.body.clone().unwrap_or(changed.body);
        changed.fields = edited.fields.clone().unwrap_or(changed.fields);
        changed.at = edited.at.unwrap_or(changed.at);
        fits_the_hub(daemon, &flottille_core::store::global_plain(&changed))?;
    }
    let check = checker(daemon);
    let entry = daemon.write(|store| store.edit_memory(&asked.id, &edited, &check))?;
    Ok(json!({"entry": entry.to_json()}))
}

fn move_to(daemon: &Arc<Daemon>, asked: Move) -> Result<Value, Failure> {
    let entry = known(daemon, &asked.id)?;
    let bot = match (asked.scope.as_str(), asked.bot) {
        ("bot", Some(bot)) if asked.project.is_none() => {
            if !crate::bots::is_bot(daemon, &bot) {
                return Err(Failure::new("not-found", format!("there is no bot {bot}")));
            }
            Some(bot)
        }
        ("bot", _) => {
            return Err(invalid(
                "a move to a bot's own memory names its bot, and no project",
            ));
        }
        (_, Some(_)) => return Err(invalid("only a move to the bot scope names a bot")),
        (_, None) => None,
    };
    let project = match &bot {
        Some(_) => None,
        None => place(daemon, &asked.scope, asked.project)?,
    };
    if project == entry.project && bot == entry.bot {
        return Err(invalid(format!(
            "{} is there already: a move names another project, a bot, or the other scope",
            asked.id
        )));
    }
    let kind = type_of(daemon, &entry.kind)?;
    let scopes = kind["scopes"].as_str().unwrap_or("both");
    // A bot's entry is of no project: a type that is a project's alone never goes there, as
    // `memory.write` refuses it.
    let compared = if project.is_some() {
        "project"
    } else {
        "global"
    };
    if scopes != "both" && scopes != compared {
        return Err(Failure::refused(format!(
            "{} is a {scopes} type: its entries are never of the {} scope",
            entry.kind, asked.scope
        )));
    }
    if project.is_none() && bot.is_none() {
        fits_the_hub(daemon, &flottille_core::store::global_plain(&entry))?;
    }
    let check = checker(daemon);
    let moved = daemon.write_all(|store| {
        store.move_memory(&asked.id, project.as_deref(), bot.as_deref(), &check)
    })?;
    Ok(json!({"entry": moved.to_json(), "from": asked.id}))
}

fn type_set(daemon: &Arc<Daemon>, asked: TypeSet) -> Result<Value, Failure> {
    let when = asked.when.trim();
    if when.is_empty() || when.chars().count() > WHEN_MAX {
        return Err(invalid(format!(
            "when says in 1 to {WHEN_MAX} characters what the type is for and when to use it"
        )));
    }
    let when = masked(when);
    let known = daemon.read(|store| store.memory_type(&asked.name))?;
    if let Some(kind) = &known
        && kind["by"] == "built-in"
    {
        let differs = |asked: &Option<String>, field: &str| {
            asked.as_deref().is_some_and(|asked| kind[field] != asked)
        };
        if differs(&asked.writers, "writers")
            || differs(&asked.scopes, "scopes")
            || asked.fields.is_some()
        {
            return Err(Failure::refused(format!(
                "{} is a built-in type: only its sentence (when) is edited",
                asked.name
            )));
        }
        let scopes = kind["scopes"].as_str().unwrap_or_default();
        type_clean(daemon, &asked.name, scopes, &kind["fields"], &when)?;
        let set = daemon.write(|store| {
            store.set_memory_type(
                &asked.name,
                &when,
                kind["writers"].as_str().unwrap_or_default(),
                kind["scopes"].as_str().unwrap_or_default(),
                &kind["fields"],
            )
        })?;
        return Ok(json!({"type": set}));
    }
    if known.is_none() && !type_name_ok(&asked.name) {
        return Err(invalid(format!(
            "a type's name is lower-case words joined by _ (flaky_test), not {}",
            asked.name
        )));
    }
    let had = |field: &str| {
        known
            .as_ref()
            .and_then(|kind| kind[field].as_str().map(str::to_owned))
    };
    let writers = asked
        .writers
        .or_else(|| had("writers"))
        .unwrap_or_else(|| "agents".to_owned());
    if !matches!(writers.as_str(), "agents" | "user") {
        return Err(invalid(format!(
            "writers is agents or user, not {writers}: what Flottille records is its own"
        )));
    }
    let scopes = asked
        .scopes
        .or_else(|| had("scopes"))
        .unwrap_or_else(|| "both".to_owned());
    if !matches!(scopes.as_str(), "project" | "global" | "both") {
        return Err(invalid(format!(
            "scopes is project, global or both, not {scopes}"
        )));
    }
    let fields = match asked.fields {
        Some(fields) => {
            let mut seen = Vec::new();
            for field in &fields {
                if !type_name_ok(&field.name) || seen.contains(&field.name) {
                    return Err(invalid(format!(
                        "a field's name is lower-case words joined by _, each once, not {}",
                        field.name
                    )));
                }
                seen.push(field.name.clone());
            }
            Value::Array(
                fields
                    .into_iter()
                    .map(|field| json!({"name": field.name, "required": field.required}))
                    .collect(),
            )
        }
        None => known
            .as_ref()
            .map(|kind| kind["fields"].clone())
            .unwrap_or_else(|| json!([])),
    };
    if let Some(had) = had("scopes") {
        let (projects, globals) = daemon.read(|store| store.memory_type_entries(&asked.name))?;
        let dropped = match (had.as_str(), scopes.as_str()) {
            ("both" | "project", "global") if projects > 0 => Some(("project", projects)),
            ("both" | "global", "project") if globals > 0 => Some(("global", globals)),
            _ => None,
        };
        if let Some((scope, count)) = dropped {
            return Err(Failure::refused(format!(
                "{} has {count} entries of the {scope} scope: move or remove them before its \
                 scopes leave it out",
                asked.name
            )));
        }
    }
    type_clean(daemon, &asked.name, &scopes, &fields, &when)?;
    let set = daemon
        .write(|store| store.set_memory_type(&asked.name, &when, &writers, &scopes, &fields))?;
    Ok(json!({"type": set}))
}

/// A type of the global scope goes with every global entry, to the hub and to every project's
/// agents: its name, its fields' names and its sentence pass the clean check, as the writer's do
/// (D9).
fn type_clean(
    daemon: &Daemon,
    name: &str,
    scopes: &str,
    fields: &Value,
    when: &str,
) -> Result<(), Failure> {
    if scopes == "project" {
        return Ok(());
    }
    // A name's words are joined by `_`: each is looked for as a word.
    let mut names = vec![name.replace('_', " ")];
    names.extend(
        fields
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|field| field["name"].as_str())
            .map(|field| field.replace('_', " ")),
    );
    let mut texts: Vec<&str> = names.iter().map(String::as_str).collect();
    texts.push(when);
    match crate::memory_clean::refused(daemon, &texts) {
        Some(why) => Err(Failure::refused(
            why.strip_prefix("refused: ").unwrap_or(&why).to_owned(),
        )),
        None => Ok(()),
    }
}

/// The cut, when one is due: when the daemon starts, then at most once an hour. Nothing is cut
/// while `memory.toml` cannot be read.
pub fn cut(daemon: &Arc<Daemon>) {
    let now = now_ms();
    let last = daemon.memory_cut.load(Ordering::Relaxed);
    if last != 0 && now.saturating_sub(last) < CUT_EVERY_MS {
        return;
    }
    daemon.memory_cut.store(now, Ordering::Relaxed);
    let Some(keep) = crate::memory::retention(&daemon.paths) else {
        return;
    };
    // Off, on this machine or in a project, the entries stay untouched (`docs/memory.md`, "On,
    // off").
    if !crate::memory::is_on(&daemon.paths) {
        return;
    }
    let projects: Vec<String> = daemon
        .read(|store| store.memory_projects())
        .unwrap_or_default()
        .into_iter()
        .filter(|project| crate::memory::on_in(daemon, project))
        .collect();
    // With no project on, the bots' own memories are still bounded.
    if let Err(error) = daemon.write_all(|store| {
        let events = store.cut_memory(
            &projects,
            keep.recorded_days,
            keep.written_days,
            keep.entries,
        )?;
        Ok(((), events))
    }) {
        eprintln!("flottille daemon: the memory's cut: {error}");
    }
}

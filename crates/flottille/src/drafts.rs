//! What the user leaves in the window and did not finish: a composer's draft (the text and the
//! pictures of a session's composer, or of a project's first message) and the window's own small
//! state (what the sidebar has folded). The daemon keeps them, so that they survive the window, a
//! restart of the daemon, and are the same on every window of the machine (`docs/protocol.md`,
//! "The draft and window methods").
//!
//! A draft is the user's own words: it is never given to an agent, never in an event and never in
//! a log, and its pictures are files of a private folder of the state folder that go with it.

use std::path::PathBuf;

use flottille_core::paths::{Paths, ensure_private_dir};
use flottille_core::protocol::{ImageUpload, ProjectName};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::daemon::Daemon;
use crate::deliveries::{IMAGE_TYPES, MAX_IMAGES};
use crate::projects::Failure;

/// The longest text a draft keeps, in bytes: more than any message the user types.
const MAX_TEXT_BYTES: usize = 1024 * 1024;

/// The key the window's sidebar state is kept under (`window.set`).
const SIDEBAR: &str = "sidebar";

/// The key the names of the projects this machine hides are kept under: a list of the rows' keys,
/// the user's view of this machine alone (`project.hide`).
const HIDDEN: &str = "hidden";

/// The key the ids of the bots this machine hides are kept under (`bot.hide`, #2101), apart from
/// the projects': a bot's id is no project's name.
const HIDDEN_BOTS: &str = "hidden_bots";

/// The longest name of a project a window hides: more than any name a project has.
const MAX_NAME_BYTES: usize = 200;

/// The names the window's state says are hidden under `key`, in the order they were hidden.
fn hidden_names(state: &[(String, Value)], key: &str) -> Vec<String> {
    state
        .iter()
        .find(|(kept, _)| kept == key)
        .and_then(|(_, names)| names.as_array())
        .map(|names| {
            names
                .iter()
                .filter_map(|name| name.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// Hides `name` under `key` of the window's state, or shows it again: read and written in one
/// transaction, so that two clients hiding at once keep both. Twice is once. What is hidden now; a
/// list of bots that changed is said (`bot.hidden_changed`, #2322).
fn keep_hidden(daemon: &Daemon, key: &str, name: &str, hide: bool) -> Result<Vec<String>, Failure> {
    let name = name.to_owned();
    Ok(daemon.write(|store| {
        let before = hidden_names(&store.window_state()?, key);
        let mut hidden = before.clone();
        match hide {
            true if !hidden.contains(&name) => hidden.push(name.clone()),
            true => {}
            false => hidden.retain(|hidden| *hidden != name),
        }
        let kept = json!(hidden);
        store.set_window_state(key, (!hidden.is_empty()).then_some(&kept))?;
        let said = (key == HIDDEN_BOTS && hidden != before)
            .then(|| store.append_event("bot.hidden_changed", json!({"hidden": kept})))
            .transpose()?;
        Ok((hidden, said))
    })?)
}

/// The ids of the bots this machine hides.
pub fn hidden_bots(daemon: &Daemon) -> Result<Vec<String>, Failure> {
    let state = daemon.read(|store| store.window_state())?;
    Ok(hidden_names(&state, HIDDEN_BOTS))
}

/// The bot `id` was removed: it leaves the list of the bots this machine hides, and its draft and
/// what the window keeps of its rail and of its questions go (`rail:<bot>`, `rail-section:<bot>:<section>`,
/// `ask-folded:<bot>:<ask>`).
pub fn forget_bot(daemon: &Daemon, id: &str) {
    forget(daemon, &format!("session:{id}"));
    let hidden = keep_hidden(daemon, HIDDEN_BOTS, id, false).map(|_| ());
    let (rail, sections) = (format!("rail:{id}"), format!("rail-section:{id}:"));
    let folds = folded_asks(id);
    let kept = forget_keys(daemon, |key| {
        key == rail || key.starts_with(&sections) || key.starts_with(&folds)
    });
    for failure in [hidden, kept].into_iter().filter_map(Result::err) {
        eprintln!(
            "flottille daemon: what the window kept of the bot {id} was not forgotten: {}",
            failure.message
        );
    }
}

/// What the keys that keep the folded questions of `agent` start with (#2329).
fn folded_asks(agent: &str) -> String {
    format!("ask-folded:{agent}:")
}

/// Forgets each key of the window's state that `goes`.
fn forget_keys(daemon: &Daemon, goes: impl Fn(&str) -> bool) -> Result<(), Failure> {
    Ok(daemon.write(|store| {
        for (key, _) in store.window_state()? {
            if goes(&key) {
                store.set_window_state(&key, None)?;
            }
        }
        Ok(((), None::<flottille_core::protocol::Event>))
    })?)
}

/// A bot named by its id.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BotId {
    bot: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Target {
    kind: String,
    target: String,
    /// The machine the session or the project is of, when it is not this one's.
    #[serde(default)]
    machine: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Set {
    kind: String,
    target: String,
    #[serde(default)]
    machine: Option<String>,
    #[serde(default)]
    text: String,
    /// The pictures that go with the text, all of them; left out, those it has are kept.
    #[serde(default)]
    images: Option<Vec<ImageUpload>>,
    /// The passages it quotes, all of them; left out, those it has are kept.
    #[serde(default)]
    quotes: Option<Vec<flottille_core::quote::Quote>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WindowSet {
    key: String,
    /// `null` forgets the key.
    #[serde(default)]
    value: Value,
}

/// Where the pictures of the drafts are: one folder by composer, private.
fn folder(paths: &Paths, key: &str) -> PathBuf {
    let hex: String = key.bytes().map(|byte| format!("{byte:02x}")).collect();
    paths.state.join("drafts").join(hex)
}

/// Whether the agent's session is forgotten: it ended and cannot be resumed (it never could, or
/// its kept week is over). No composer holds a draft of it, and nothing of it is kept.
fn forgotten(agent: &flottille_core::agent::Agent) -> bool {
    agent.state.is_final() && !crate::tree::keeps_session(agent)
}

/// Whether no project of that name is known (a project whose file cannot be read is not gone, nor
/// is that of a bot's record, which names none).
fn project_gone(daemon: &Daemon, name: &str) -> bool {
    !name.is_empty()
        && crate::projects::load_project(daemon, name)
            .is_err_and(|failure| failure.code == "not-found")
}

/// The key of the composer `target` of `kind`, once the thing it belongs to is known: a session
/// that was forgotten, or whose project is gone, and a project that is gone, have no composer.
///
/// A composer of another machine's session or project is kept here, under that machine's name:
/// this daemon cannot know the thing, so it checks nothing of it, and the machine it is of never
/// hears of the draft. The key of a composer of this machine is the one it always had.
fn key_of(
    daemon: &Daemon,
    kind: &str,
    target: &str,
    machine: Option<&str>,
) -> Result<String, Failure> {
    if target.is_empty() || target.len() > 200 {
        return Err(Failure::refused("a draft's target is 1 to 200 bytes"));
    }
    if let Some(machine) = machine {
        if machine.is_empty() || machine.len() > 200 {
            return Err(Failure::refused("a draft's machine is 1 to 200 bytes"));
        }
        if !matches!(kind, "session" | "project") {
            return Err(Failure::refused(format!(
                "a draft is of a `session` or a `project`, not `{kind}`"
            )));
        }
        return Ok(format!("machine:{machine}:{kind}:{target}"));
    }
    match kind {
        "session" => {
            let known = daemon.read(|store| store.agent(target))?;
            let Some(agent) = known else {
                return Err(Failure::new("not-found", format!("no agent {target}")));
            };
            if forgotten(&agent) || project_gone(daemon, &agent.project) {
                return Err(Failure::new("not-found", format!("no session {target}")));
            }
        }
        "project" => {
            crate::projects::load_project(daemon, target)?;
        }
        other => {
            return Err(Failure::refused(format!(
                "a draft is of a `session` or a `project`, not `{other}`"
            )));
        }
    }
    Ok(format!("{kind}:{target}"))
}

/// The pictures judged (the composer's own limits) and written to the draft's folder: the names
/// of their files.
fn keep_pictures(paths: &Paths, key: &str, images: &[ImageUpload]) -> Result<Vec<String>, Failure> {
    use base64::Engine as _;
    if images.len() > MAX_IMAGES {
        return Err(Failure::refused(format!(
            "a message carries {MAX_IMAGES} images at most"
        )));
    }
    let mut decoded = Vec::new();
    for image in images {
        let (_, extension) = IMAGE_TYPES
            .iter()
            .find(|(mime, _)| *mime == image.mime)
            .ok_or_else(|| {
                Failure::refused(format!(
                    "an image of type {} is not taken: png, jpeg, gif and webp are",
                    image.mime
                ))
            })?;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(&image.data)
            .map_err(|_| Failure::refused("an image is not valid base64"))?;
        if bytes.is_empty() || bytes.len() > flottille_core::images::MAX_IMAGE_BYTES {
            return Err(Failure::refused(format!(
                "an image is empty or over {} MiB",
                flottille_core::images::MAX_IMAGE_BYTES / 1024 / 1024
            )));
        }
        decoded.push((*extension, bytes));
    }
    if decoded.is_empty() {
        return Ok(Vec::new());
    }
    let place = folder(paths, key);
    ensure_private_dir(&place).map_err(|e| Failure::new("unavailable", e.to_string()))?;
    let stamp = flottille_core::agent::new_id()
        .map_err(|e| Failure::new("unavailable", format!("no stamp: {e}")))?;
    let mut names = Vec::new();
    for (at, (extension, bytes)) in decoded.into_iter().enumerate() {
        let name = format!("{stamp}-{at}.{extension}");
        if let Err(error) = std::fs::write(place.join(&name), bytes) {
            remove_files(paths, key, &names);
            return Err(Failure::new(
                "unavailable",
                format!("a picture of the draft cannot be kept: {error}"),
            ));
        }
        names.push(name);
    }
    Ok(names)
}

fn remove_files(paths: &Paths, key: &str, names: &[String]) {
    let place = folder(paths, key);
    for name in names {
        let _ = std::fs::remove_file(place.join(name));
    }
    // Empty, the folder goes: a draft that holds nothing leaves nothing.
    let _ = std::fs::remove_dir(&place);
}

/// The draft of `key` goes, with its pictures.
fn forget(daemon: &Daemon, key: &str) {
    if let Ok(names) = daemon.write(|store| {
        Ok((
            store.forget_draft(key)?,
            None::<flottille_core::protocol::Event>,
        ))
    }) {
        remove_files(&daemon.paths, key, &names);
    }
}

/// The session `agent` is forgotten: its draft goes, and the folds of its questions.
pub fn forget_session(daemon: &Daemon, agent: &str) {
    forget(daemon, &format!("session:{agent}"));
    let folds = folded_asks(agent);
    let _ = forget_keys(daemon, |key| key.starts_with(&folds));
}

/// The project `name` is removed, with the sessions `agents` it had: their drafts and what the
/// sidebar kept of them go.
pub fn forget_project(daemon: &Daemon, name: &str, agents: &[String]) {
    forget(daemon, &format!("project:{name}"));
    for agent in agents {
        forget_session(daemon, agent);
    }
    let sidebar = daemon
        .read(|store| store.window_state())
        .ok()
        .and_then(|state| state.into_iter().find(|(key, _)| key == SIDEBAR))
        .map(|(_, value)| value);
    let Some(mut sidebar) = sidebar else { return };
    if let Some(projects) = sidebar["projects"].as_object_mut() {
        projects.remove(name);
    }
    if let Some(leads) = sidebar["leads"].as_object_mut() {
        for agent in agents {
            leads.remove(agent);
        }
    }
    let _ = daemon.write(|store| {
        store.set_window_state(SIDEBAR, Some(&sidebar))?;
        Ok(((), None::<flottille_core::protocol::Event>))
    });
}

/// Every draft whose session or project is gone, and every folder of pictures no draft names, is
/// forgotten: what a daemon that was stopped, or a write that ended halfway, left behind.
pub fn sweep_orphans(daemon: &Daemon) {
    for key in daemon.read(|store| store.draft_keys()).unwrap_or_default() {
        let orphan = match key.split_once(':') {
            Some(("session", id)) => match daemon.read(|store| store.agent(id)) {
                Ok(Some(agent)) => forgotten(&agent) || project_gone(daemon, &agent.project),
                Ok(None) => true,
                Err(_) => false,
            },
            Some(("project", name)) => project_gone(daemon, name),
            _ => false,
        };
        if orphan {
            forget(daemon, &key);
        }
    }
    let Ok(keys) = daemon.read(|store| store.draft_keys()) else {
        return;
    };
    let named: Vec<PathBuf> = keys.iter().map(|key| folder(&daemon.paths, key)).collect();
    let Ok(folders) = std::fs::read_dir(daemon.paths.state.join("drafts")) else {
        return;
    };
    for entry in folders.flatten() {
        if !named.contains(&entry.path()) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// Answers a `draft.*` request off the runtime's threads: it decodes up to twenty pictures and
/// writes their files, which no request answered inline may do.
pub async fn answer(
    daemon: std::sync::Arc<Daemon>,
    method: &str,
    params: Value,
) -> Result<Value, Failure> {
    let method = method.to_owned();
    crate::timings::spawn_blocking(move || call(&daemon, &method, params))
        .await
        .map_err(|e| Failure::new("unavailable", format!("a draft was not answered: {e}")))?
}

/// Answers a `draft.*` or `window.*` request of the user. No tool of an agent reaches them.
pub fn call(daemon: &Daemon, method: &str, params: Value) -> Result<Value, Failure> {
    let params = if params.is_null() { json!({}) } else { params };
    match method {
        "draft.get" => {
            let Target {
                kind,
                target,
                machine,
            } = serde_json::from_value(params)?;
            let key = key_of(daemon, &kind, &target, machine.as_deref())?;
            let found = daemon.read(|store| store.draft(&key))?;
            let Some(draft) = found else {
                return Ok(json!({"draft": null}));
            };
            Ok(json!({"draft": {"text": draft.text,
                "images": pictures_of(daemon, &key, &draft.pictures), "quotes": draft.quotes}}))
        }
        "draft.set" => {
            let Set {
                kind,
                target,
                machine,
                text,
                images,
                quotes,
            } = serde_json::from_value(params)?;
            if let Some(why) = quotes.as_deref().and_then(flottille_core::quote::refusal) {
                return Err(Failure::refused(why));
            }
            if text.len() > MAX_TEXT_BYTES {
                return Err(Failure::refused(format!(
                    "a draft's text is {} MiB at most",
                    MAX_TEXT_BYTES / 1024 / 1024
                )));
            }
            let key = key_of(daemon, &kind, &target, machine.as_deref())?;
            let written = match &images {
                Some(images) => Some(keep_pictures(&daemon.paths, &key, images)?),
                None => None,
            };
            let session = (kind == "session" && machine.is_none()).then_some(target.as_str());
            // What it replaces is read and written in one transaction, and the session is looked
            // at again in it: one forgotten since `key_of` looked is not written.
            let done = daemon.write(|store| {
                if let Some(agent) = session
                    && store.agent(agent)?.is_some_and(|agent| forgotten(&agent))
                {
                    return Ok((None, None::<flottille_core::protocol::Event>));
                }
                let set = store.set_draft(&key, &text, written.as_deref(), quotes.as_deref())?;
                Ok((Some(set), None))
            });
            match done {
                // The pictures it held and this one does not go once the transaction is over.
                Ok(Some((kept, replaced))) => {
                    remove_files(&daemon.paths, &key, &replaced);
                    Ok(json!({"kept": kept}))
                }
                Ok(None) => {
                    remove_files(&daemon.paths, &key, &written.unwrap_or_default());
                    Err(Failure::new("not-found", format!("no session {target}")))
                }
                Err(error) => {
                    remove_files(&daemon.paths, &key, &written.unwrap_or_default());
                    Err(error.into())
                }
            }
        }
        "draft.clear" => {
            let Target {
                kind,
                target,
                machine,
            } = serde_json::from_value(params)?;
            forget(
                daemon,
                &key_of(daemon, &kind, &target, machine.as_deref()).or_else(|failure| {
                    // A session or a project that is gone has no composer: its draft goes all the same.
                    match failure.code {
                        "not-found" => Ok(format!("{kind}:{target}")),
                        _ => Err(failure),
                    }
                })?,
            );
            Ok(json!({}))
        }
        "draft.list" => {
            let keys = daemon.read(|store| store.draft_keys())?;
            Ok(json!({"drafts": keys}))
        }
        "project.hide" | "project.unhide" => {
            let ProjectName { name } = serde_json::from_value(params)?;
            if name.is_empty() || name.len() > MAX_NAME_BYTES {
                return Err(Failure::refused(format!(
                    "a project's name is 1 to {MAX_NAME_BYTES} bytes"
                )));
            }
            let hidden = keep_hidden(daemon, HIDDEN, &name, method == "project.hide")?;
            Ok(json!({"hidden": hidden}))
        }
        "project.hidden" => {
            let state = daemon.read(|store| store.window_state())?;
            Ok(json!({"hidden": hidden_names(&state, HIDDEN)}))
        }
        // A bot by its id, the key of its row: not looked up, so that one of another machine not
        // reached for now is hidden or shown all the same, as a project is.
        "bot.hide" | "bot.unhide" => {
            let BotId { bot } = serde_json::from_value(params)?;
            if bot.is_empty() || bot.len() > MAX_NAME_BYTES {
                return Err(Failure::refused(format!(
                    "a bot's id is 1 to {MAX_NAME_BYTES} bytes"
                )));
            }
            let hidden = keep_hidden(daemon, HIDDEN_BOTS, &bot, method == "bot.hide")?;
            Ok(json!({"hidden": hidden}))
        }
        "bot.hidden" => Ok(json!({"hidden": hidden_bots(daemon)?})),
        "window.get" => {
            let state = daemon.read(|store| store.window_state())?;
            Ok(json!({"state": state.into_iter().collect::<serde_json::Map<_, _>>()}))
        }
        "window.set" => {
            let WindowSet { key, value } = serde_json::from_value(params)?;
            if key.is_empty() || key.len() > 100 {
                return Err(Failure::refused(
                    "a key of the window's state is 1 to 100 bytes",
                ));
            }
            daemon.write(|store| {
                store.set_window_state(&key, (!value.is_null()).then_some(&value))?;
                Ok(((), None::<flottille_core::protocol::Event>))
            })?;
            Ok(json!({}))
        }
        other => Err(Failure::new(
            "unknown-method",
            format!("unknown method `{other}`"),
        )),
    }
}

/// The pictures of a draft as the window takes them: the MIME type and the bytes in base64.
fn pictures_of(daemon: &Daemon, key: &str, names: &[String]) -> Vec<Value> {
    use base64::Engine as _;
    let place = folder(&daemon.paths, key);
    names
        .iter()
        .filter_map(|name| {
            let (_, extension) = name.rsplit_once('.')?;
            let (mime, _) = IMAGE_TYPES.iter().find(|(_, e)| *e == extension)?;
            let bytes = std::fs::read(place.join(name)).ok()?;
            Some(json!({"mime": mime,
                "data": base64::engine::general_purpose::STANDARD.encode(bytes)}))
        })
        .collect()
}

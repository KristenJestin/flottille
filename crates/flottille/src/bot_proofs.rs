//! What proves a bot's task done (`docs/bots.md`, "Its tasks", #2224): a link, a file the bot may
//! read, the report of a session of its scope, or a run that ended well. What is no link is kept as
//! a file in the bot's folder, as it was when it was given, and said by an event ([`KEPT`]) whose
//! number `agent.file` serves it by: one way to open it, on every device, whatever becomes of the
//! session or of the file since.

use std::sync::Arc;

use flottille_core::bot::ProofFile;
use flottille_core::protocol::attached;
use flottille_core::run::RunState;
use serde_json::{Value, json};

use crate::daemon::Daemon;
use crate::mcp::Grant;

/// The event of the bot's conversation that keeps the file of a proof; nothing of it is drawn: the
/// task says it.
pub const KEPT: &str = "bot.task_proof";

/// The longest line of a run a proof is named by, in characters.
const LINE_MAX: usize = 80;

/// A proof given, checked, not kept yet.
pub enum Proof {
    Link(String),
    File(Evidence),
}

/// What a proof that is no link says: how the task says it, the name of its file, what it holds.
pub struct Evidence {
    said: String,
    name: String,
    bytes: Vec<u8>,
}

/// What `given` proves with, for the bot of `grant`, or why it proves nothing.
pub async fn of(daemon: &Arc<Daemon>, grant: &Grant, given: &str) -> Result<Proof, String> {
    if given.starts_with("https://") || given.starts_with("http://") {
        return Ok(Proof::Link(crate::mcp::masked(given, &grant.place)));
    }
    if is_id(given) {
        return match here(daemon, grant, given) {
            Some(found) => found,
            None => crate::across::proof_there(daemon, &grant.agent, given).await,
        }
        .map(Proof::File);
    }
    file(daemon, grant, given).await.map(Proof::File)
}

/// Whether `word` is made as an id of Flottille's is (`agent::new_id`).
fn is_id(word: &str) -> bool {
    word.len() == 12 && word.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The file at the path `given`, checked as a path of the bot's message is (`show::path_given`).
async fn file(daemon: &Arc<Daemon>, grant: &Grant, given: &str) -> Result<Evidence, String> {
    let refused = |why: String| match why.starts_with("refused: ") {
        true => why,
        false => format!("refused: {why}"),
    };
    if !given.starts_with('/') && !given.starts_with("~/") {
        return Err(format!(
            "refused: {given}: a file that proves a task is named by its full path"
        ));
    }
    let found = {
        let (daemon, grant, given) = (daemon.clone(), grant.clone(), given.to_owned());
        crate::timings::spawn_blocking(move || crate::show::path_given(&daemon, &grant, &given))
            .await
            .map_err(|error| error.to_string())?
            .map_err(refused)?
    };
    let most = attached::MAX_FILE_BYTES as u64;
    let bytes = crate::show::whole(daemon, &grant.agent, &found, most)
        .await
        .map_err(refused)?;
    if left_unmasked(&found, &bytes) {
        return Err(format!(
            "refused: {given}: {} does not mask the secrets of what it sends: update Flottille \
             there, or give a link, a report or a run",
            found["machine"].as_str().unwrap_or("its machine")
        ));
    }
    let bytes = {
        let (daemon, grant, found) = (daemon.clone(), grant.clone(), found.clone());
        crate::timings::spawn_blocking(move || masked(&daemon, &grant, &found, bytes))
            .await
            .map_err(|error| error.to_string())?
    };
    let name = std::path::Path::new(found["target"].as_str().unwrap_or_default())
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("file");
    let name = attached::shown_name(name);
    Ok(Evidence {
        said: name.clone(),
        name,
        bytes,
    })
}

/// Whether `bytes` are a text of a machine of before, which sent it without masking it: this one
/// does not know the values of that one's files of secrets.
fn left_unmasked(found: &Value, bytes: &[u8]) -> bool {
    found["there"].is_object() && !found["masked"].is_string() && is_text(bytes)
}

/// Whether `bytes` are a text, whatever its encoding: a read shows one decoded as well as it can,
/// and masks it. A PDF may be made of text alone, which masking would break.
fn is_text(bytes: &[u8]) -> bool {
    !bytes.contains(&0) && !crate::attached::is_pdf(bytes)
}

/// The bytes of the file `found` as they are kept: a text masked as all that is stored is, anything
/// else, and a text that holds no secret, as it came. The machine that has the file does it before
/// it sends it (`show::serve_file`), with the values of its own places.
pub fn masked(daemon: &Daemon, grant: &Grant, found: &Value, bytes: Vec<u8>) -> Vec<u8> {
    if !is_text(&bytes) {
        return bytes;
    }
    let mut values = grant.place.secret_values();
    // The path of a file of another machine says nothing of this one's.
    if !found["there"].is_object() {
        let target = std::path::Path::new(found["target"].as_str().unwrap_or_default());
        values.extend(crate::show::secrets_around(daemon, grant, target));
    }
    // Decoded as a read decodes it (`files::read_page`).
    let text = String::from_utf8_lossy(&bytes);
    let masked = flottille_core::secrets::mask_also(&text, &std::env::vars_os().collect(), &values);
    match masked == text {
        true => bytes,
        false => masked.into_bytes(),
    }
}

/// What the session or the run `id` of this machine proves for the caller of `grant`, a bot or its
/// stand-in; `None` when it is neither, or not the bot's to see: said as one that is not there.
fn here(daemon: &Daemon, grant: &Grant, id: &str) -> Option<Result<Evidence, String>> {
    if let Ok(Some(agent)) = daemon.read(|store| store.agent(id)) {
        if !seen(daemon, grant, id) {
            return None;
        }
        let title = agent.title.unwrap_or(agent.id);
        let report = daemon
            .read(|store| store.last_agent_events(id, "agent.reported", 1))
            .unwrap_or_default()
            .into_iter()
            .next();
        return Some(match report {
            None => Err(format!(
                "refused: «{title}» has made no report: it proves nothing yet"
            )),
            Some(report) => Ok(Evidence {
                said: format!("Report of «{title}»"),
                name: "report.txt".to_owned(),
                bytes: report.data["text"].as_str().unwrap_or_default().into(),
            }),
        });
    }
    let run = daemon.read(|store| store.run(id)).ok().flatten()?;
    let mine = match &run.agent {
        Some(agent) => seen(daemon, grant, agent),
        None => crate::bots::covers(daemon, &grant.agent, &run.project),
    };
    if !mine {
        return None;
    }
    let line = crate::mcp::masked(&run.line, &grant.place);
    let short = crate::mcp::cut(&line, LINE_MAX);
    if run.state != RunState::Exited || run.exit_code != Some(0) {
        let how = match (run.state, run.exit_code) {
            (RunState::Exited, Some(code)) => format!("ended with exit code {code}"),
            (RunState::Exited, None) => "was killed".to_owned(),
            (RunState::Running, _) => "still runs".to_owned(),
            (state, _) => format!("was {}", state.as_str()),
        };
        return Some(Err(format!(
            "refused: the run «{short}» {how}: a run proves a task once it ended with exit code 0"
        )));
    }
    let text = format!(
        "$ {line}\nin {}\nexit code 0\n\n{}",
        run.folder.display(),
        run.output
    );
    Some(Ok(Evidence {
        said: format!("Run of «{short}», exit code 0"),
        name: "output.txt".to_owned(),
        bytes: crate::mcp::masked(&text, &grant.place).into(),
    }))
}

/// Whether what the agent `id` did is the bot's to see: its own, its agents' (one it started from
/// another machine has its stand-in here for parent), or that of a session of the user's in its scope.
fn seen(daemon: &Daemon, grant: &Grant, id: &str) -> bool {
    let root = crate::tree::root_of(daemon, id);
    root == grant.agent
        || daemon
            .read(|store| store.agent(&root))
            .ok()
            .flatten()
            .is_some_and(|root| {
                crate::across::parent_of(daemon, &root).as_ref() == Some(&grant.agent)
                    || crate::bots::covers_session(daemon, &grant.agent, &root.id, &root.project)
                        && crate::tree::users_session(daemon, &root)
            })
}

/// What [`here`] answers a machine whose bot asks it: `proof` null when nothing here is called
/// `id`.
pub fn answered(daemon: &Daemon, grant: &Grant, id: &str) -> Value {
    json!({"proof": match here(daemon, grant, id) {
        None => Value::Null,
        Some(Err(why)) => json!({"refused": why}),
        Some(Ok(found)) => json!({"said": found.said, "name": found.name,
            "text": String::from_utf8_lossy(&found.bytes)}),
    }})
}

/// What another machine answered ([`answered`]); `None` when it has nothing of that name.
pub fn told(answer: &Value) -> Option<Result<Evidence, String>> {
    let proof = answer["proof"].as_object()?;
    let text = |key: &str| proof.get(key).and_then(Value::as_str);
    if let Some(why) = text("refused") {
        return Some(Err(why.to_owned()));
    }
    Some(Ok(Evidence {
        said: text("said")?.to_owned(),
        name: attached::shown_name(text("name")?),
        bytes: text("text")?.into(),
    }))
}

/// Keeps a proof of the bot `bot`: how its task says it, and its file when it is no link.
pub fn keep(
    daemon: &Daemon,
    bot: &str,
    proof: Proof,
) -> Result<(String, Option<ProofFile>), String> {
    let found = match proof {
        Proof::Link(link) => return Ok((link, None)),
        Proof::File(found) => found,
    };
    let kept = crate::attached::keep_one(&daemon.paths, bot, &found.name, &found.bytes)
        .map_err(|error| format!("the proof cannot be kept: {error}"))?;
    let data = json!({"agent": bot, "kind": "file", "name": kept, "shown": found.name});
    let shown = daemon
        .write(|store| {
            let event = store.append_agent_event(bot, KEPT, data, false)?;
            Ok((event.seq, event))
        })
        .map_err(|error| error.to_string())?;
    let file = ProofFile {
        shown,
        name: found.name,
    };
    Ok((found.said, Some(file)))
}

/// The copy kept of a proof the task of `bot` no longer has goes.
pub fn forget(daemon: &Daemon, bot: &str, file: &ProofFile) {
    let event = daemon
        .read(|store| store.agent_events(bot, file.shown.saturating_sub(1), 1))
        .unwrap_or_default()
        .into_iter()
        .find(|event| event.seq == file.shown && event.name == KEPT);
    if let Some(name) = event.as_ref().and_then(|event| event.data["name"].as_str())
        && attached::is_file_name(name)
    {
        let _ = std::fs::remove_file(daemon.paths.images(bot).join(name));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_a_machine_of_before_sent_unmasked_is_not_kept() {
        let there = json!({"key": "ab", "shown": 4});
        let before = json!({"there": there});
        assert!(left_unmasked(&before, b"DB_PASSWORD was used\n"));
        // One byte that is no UTF-8 leaves it a text.
        assert!(left_unmasked(&before, b"caf\xe9: DB_PASSWORD was used\n"));
        // What is never masked is kept, whichever machine it is of.
        assert!(!left_unmasked(&before, b"\x89PNG\xff\x00"));
        assert!(!left_unmasked(&before, b"%PDF-1.7\n"));
        let now = json!({"there": there, "masked": "site"});
        assert!(!left_unmasked(&now, b"DB_PASSWORD was used\n"));
        assert!(!left_unmasked(&json!({"target": "/w/a.log"}), b"here\n"));
    }
}

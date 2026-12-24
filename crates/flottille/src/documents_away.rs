//! The documents of the user's other machines (`docs/documents.md`, "Machines are one"): the last
//! copy of each, kept here from what its machine sends while it is linked, read while that machine
//! is off, with what the user corrected meanwhile. A correction for a machine that is off waits as
//! any message of theirs to it does (`across::keep_write`) and is merged there by the very code
//! that merges it here; the copy only reflects.

use std::collections::BTreeMap;
use std::sync::Arc;

use flottille_core::document::Document;
use flottille_core::document::merge::Both;
use flottille_core::store::DocumentCopy;
use flottille_link::{
    DocumentNews, DocumentsAsk, Link, MOST_DOCUMENTS, MachineMessage, Message, PublicKey, Received,
    Role, Streamed,
};
use serde_json::{Value, json};
use tokio::sync::broadcast::error::RecvError;

use crate::daemon::Daemon;
use crate::documents::CHANGED;
use crate::link::Remote;
use crate::projects::Failure;

/// The most bytes a document takes in a frame: under the link's limit, with room to spare.
const FRAME_BYTES: usize = flottille_link::FRAME_LIMIT - 4_096;

// The machine of the documents.

/// What tells a document from what it was: its last version, when it was written, and what is
/// left to choose.
fn mark_of(document: &Document) -> String {
    format!(
        "{}-{}-{}",
        document.version.number,
        document.version.at,
        document
            .choices
            .iter()
            .map(|choice| choice.id.to_string())
            .collect::<Vec<_>>()
            .join(".")
    )
}

/// Sends the machine `name` the documents it does not hold as they are, then each as it changes,
/// for as long as the stream lasts.
pub(crate) async fn serve(
    remote: Arc<Remote>,
    name: String,
    received: Received,
    ask: DocumentsAsk,
) {
    if let Err(why) = ask.check() {
        received.answer(Err(why));
        return;
    }
    let live = remote
        .daemon()
        .and_then(|daemon| daemon.live().map(|live| (daemon, live)));
    // Subscribed before anything is read: what changes from now comes live.
    let Some((daemon, mut live)) = live else {
        received.answer(Err("the daemon is stopping".to_owned()));
        return;
    };
    let mut stream = received.stream();
    if !stream.send(b"{}").await {
        return;
    }
    let mut sent = ask.held;
    let gone = stream.gone();
    tokio::pin!(gone);
    let mut all = true;
    loop {
        if all && !send_all(&daemon, &name, &mut stream, &mut sent).await {
            break;
        }
        all = false;
        let event = tokio::select! {
            _ = &mut gone => break,
            event = live.recv() => event,
        };
        match event {
            Ok(event) if event.name == CHANGED && event.data["document"]["machine"].is_null() => {
                let Some(id) = event.data["document"]["id"].as_str() else {
                    continue;
                };
                if !send(&daemon, &name, &mut stream, &mut sent, id).await {
                    break;
                }
            }
            Ok(_) => {}
            // Too many at once: what changed meanwhile is told by the marks.
            Err(RecvError::Lagged(_)) => all = true,
            Err(RecvError::Closed) => break,
        }
    }
    stream.end().await;
}

async fn send_all(
    daemon: &Daemon,
    name: &str,
    stream: &mut Streamed,
    sent: &mut BTreeMap<String, String>,
) -> bool {
    let Ok(documents) = daemon.read(|store| store.documents(None, None)) else {
        return true;
    };
    let removed: Vec<String> = sent
        .keys()
        .filter(|id| !documents.iter().any(|document| document.id == **id))
        .cloned()
        .collect();
    let there = documents
        .into_iter()
        .take(MOST_DOCUMENTS)
        .map(|document| document.id);
    for id in removed.into_iter().chain(there) {
        if !send(daemon, name, stream, sent, &id).await {
            return false;
        }
    }
    true
}

/// Sends the document `id` as it is now, unless it was sent so already.
async fn send(
    daemon: &Daemon,
    name: &str,
    stream: &mut Streamed,
    sent: &mut BTreeMap<String, String>,
    id: &str,
) -> bool {
    let read = daemon.read(|store| {
        let Some(document) = store.document(id)? else {
            return Ok(None);
        };
        let text = store.document_text(id, document.version.number)?;
        let handed = store.document_handed(id)?.unwrap_or_default();
        Ok(Some((document, text.map(|text| text.text), handed)))
    });
    let mut news = DocumentNews {
        id: id.to_owned(),
        ..DocumentNews::default()
    };
    match read {
        Ok(Some((document, text, handed))) => {
            news.mark = mark_of(&document);
            if sent.get(id) == Some(&news.mark) {
                return true;
            }
            sent.insert(id.to_owned(), news.mark.clone());
            news.document = Some(document.to_json());
            news.choices = serde_json::to_value(&document.choices).unwrap_or_default();
            (news.text, news.handed) = (text, handed);
        }
        Ok(None) => {
            sent.remove(id);
        }
        Err(error) => {
            eprintln!("flottille daemon: the document {id} was not sent to {name}: {error}");
            return true;
        }
    }
    let mut frame = serde_json::to_vec(&news).unwrap_or_default();
    if frame.len() > FRAME_BYTES {
        // Read there alone.
        (news.text, news.handed, news.choices) = (None, String::new(), json!([]));
        frame = serde_json::to_vec(&news).unwrap_or_default();
    }
    stream.send(&frame).await
}

// The machine that keeps their copy.

/// Asks the machine `name`, linked by `link` of `generation`, for its documents, and keeps their
/// last copy while that link is the machine's.
pub(crate) async fn follow(remote: Arc<Remote>, link: Link, name: String, generation: u64) {
    let key = link.peer();
    let Some(daemon) = remote.daemon() else {
        return;
    };
    let machine = crate::link::hex_of(&key);
    if !is_runner(&remote, &key) {
        return;
    }
    let held = daemon
        .read(|store| store.document_marks(&machine))
        .unwrap_or_default();
    let ask = DocumentsAsk {
        held: held.into_iter().collect(),
    };
    let message = Message::Machine(MachineMessage::Documents(ask));
    let Ok(mut answers) = link.ask(&message).await else {
        return;
    };
    // One of before knows no document, and has none.
    let Some(Ok(_)) = answers.next().await else {
        return;
    };
    while let Some(Ok(frame)) = answers.next().await {
        let news = match serde_json::from_value::<DocumentNews>(frame) {
            Ok(news) if news.check().is_ok() => news,
            _ => {
                eprintln!("flottille daemon: {name} sent what is no document's");
                continue;
            }
        };
        // Its link and its role as of this frame, as a ghost's.
        if !remote.on_link(&key, generation) {
            return;
        }
        if is_runner(&remote, &key) {
            keep(&daemon, &machine, &name, news);
            // Its role may have changed since it was checked: then the next list cuts it again.
            remote.kept_for(&key);
        }
    }
}

fn is_runner(remote: &Remote, key: &PublicKey) -> bool {
    remote.listed().is_ok_and(|(members, _)| {
        members
            .by_machine(key)
            .is_some_and(|member| member.role == Role::Runner)
    })
}

fn keep(daemon: &Daemon, machine: &str, name: &str, news: DocumentNews) {
    let id = news.id.clone();
    let gone = news.document.is_none();
    let kept = match news.document {
        Some(document) => {
            let copy = DocumentCopy {
                machine: machine.to_owned(),
                id: id.clone(),
                document,
                text: news.text,
                handed: news.handed,
                choices: serde_json::from_value(news.choices).unwrap_or_default(),
                mark: news.mark,
            };
            daemon.write(|store| {
                store
                    .keep_document_copy(&copy, MOST_DOCUMENTS)
                    .map(|()| ((), None))
            })
        }
        None => daemon.write(|store| {
            store
                .forget_document_copy(machine, &id)
                .map(|()| ((), None))
        }),
    };
    if let Err(error) = kept {
        eprintln!("flottille daemon: the copy of the document {id} of {name}: {error}");
        return;
    }
    if !gone {
        say(daemon, &id);
        return;
    }
    let said = json!({"document": {"id": id, "machine": name}, "removed": true});
    if let Err(error) = daemon.emit(CHANGED, said) {
        eprintln!("flottille daemon: the copy of the document {id} of {name}: {error}");
    }
}

// What is read here.

/// A copy with what the user corrected of it since, which waits for its machine.
pub struct Away {
    pub copy: DocumentCopy,
    /// Its machine's name.
    pub machine: String,
    pub both: Both,
    pub waiting: usize,
}

impl Away {
    /// The document as `document.list` gives it, on its machine.
    pub fn to_json(&self) -> Value {
        let mut document = self.copy.document.clone();
        document["machine"] = json!(self.machine);
        document["waiting"] = json!(self.waiting);
        document["choices"] = json!(self.both.choices.len());
        document
    }
}

/// The copies of the documents of the user's other machines, only that of `id` when given: each as
/// it reads with the corrections that wait.
pub fn copies(daemon: &Daemon, id: Option<&str>) -> Vec<Away> {
    let copies = daemon
        .read(|store| store.document_copies(id))
        .unwrap_or_default();
    if copies.is_empty() {
        return Vec::new();
    }
    let names: BTreeMap<String, String> = daemon
        .read(|store| store.machine_sessions())
        .unwrap_or_default()
        .into_iter()
        .map(|(key, name, ..)| (key, name))
        .collect();
    let waiting = daemon
        .read(|store| store.outgoing(None))
        .unwrap_or_default();
    let corrections: Vec<(String, Value)> = waiting
        .into_iter()
        .filter_map(
            |outgoing| match serde_json::from_value(outgoing.message).ok()? {
                MachineMessage::Write(request) if request.signed.method == "document.edit" => {
                    let params = serde_json::from_str(&request.signed.params).ok()?;
                    Some((outgoing.machine, params))
                }
                _ => None,
            },
        )
        .collect();
    copies
        .into_iter()
        .filter_map(|copy| {
            let machine = match names.get(&copy.machine) {
                Some(name) => name.clone(),
                // It listed no session yet: its name among the user's machines.
                None => {
                    let key = serde_json::from_value(json!(copy.machine)).ok()?;
                    crate::link::remote_of(daemon).ok()?.name_of(&key)?
                }
            };
            let mut both = Both {
                handed: copy.handed.clone(),
                text: copy.text.clone().unwrap_or_default(),
                choices: copy.choices.clone(),
                numbered: copy
                    .choices
                    .iter()
                    .map(|choice| choice.id)
                    .max()
                    .unwrap_or(0),
            };
            let mut waiting = 0;
            for (_, params) in corrections.iter().filter(|(key, params)| {
                *key == copy.machine && params["document"] == copy.id.as_str()
            }) {
                let text = |key: &str| params[key].as_str().map(crate::documents::of_user);
                if let (Some(from), Some(text)) = (text("from"), text("text")) {
                    both = both.corrected(&from, &text);
                    waiting += 1;
                }
            }
            Some(Away {
                copy,
                machine,
                both,
                waiting,
            })
        })
        .collect()
}

/// `document.show` of a document of another machine, from its copy here; none when there is none.
pub fn show(daemon: &Daemon, id: &str, version: Option<u64>) -> Option<Result<Value, Failure>> {
    let away = copies(daemon, Some(id)).pop()?;
    let last = away.copy.document["version"]["number"].as_u64();
    let there = |what: &str| {
        Failure::refused(format!(
            "{what} is on {} alone: ask it there (--machine {})",
            away.machine, away.machine
        ))
    };
    if version.is_some() && version != last {
        return Some(Err(there(&format!(
            "the version {} of the document {id}",
            version.unwrap_or_default()
        ))));
    }
    if away.copy.text.is_none() {
        return Some(Err(there(&format!(
            "the text of the document {id}, too long for a copy here,"
        ))));
    }
    let choices: Vec<Value> = away.both.choices.iter().map(|c| c.to_json()).collect();
    Some(Ok(json!({
        "document": away.to_json(),
        "version": last,
        "text": away.both.text,
        "given": null,
        "choices": choices,
    })))
}

/// The document a kept request corrects; none for any other.
pub(crate) fn corrected(request: &flottille_link::Request) -> Option<String> {
    let params: Value = serde_json::from_str(&request.signed.params).ok()?;
    (request.signed.method == "document.edit")
        .then(|| params["document"].as_str().map(str::to_owned))
        .flatten()
}

/// Says that the copy of the document `id` reads otherwise: a correction waits, or no longer does.
pub(crate) fn say(daemon: &Daemon, id: &str) {
    if let Some(away) = copies(daemon, Some(id)).pop()
        && let Err(error) = daemon.emit(CHANGED, json!({"document": away.to_json()}))
    {
        eprintln!("flottille daemon: the copy of the document {id}: {error}");
    }
}

/// A message kept for another machine left: when it was a correction, its document waits for one
/// less.
pub(crate) fn settled(daemon: &Daemon, outgoing: &flottille_core::store::Outgoing) {
    if let Ok(MachineMessage::Write(request)) = serde_json::from_value(outgoing.message.clone())
        && let Some(id) = corrected(&request)
    {
        say(daemon, &id);
    }
}

/// The title of the document `id` of the machine of key `machine`, as its copy here says it.
pub fn title(daemon: &Daemon, machine: &str, id: &str) -> Option<String> {
    let copies = daemon.read(|store| store.document_copies(Some(id))).ok()?;
    let copy = copies.into_iter().find(|copy| copy.machine == machine)?;
    copy.document["title"].as_str().map(str::to_owned)
}

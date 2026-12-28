//! The documents of the user's other machines (`docs/documents.md`, "Machines are one"): the last
//! copy of each, kept here from what its machine sends while it is linked, read while that machine
//! is off, with what the user corrected meanwhile. A correction for a machine that is off waits as
//! any message of theirs to it does (`across::keep_write`) and is merged there by the very code
//! that merges it here; the copy only reflects.

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use flottille_core::document::aside;
use flottille_core::document::merge::{self, Both};
use flottille_core::store::{DocumentCopy, Outgoing, TakenWrite};
use flottille_link::{
    Corrected, DocumentNews, DocumentsAsk, Link, MOST_DOCUMENT_BYTES, MOST_DOCUMENTS,
    MachineMessage, Message, Received, Request, Role, Streamed,
};
use serde_json::{Value, json};
use tokio::sync::broadcast::error::RecvError;

use crate::daemon::Daemon;
use crate::documents::CHANGED;
use crate::link::Remote;
use crate::projects::Failure;

/// The most bytes a document takes in a frame: under the link's limit, with room to spare.
const FRAME_BYTES: usize = flottille_link::FRAME_LIMIT - 4_096;

/// Held while a copy is read and said: what is said last is what it is.
static SAYING: Mutex<()> = Mutex::new(());

/// What was dropped last of what the user wrote in each document of another machine, by that
/// machine's key and the document's id: when, and the notice's words. A client that says what waits
/// tells by it what was dropped from what was taken.
static DROPPED: Mutex<BTreeMap<(String, String), (u64, String)>> = Mutex::new(BTreeMap::new());

// The machine of the documents.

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
                if !send(&daemon, &name, &mut stream, &mut sent, id, false).await {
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

/// Sends what changed while the two machines were apart, then its end.
async fn send_all(
    daemon: &Arc<Daemon>,
    name: &str,
    stream: &mut Streamed,
    sent: &mut BTreeMap<String, u64>,
) -> bool {
    let (reading, held) = (daemon.clone(), sent.clone());
    let read = crate::timings::spawn_blocking(move || {
        reading.read(|store| {
            let mut ids = Vec::new();
            for id in held.into_keys() {
                if store.document_revision(&id)?.is_none() {
                    ids.push(id);
                }
            }
            ids.extend(store.documents_to_copy(MOST_DOCUMENTS, MOST_DOCUMENT_BYTES)?);
            Ok(ids)
        })
    });
    let Ok(Ok(ids)) = read.await else {
        return true;
    };
    for id in ids {
        if !send(daemon, name, stream, sent, &id, true).await {
            return false;
        }
    }
    let end = serde_json::to_vec(&DocumentNews::default()).unwrap_or_default();
    stream.send(&end).await
}

/// Sends the document `id` as it is now, unless it was sent so already; `more`: another follows.
async fn send(
    daemon: &Daemon,
    name: &str,
    stream: &mut Streamed,
    sent: &mut BTreeMap<String, u64>,
    id: &str,
    more: bool,
) -> bool {
    let read = daemon.read(|store| {
        let Some(document) = store.document(id)? else {
            return Ok(None);
        };
        let text = store.document_text(id, document.version.number)?;
        let handed = store.document_handed(id)?.unwrap_or_default();
        let mark = store.document_revision(id)?.unwrap_or_default();
        Ok(Some((document, text.map(|text| text.text), handed, mark)))
    });
    let mut news = DocumentNews {
        id: id.to_owned(),
        more,
        ..DocumentNews::default()
    };
    match read {
        Ok(Some((document, text, handed, mark))) => {
            news.mark = mark;
            if sent.get(id) == Some(&news.mark) {
                return true;
            }
            sent.insert(id.to_owned(), mark);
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
/// last copy while that link is the machine's: done while it is a runner (`Remote::while_runner`).
pub(crate) async fn follow(remote: Arc<Remote>, link: Link, name: String, generation: u64) {
    let key = link.peer();
    let Some(daemon) = remote.daemon() else {
        return;
    };
    let machine = crate::link::hex_of(&key);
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
    // What came of the list of what changed meanwhile, said once it is whole.
    let mut unsaid = false;
    while let Some(Ok(frame)) = answers.next().await {
        let news = match serde_json::from_value::<DocumentNews>(frame) {
            Ok(news) if news.check().is_ok() => news,
            _ => {
                eprintln!("flottille daemon: {name} sent what is no document's");
                continue;
            }
        };
        if news.ends() {
            if std::mem::take(&mut unsaid) {
                say_all(&daemon, &name);
            }
            continue;
        }
        // Its link and its role as of this frame, as a ghost's.
        if !remote.on_link(&key, generation) {
            break;
        }
        // The text is merged with what waits, off the daemon's thread.
        let (keeping, machine, name) = (daemon.clone(), machine.clone(), name.clone());
        let remote = remote.clone();
        let more = news.more;
        let kept = crate::timings::spawn_blocking(move || {
            crate::across::held_first("FLOTTILLE_TEST_HELD_COPY_FILE");
            // A list that cannot be read now takes no role away.
            if remote.is_runner(&key) != Some(false) {
                keep(&keeping, &machine, &name, news);
                // Its role may have changed since it was checked: then the next list cuts it.
                remote.kept_for(&key);
            }
        });
        // Waited for whatever it is: two kept at once may be written the older one last.
        let kept = kept.await.is_ok();
        unsaid |= more && kept;
    }
    if unsaid {
        say_all(&daemon, &name);
    }
}

/// Says that several of the documents of the machine `name` changed at once.
fn say_all(daemon: &Daemon, name: &str) {
    if let Err(error) = daemon.emit(CHANGED, json!({"machine": name})) {
        eprintln!("flottille daemon: the documents of {name}: {error}");
    }
}

/// Forgets the copies of every machine but `runners`: one that left the user's, or all of them
/// once this one did.
pub(crate) fn forget_but(daemon: &Daemon, runners: &[String]) {
    let any = daemon.read(|store| store.document_copies(None, false));
    if !any.is_ok_and(|copies| copies.iter().any(|copy| !runners.contains(&copy.machine))) {
        return;
    }
    let names = names(daemon);
    let gone = daemon.write(|store| {
        store
            .forget_document_copies_except(runners)
            .map(|gone| (gone, None))
    });
    for machine in gone.unwrap_or_default() {
        say_all(daemon, names.get(&machine).unwrap_or(&machine));
    }
}

/// The name each machine that listed its sessions here had then, by its key.
fn names(daemon: &Daemon) -> BTreeMap<String, String> {
    daemon
        .read(|store| store.machine_sessions())
        .unwrap_or_default()
        .into_iter()
        .map(|(key, name, ..)| (key, name))
        .collect()
}

fn keep(daemon: &Daemon, machine: &str, name: &str, news: DocumentNews) {
    let (id, more) = (news.id.clone(), news.more);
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
                taken: Vec::new(),
            };
            daemon.write(|store| {
                store
                    .keep_document_copy(&copy, MOST_DOCUMENTS, MOST_DOCUMENT_BYTES)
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
    if more {
        return;
    }
    if !gone {
        say_now(daemon, &id);
        return;
    }
    let said = json!({"document": {"id": id, "machine": name}, "removed": true});
    if let Err(error) = daemon.emit(CHANGED, said) {
        eprintln!("flottille daemon: the copy of the document {id} of {name}: {error}");
    }
}

// What is read here.

/// A copy with what the user wrote of it since, which waits for its machine or is on its way back
/// from it.
pub struct Away {
    pub copy: DocumentCopy,
    /// Its machine's name.
    pub machine: String,
    /// Its text and what is left to choose in it, with what waits.
    pub both: Both,
    /// The writes it reads with, each by the number of its request.
    pub holds: Vec<String>,
}

impl Away {
    fn new(copy: DocumentCopy, machine: String, writes: &[TakenWrite]) -> Away {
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
        for write in writes {
            // As its machine keeps them.
            let mut params = write.params.clone();
            for key in ["from", "text"] {
                if let Some(text) = params[key].as_str().map(crate::documents::of_user) {
                    params[key] = json!(text);
                }
            }
            both = both.written(&write.method, &params);
        }
        // What the corrections that wait leave to choose is numbered there, once they are merged.
        both.choices
            .retain(|choice| copy.choices.iter().any(|there| there.id == choice.id));
        Away {
            copy,
            machine,
            both,
            holds: writes.iter().map(|write| write.nonce.clone()).collect(),
        }
    }

    /// The document as `document.list` gives it, on its machine.
    pub fn to_json(&self) -> Value {
        let mut document = self.copy.document.clone();
        document["machine"] = json!(self.machine);
        document["waiting"] = json!(self.holds.len());
        document["taken"] = json!(self.copy.taken.len());
        document["choices"] = json!(self.both.choices.len());
        document
    }
}

/// The copies of the documents of the user's other machines, only that of `id` when given: each as
/// it reads with what waits. Without `id`, a text is read only of those something waits for.
pub fn copies(daemon: &Daemon, id: Option<&str>) -> Vec<Away> {
    let Ok(remote) = crate::link::remote_of(daemon) else {
        return Vec::new();
    };
    // Read at once: what its machine takes leaves what waits as it comes beside the copy.
    let read = daemon.read(|store| {
        let copies = store.document_copies(id, id.is_some())?;
        let waiting = match copies.is_empty() {
            true => Vec::new(),
            false => store.outgoing(None)?,
        };
        Ok((copies, waiting))
    });
    let (copies, waiting) = read.unwrap_or_default();
    if copies.is_empty() {
        return Vec::new();
    }
    // The runners among the user's machines now; those trusted while that list cannot be read.
    let machines: BTreeMap<String, String> = match remote.listed() {
        Ok((members, _)) => members
            .members()
            .iter()
            .filter(|member| member.role == Role::Runner)
            .filter_map(|member| {
                let key = member.machine.as_ref()?;
                Some((crate::link::hex_of(key), member.name.clone()))
            })
            .collect(),
        Err(_) => remote
            .trusted_keys()
            .unwrap_or_default()
            .iter()
            .filter_map(|key| Some((crate::link::hex_of(key), remote.name_of(key)?)))
            .collect(),
    };
    let waiting: Vec<(String, Waits)> = waiting
        .into_iter()
        .filter_map(|outgoing| Some((outgoing.machine.clone(), write_of(&outgoing)?)))
        .collect();
    copies
        .into_iter()
        .filter_map(|mut copy| {
            let machine = machines.get(&copy.machine)?.clone();
            let mut writes = copy.taken.clone();
            for (key, waits) in &waiting {
                if *key == copy.machine && waits.params["document"] == copy.id.as_str() {
                    writes.push(waits.write(0));
                }
            }
            if id.is_none() && !writes.is_empty() {
                let whole = daemon
                    .read(|store| store.document_copies(Some(&copy.id), true))
                    .unwrap_or_default();
                copy = whole
                    .into_iter()
                    .find(|whole| whole.machine == copy.machine)
                    .unwrap_or(copy);
            }
            Some(Away::new(copy, machine, &writes))
        })
        .collect()
}

/// The copies as `document.list` gives them: each says whether the session or the bot that handed it
/// is closed there, as far as its machine last listed them.
pub(crate) fn listed(daemon: &Daemon) -> Vec<Value> {
    let copies = copies(daemon, None);
    if copies.is_empty() {
        return Vec::new();
    }
    let lists = daemon.read(|store| store.machine_sessions());
    let live: BTreeMap<String, HashSet<String>> = lists
        .unwrap_or_default()
        .into_iter()
        .map(|(key, _, list, _)| {
            let ids = ["sessions", "bots"].into_iter();
            let ids = ids.flat_map(|part| list[part].as_array().into_iter().flatten());
            let ids = ids.filter_map(|one| one["id"].as_str().map(str::to_owned));
            (key, ids.collect())
        })
        .collect();
    copies
        .iter()
        .map(|away| {
            let mut said = away.to_json();
            let agent = said["agent"].as_str().unwrap_or_default();
            let live = live.get(&away.copy.machine);
            said["closed"] = json!(live.is_some_and(|live| !live.contains(agent)));
            said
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
    let dropped = DROPPED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&(away.copy.machine.clone(), id.to_owned()))
        .map(|(at, text)| json!({"at": at, "text": text}));
    Some(Ok(json!({
        "dropped": dropped,
        "document": away.to_json(),
        "version": last,
        "text": away.both.text,
        "given": null,
        "choices": choices,
        "holds": away.holds,
    })))
}

// What the user writes there, which waits here.

/// A write of a document as it waits for its machine.
struct Waits {
    /// The one it is served as.
    request: Request,
    /// What it asks: of several corrections, the one they make.
    params: Value,
    /// The first of them, or itself.
    first: Request,
}

impl Waits {
    /// The write, taken by its machine at `mark`; not yet when 0.
    fn write(&self, mark: u64) -> TakenWrite {
        TakenWrite {
            method: self.request.signed.method.clone(),
            params: self.params.clone(),
            mark,
            nonce: crate::across::hex(&self.request.signed.nonce.0),
        }
    }
}

/// The write of a document kept for its machine as `outgoing`; none for any other message.
fn write_of(outgoing: &Outgoing) -> Option<Waits> {
    match serde_json::from_value(outgoing.message.clone()).ok()? {
        MachineMessage::Write(request) if is_document_s(&request) => Some(Waits {
            params: params_of(&request),
            first: (*request).clone(),
            request: *request,
        }),
        MachineMessage::Corrected(both) => Some(Waits {
            params: both.params(),
            first: both.first,
            request: both.last,
        }),
        _ => None,
    }
}

/// The message among those `kept` for a machine, in order, whose place the correction `request`
/// takes, and what is kept there: what the user goes on writing while it is off is one version
/// there, as it is on one machine (`documents::correction`). Only of the last thing they wrote in
/// that document, when it is a correction and this one is written from it; not of one asked apart,
/// nor of one whose words it drops most of.
pub(crate) fn goes_on(kept: &[Outgoing], request: &Request) -> Option<(String, MachineMessage)> {
    if request.signed.method != "document.edit" {
        return None;
    }
    let params = params_of(request);
    let (id, waits) = kept.iter().rev().find_map(|outgoing| {
        let waits = write_of(outgoing)?;
        (waits.params["document"] == params["document"]).then_some((&outgoing.id, waits))
    })?;
    let text = |params: &Value, key: &str| params[key].as_str().map(crate::documents::of_user);
    // A choice and a version restored have no text.
    let before = text(&waits.params, "text")?;
    // One sent again, its answer lost, may be made there already: what follows it is written from
    // it, not from what it was written from.
    if params["apart"] == true
        || waits.params["apart"] == true
        || text(&params, "from")? != before
        || merge::drops_most(&before, &text(&params, "text")?)
    {
        return None;
    }
    let both = Corrected {
        first: waits.first,
        last: request.clone(),
    };
    both.check().ok()?;
    let message = MachineMessage::Corrected(Box::new(both));
    // Past what a frame holds it would never be sent.
    let bytes = serde_json::to_vec(&message).ok()?.len();
    (bytes <= FRAME_BYTES).then(|| (id.clone(), message))
}

/// Whether `outgoing` is still to be sent, now that it leaves: a correction may have taken the
/// place of one of a document since it was read, or the user a message back, and none does from now
/// on.
pub(crate) fn leaves(daemon: &Daemon, outgoing: &Outgoing) -> flottille_core::Result<bool> {
    if !outgoing.id.starts_with("write-") {
        return Ok(true);
    }
    daemon.write(|store| store.outgoing_leaves(&outgoing.id).map(|kept| (kept, None)))
}

/// Whether `request` is what the user writes in a document.
pub(crate) fn is_document_s(request: &Request) -> bool {
    request.signed.method.starts_with("document.")
}

fn params_of(request: &Request) -> Value {
    serde_json::from_str(&request.signed.params).unwrap_or_default()
}

/// What the user wrote, or closed: in which document or which conversation, and whether it is a
/// message.
pub(crate) struct WrittenIn {
    pub of: String,
    pub message: bool,
}

fn written(request: &Request) -> Option<WrittenIn> {
    let params = params_of(request);
    let keys = ["document", "bot", "agent"];
    let of = keys.iter().find_map(|key| params[*key].as_str())?;
    Some(WrittenIn {
        of: of.to_owned(),
        message: request.signed.method.ends_with(".send"),
    })
}

/// The same of a message kept for another machine; none for what no user wrote.
pub(crate) fn written_in(outgoing: &Outgoing) -> Option<WrittenIn> {
    match serde_json::from_value(outgoing.message.clone()).ok()? {
        MachineMessage::Write(request) | MachineMessage::Close(request) => written(&request),
        MachineMessage::Corrected(both) => written(&both.last),
        _ => None,
    }
}

/// Whether something waits already for the machine of key `machine` in the document, or in the
/// conversation, `request` writes in. A message goes past one that its machine said it cannot take
/// now, not past one on its way.
pub(crate) fn follows(daemon: &Daemon, machine: &str, request: &Request) -> bool {
    let Some(asked) = written(request) else {
        return false;
    };
    let read = daemon.read(|store| {
        Ok((
            store.outgoing_named(Some(machine), "write-")?,
            store.outgoing_held()?,
        ))
    });
    let (waiting, held) = read.unwrap_or_default();
    waiting
        .iter()
        .filter(|before| !(asked.message && held.contains(&before.id)))
        .filter_map(written_in)
        .any(|before| before.of == asked.of)
}

/// Whether `request` may wait for the machine of key `machine`, named `name`: a choice is one its
/// copy here has, by the number its machine gave it.
pub(crate) fn may_wait(
    daemon: &Daemon,
    machine: &str,
    name: &str,
    request: &Request,
) -> Result<(), String> {
    if request.signed.method != "document.choose" {
        return Ok(());
    }
    let params = params_of(request);
    let (id, choice) = (
        params["document"].as_str().unwrap_or_default(),
        &params["choice"],
    );
    let there = copies(daemon, Some(id)).into_iter().any(|away| {
        away.copy.machine == machine && away.both.choices.iter().any(|left| *choice == left.id)
    });
    match there {
        true => Ok(()),
        false => Err(format!(
            "the last copy here of the document {id} has nothing to choose as {choice}: what is \
             left to choose once {name} took what waits for it is chosen then"
        )),
    }
}

/// `outgoing` waits, or no longer does: says how the document it writes in reads, if it does.
pub(crate) fn say(daemon: &Arc<Daemon>, outgoing: &Outgoing) {
    let Some(id) =
        write_of(outgoing).and_then(|waits| waits.params["document"].as_str().map(str::to_owned))
    else {
        return;
    };
    let daemon = daemon.clone();
    crate::timings::spawn_blocking(move || say_now(&daemon, &id));
}

/// Says that the copy of the document `id` reads otherwise.
fn say_now(daemon: &Daemon, id: &str) {
    let _saying = SAYING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(away) = copies(daemon, Some(id)).pop()
        && let Err(error) = daemon.emit(CHANGED, json!({"document": away.to_json()}))
    {
        eprintln!("flottille daemon: the copy of the document {id}: {error}");
    }
}

/// The machine of `outgoing` took it, and answered `answer`: a write of a document stays beside the
/// copy until one that has it comes. Whether it was one: it is forgotten then.
pub(crate) fn taken(daemon: &Daemon, outgoing: &Outgoing, answer: &Value) -> bool {
    let (Some(waits), Some(mark)) = (write_of(outgoing), answer["mark"].as_u64()) else {
        return false;
    };
    let write = waits.write(mark);
    let id = write.params["document"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    daemon
        .write(|store| {
            store
                .document_write_taken(&outgoing.id, &outgoing.machine, &id, write)
                .map(|()| ((), None))
        })
        .is_ok()
}

/// The machine of key `machine` answered `answer` to `request`, a write of the user's in a document
/// of its, sent to it at once: it stays beside the copy here until one that has it comes, as one that
/// waited does. The copy never reads without what the user was told is saved.
pub(crate) fn answered(daemon: &Daemon, machine: &str, request: &Request, answer: &Value) {
    let Some(mark) = answer["mark"].as_u64().filter(|_| is_document_s(request)) else {
        return;
    };
    let mut params = params_of(request);
    for key in ["from", "text"] {
        if let Some(text) = params[key].as_str() {
            params[key] = json!(crate::documents::of_user(text));
        }
    }
    let id = params["document"].as_str().unwrap_or_default().to_owned();
    let write = TakenWrite {
        method: request.signed.method.clone(),
        params,
        mark,
        nonce: crate::across::hex(&request.signed.nonce.0),
    };
    let kept = daemon.write(|store| {
        store
            .document_write_taken("", machine, &id, write)
            .map(|()| ((), None))
    });
    if let Err(error) = kept {
        eprintln!("flottille daemon: the copy of the document {id}: {error}");
    }
}

/// `outgoing`, a write of a document, is being dropped, which the notice says as `text`: kept before
/// it waits no more, for whoever sees that it does.
pub(crate) fn is_dropped(outgoing: &Outgoing, text: String) {
    let Some(document) =
        write_of(outgoing).and_then(|waits| waits.params["document"].as_str().map(str::to_owned))
    else {
        return;
    };
    DROPPED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(
            (outgoing.machine.clone(), document),
            (flottille_core::store::now_ms(), text),
        );
}

/// Leaves the user's words in a file (`Paths::corrections`) before `outgoing`, a correction, is
/// dropped: its machine never had them. None for anything else, which holds no text of theirs.
pub(crate) fn leave_words(
    daemon: &Daemon,
    outgoing: &Outgoing,
) -> std::io::Result<Option<PathBuf>> {
    let Some(Waits {
        request, params, ..
    }) = write_of(outgoing)
    else {
        return Ok(None);
    };
    let Some(text) = params["text"].as_str() else {
        return Ok(None);
    };
    let title = title(daemon, &outgoing.machine, &params);
    // Named by its request's own number: another correction of the same document is another file.
    let nonce = &request.signed.nonce.0;
    let name: String = nonce[..6]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let text = crate::documents::of_user(text);
    aside::leave(&daemon.paths.corrections(), &title, &name, &text).map(Some)
}

/// What the notice says of `outgoing`, a write of a document, once it is dropped: what it was, the
/// document and its title. None for any other message.
pub(crate) fn dropped(daemon: &Daemon, outgoing: &Outgoing) -> Option<Value> {
    let Waits {
        request, params, ..
    } = write_of(outgoing)?;
    let kind = match request.signed.method.as_str() {
        "document.edit" => "correction",
        "document.choose" => "choice",
        "document.restore" => "restored version",
        _ => return None,
    };
    Some(json!({"kind": kind, "document": params["document"],
        "title": title(daemon, &outgoing.machine, &params)}))
}

/// The title of the document a write of `params` is of, as its copy here says it; once there is
/// none, the first line it was given, else its id.
fn title(daemon: &Daemon, machine: &str, params: &Value) -> String {
    let id = params["document"].as_str().unwrap_or_default();
    let copies = daemon
        .read(|store| store.document_copies(Some(id), false))
        .unwrap_or_default();
    let copy = copies.into_iter().find(|copy| copy.machine == machine);
    if let Some(title) = copy.and_then(|copy| copy.document["title"].as_str().map(str::to_owned)) {
        return title;
    }
    let text = crate::documents::of_user(params["text"].as_str().unwrap_or_default());
    let first = text
        .lines()
        .map(|line| line.trim_start_matches('#').trim())
        .find(|line| !line.is_empty())
        .unwrap_or(id);
    first.chars().take(80).collect()
}

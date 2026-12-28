//! What the user writes, until its machine has it: in a document (`docs/documents.md`, "On the
//! phone"), a passage corrected, one both wrote chosen, a version put back; and to a session or a
//! bot, a message ([`crate::messages`]). Each is in a file of the
//! core's own folder before anything is sent, so that an app killed loses nothing, and goes there
//! signed once: its machine knows a request it served already, whether this phone sends it again or
//! another machine of the user's, which was given it while that one was off, brings it. Words that no machine takes are said, and shown until the user let them go.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use flottille_link::{PublicKey, Request};
use flottille_protocol::document::{field, merge};
use flottille_protocol::quote;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::MobileError;
use crate::documents::DocumentText;
use crate::keys::write_private;
use crate::messages::MESSAGES;
use crate::mobile::{Core, Inner, Note, State, TOO_BIG};

/// What waits, and the words no machine took.
const FILE: &str = "corrections.json";
/// The waits between two tries on a machine that is linked and does not answer.
const AGAIN: Duration = Duration::from_secs(2);
const LONGEST: Duration = Duration::from_secs(30);
/// How long the page waits to say what became of what was written.
const SETTLED: Duration = Duration::from_secs(10);
/// How a request that is not taken at all is refused (`flottille_link::Requests::check`), by the
/// machines of before too: what it asks was not looked at.
const UNREAD: &str = "refused: this request ";
/// How many outcomes nobody asked for are remembered.
const TOLD: usize = 64;

/// Words the user wrote that no machine took: shown until they let them go.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct DocumentAside {
    pub id: u64,
    /// The document's, or whom the message is to.
    pub title: String,
    pub why: String,
    pub words: String,
    /// A message, not words of a document.
    #[serde(default)]
    pub message: bool,
}

/// A passage corrected: what names the correction, 0 when it changed nothing, and the document with
/// it, none when this phone holds nothing of the document.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DocumentCorrection {
    pub write: u64,
    pub text: Option<DocumentText>,
}

/// What became of a correction.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum DocumentSettled {
    /// Its machine has it. `notices`: what it says besides, a sentence each.
    Saved { notices: Vec<String> },
    /// Its machine does not answer: it goes there once it does.
    Waits,
    /// No machine takes it: its words are among the view's `asides`.
    Aside,
}

/// Something the user wrote in a document, or a message.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Write {
    pub id: u64,
    /// The key of its machine: the name may be another's tomorrow.
    pub key: String,
    pub machine: String,
    /// What it is written in: the document, or the conversation (`messages::conversation`). What is
    /// written in one goes in its order.
    #[serde(rename = "document")]
    pub of: String,
    title: String,
    method: String,
    pub params: Value,
    /// The passage as it was typed; the message, its quotes in its words.
    words: String,
    /// The request as it was signed, once it was sent.
    #[serde(default)]
    pub request: Option<Value>,
    /// The machine that keeps it too while its own is off.
    #[serde(default)]
    pub left_with: Option<String>,
    /// Those it was given to keep, whatever they answered but no: each may bring it.
    #[serde(default)]
    pub offered: Vec<String>,
    /// It was sent to its machine, which may have it though nothing came back.
    #[serde(default)]
    pub tried: bool,
    /// When it was written, in milliseconds since the Unix epoch.
    #[serde(default)]
    at: u64,
    /// The row of the session or the bot a message is to, for a phone started again while its
    /// machine is off (`View::place`).
    #[serde(default)]
    pub place: Value,
    /// It could not be sent as it was written: it is a version of its own there.
    #[serde(default)]
    waited: bool,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Kept {
    /// The first written first.
    #[serde(default)]
    writes: Vec<Write>,
    #[serde(default)]
    asides: Vec<DocumentAside>,
    /// The last number given.
    #[serde(default)]
    numbered: u64,
}

/// What a machine made of what was written, for whoever waits to say it.
#[derive(Clone, Debug)]
pub(crate) enum Told {
    Taken(Value),
    Refused { gone: bool, why: String },
}

/// The corrections as the core holds them.
pub(crate) struct Corrections {
    file: PathBuf,
    kept: Kept,
    told: BTreeMap<u64, Told>,
    /// The writes whose outcome a page waits to say itself.
    awaited: HashSet<u64>,
    /// What is written in one document or one conversation goes one at a time, in its order.
    turns: HashMap<(String, String), Arc<tokio::sync::Mutex<()>>>,
    pub(crate) changed: tokio::sync::watch::Sender<u64>,
}

impl Corrections {
    /// Those kept in `folder`; and why, when the file there cannot be read: it is put beside.
    pub(crate) fn read(folder: &Path) -> (Corrections, Option<String>) {
        let file = folder.join(FILE);
        let read = match std::fs::read(&file) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map(|mut kept: Kept| {
                    // The app went before they were taken.
                    kept.writes.iter_mut().for_each(|write| write.waited = true);
                    kept
                })
                .map_err(|error| error.to_string()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Kept::default()),
            Err(error) => Err(error.to_string()),
        };
        let (kept, why) = match read {
            Ok(kept) => (kept, None),
            Err(why) => {
                let _ = std::fs::rename(&file, folder.join("corrections.unread.json"));
                let why = format!("what you wrote and was not sent cannot be read: {why}");
                (Kept::default(), Some(why))
            }
        };
        let corrections = Corrections {
            file,
            kept,
            told: BTreeMap::new(),
            awaited: HashSet::new(),
            turns: HashMap::new(),
            changed: tokio::sync::watch::Sender::new(0),
        };
        (corrections, why)
    }

    pub(crate) fn asides(&self) -> Vec<DocumentAside> {
        self.kept.asides.clone()
    }

    fn save(&self) -> Result<(), MobileError> {
        let bytes = serde_json::to_vec(&self.kept).expect("a correction is JSON");
        write_private(&self.file, &bytes)
            .map_err(|error| MobileError::new(format!("it cannot be kept on this phone: {error}")))
    }

    fn number(&mut self) -> u64 {
        self.kept.numbered += 1;
        self.kept.numbered
    }

    pub(crate) fn write(&self, id: u64) -> Option<&Write> {
        self.kept.writes.iter().find(|write| write.id == id)
    }

    /// Keeps `write` before anything is sent of it.
    fn keep(&mut self, mut write: Write) -> Result<u64, MobileError> {
        write.id = self.number();
        let id = write.id;
        self.kept.writes.push(write);
        if let Err(error) = self.save() {
            self.kept.writes.pop();
            return Err(error);
        }
        Ok(id)
    }

    /// Changes `write` where it is kept, if it still is.
    pub(crate) fn change(
        &mut self,
        id: u64,
        change: impl FnOnce(&mut Write),
    ) -> Result<(), MobileError> {
        if let Some(write) = self.kept.writes.iter_mut().find(|write| write.id == id) {
            change(write);
        }
        self.save()
    }

    /// `write` waits no more: its words are shown to the user with `why`.
    fn is_aside(&mut self, write: Write, why: String) {
        let message = write.is_message();
        self.set_aside(write.id, write.title, write.words, why, message);
    }

    /// `id` names what was written.
    fn set_aside(&mut self, id: u64, title: String, words: String, why: String, message: bool) {
        if words.trim().is_empty() {
            return;
        }
        self.kept.asides.push(DocumentAside {
            id,
            title,
            why,
            words,
            message,
        });
    }

    /// The message `id` is taken back: it is nowhere any more.
    pub(crate) fn take_out(&mut self, id: u64) -> Result<Option<Write>, MobileError> {
        let Some(at) = self.kept.writes.iter().position(|write| write.id == id) else {
            return Ok(None);
        };
        let write = self.kept.writes.remove(at);
        if let Err(error) = self.save() {
            self.kept.writes.insert(at, write);
            return Err(error);
        }
        Ok(Some(write))
    }

    /// The messages that wait, the first written first: not one whose page still waits to say what
    /// becomes of it.
    pub(crate) fn messages(&self) -> impl Iterator<Item = &Write> {
        let writes = self.kept.writes.iter();
        writes.filter(|write| write.is_message() && !self.awaited.contains(&write.id))
    }

    /// The write `id` waits no more: what there is to say of it, when no page waits to.
    fn settle(&mut self, id: u64, told: Told) -> Option<String> {
        let at = self.kept.writes.iter().position(|write| write.id == id)?;
        let write = self.kept.writes.remove(at);
        let mut said = None;
        if let Told::Refused { gone, why } = &told {
            let why = match gone {
                true => write.removed().to_owned(),
                false => format!("{} did not take it: {why}.", write.machine),
            };
            let awaited = self.awaited.contains(&id);
            said = write.not_made(&why).filter(|_| !awaited);
            // A message whose page waits for its answer is back in its composer.
            if !(awaited && write.is_message()) {
                self.is_aside(write, why);
            }
        }
        self.told.insert(id, told);
        if self.told.len() > TOLD {
            self.told.pop_first();
        }
        // On the disk still when this fails: sent again later, and known there.
        let _ = self.save();
        self.said();
        said
    }

    fn said(&self) {
        self.changed.send_modify(|count| *count += 1);
    }

    /// Sets aside the words for the machines that are none of `machines`, the user's, by key: `why`
    /// says it of one, by its name.
    /// What there is to say of the others.
    fn left(
        &mut self,
        machines: &[(String, PublicKey)],
        why: impl Fn(&str) -> String,
    ) -> Vec<String> {
        let gone = |write: &Write| {
            let mut keys = machines
                .iter()
                .map(|(_, key)| crate::mobile::machine_id(key));
            !keys.any(|key| key == write.key)
        };
        self.drop_all(gone, why)
    }

    /// Sets aside the messages their machine refuses from now on, for their age, whoever brings
    /// them.
    fn drop_old(&mut self, now: u64) {
        let old = |write: &Write| write.is_message() && write.too_old(now);
        self.drop_all(old, |machine| {
            format!("{machine} did not link to this phone for 30 days.")
        });
    }

    /// Those `goes` names wait no more, for `why`, which says it of a machine: what there is to say
    /// of those with no words to show.
    fn drop_all(
        &mut self,
        goes: impl Fn(&Write) -> bool,
        why: impl Fn(&str) -> String,
    ) -> Vec<String> {
        if !self.kept.writes.iter().any(&goes) {
            return Vec::new();
        }
        let (gone, stay) = std::mem::take(&mut self.kept.writes)
            .into_iter()
            .partition(goes);
        self.kept.writes = stay;
        let mut said = Vec::new();
        let gone: Vec<Write> = gone;
        for write in gone {
            let mut why = why(&write.machine);
            if write.is_message() && write.tried {
                why.push_str(" It may have been read all the same.");
            }
            said.extend(write.not_made(&why));
            self.is_aside(write, why);
        }
        let _ = self.save();
        self.said();
        said
    }

    /// What waits of `document`, in its order.
    fn waiting(&self, document: &str) -> Vec<Write> {
        let writes = self.kept.writes.iter();
        writes
            .filter(|write| write.of == document)
            .cloned()
            .collect()
    }

    /// What waits of `of` did not go as it was written.
    fn waited(&mut self, of: &str) {
        let mut new = false;
        for write in self.kept.writes.iter_mut().filter(|write| write.of == of) {
            new |= !std::mem::replace(&mut write.waited, true);
        }
        if new {
            let _ = self.save();
        }
    }
}

impl Write {
    pub(crate) fn is_message(&self) -> bool {
        MESSAGES.contains(&self.method.as_str())
    }

    /// Its machine has no longer what it is written in.
    fn removed(&self) -> &'static str {
        match self.method.as_str() {
            "agent.send" => "This session is no longer there.",
            "bot.send" => "This bot was removed.",
            _ => "This document was removed.",
        }
    }

    /// Whether its machine refuses it at `now`, thirty days after it was signed.
    fn too_old(&self, now: u64) -> bool {
        let signed = self.request.as_ref();
        let signed = signed.and_then(|request| request["signed"]["at"].as_u64());
        let lasts = flottille_link::CLOSE_LASTS.as_millis() as u64;
        signed.unwrap_or(self.at).saturating_add(lasts) < now
    }

    /// Its parameters for a machine of before that refused it for `why`, a field it does not know,
    /// as from the window: the passages go in the words (`quotes`, #2428), and any message answers
    /// what was in sight (`seen`, #2219).
    fn plainer(&self, why: &str) -> Option<Value> {
        let unknown = |field: &str| {
            self.is_message()
                && self.params.get(field).is_some()
                && why.contains(&format!("unknown field `{field}`"))
        };
        let mut params = self.params.clone();
        if unknown("quotes") {
            quote::in_words(&mut params);
        } else if unknown("seen") {
            params.as_object_mut()?.remove("seen");
        } else {
            return None;
        }
        Some(params)
    }

    /// What is said of one that is not made, for `why`; none when its words are shown.
    fn not_made(&self, why: &str) -> Option<String> {
        let title = &self.title;
        Some(match self.method.as_str() {
            "document.choose" => format!("Your choice in “{title}” is not made. {why}"),
            "document.restore" => format!(
                "Version {} of “{title}” is not put back. {why}",
                self.params["version"]
            ),
            "document.edit" if self.words.trim().is_empty() => {
                format!("The passage you took out of “{title}” is still there. {why}")
            }
            _ => return None,
        })
    }

    /// Whether a copy that `holds` some writes, by the numbers of their requests, reads with it.
    /// `None`: its machine is of before, and says none: what was left with it, `keeper`, is there.
    pub(crate) fn is_in(&self, holds: Option<&[Value]>, keeper: &str) -> bool {
        match (holds, &self.request) {
            (Some(holds), Some(request)) => holds.contains(&request["signed"]["nonce"]),
            (Some(_), None) => false,
            (None, _) => self.left_with.as_deref() == Some(keeper),
        }
    }
}

/// `both` with what waits of it.
pub(crate) fn with(both: merge::Both, writes: &[Write]) -> merge::Both {
    let there: Vec<u64> = both.choices.iter().map(|choice| choice.id).collect();
    let mut both = writes.iter().fold(both, |both, write| {
        both.written(&write.method, &write.params)
    });
    // What they leave to choose is numbered by its machine, once it merged them.
    both.choices.retain(|choice| there.contains(&choice.id));
    both
}

/// What came back of a request.
pub(crate) enum Answer {
    Done(Value),
    Refused {
        gone: bool,
        why: String,
    },
    /// Nothing says whether it was done.
    Nothing,
}

impl State {
    /// The view shows the words no machine took, and the messages that wait.
    pub(crate) fn show_kept(&mut self) {
        self.view.asides(self.corrections.asides());
        self.show_messages();
    }

    /// The words for machines that are no longer the user's are set aside: all of them once this
    /// phone itself is not (`removed`).
    pub(crate) fn corrections_left(&mut self, removed: bool) {
        let said = match removed {
            true => self.corrections.left(&[], |_| {
                "This phone was removed from your hub before it was sent.".to_owned()
            }),
            false => {
                let machines = Inner::runners(self);
                self.corrections.left(&machines, |machine| {
                    format!("{machine} is no longer one of your machines.")
                })
            }
        };
        for said in said {
            self.view.say(said);
        }
        self.show_kept();
    }
}

impl Inner {
    /// What waits of a document.
    pub(crate) fn writes_of(&self, document: &str) -> Vec<Write> {
        self.state().corrections.waiting(document)
    }

    /// Sends what waits, that of each document and of each conversation on its own.
    pub(crate) fn send_corrections(self: &Arc<Self>) {
        let waiting: BTreeSet<(String, String)> = {
            let mut state = self.state();
            state.corrections.drop_old(crate::view::now_millis());
            state.show_kept();
            let writes = state.corrections.kept.writes.iter();
            writes
                .map(|write| (write.key.clone(), write.of.clone()))
                .collect()
        };
        for (key, of) in waiting {
            self.handle.spawn(self.clone().send_to(key, of));
        }
    }

    /// The turn of what is written in `of`, for the machine `key`.
    pub(crate) fn turn(&self, key: &str, of: &str) -> Arc<tokio::sync::Mutex<()>> {
        let turns = &mut self.state().corrections.turns;
        let of = (key.to_owned(), of.to_owned());
        turns.entry(of).or_default().clone()
    }

    /// Sends what waits of `of` to the machine `key`, the first written first, while it answers;
    /// what it cannot be sent now is left with another machine of the user's too.
    async fn send_to(self: Arc<Self>, key: String, of: String) {
        let turn = self.turn(&key, &of);
        let _turn = turn.lock().await;
        let mut wait = AGAIN;
        loop {
            let (write, name) = {
                let state = self.state();
                let mut writes = state.corrections.kept.writes.iter();
                let of = |write: &&Write| write.key == key && write.of == of;
                let Some(write) = writes.find(of).cloned() else {
                    return;
                };
                let mut runners = Inner::runners(&state).into_iter();
                let Some((name, _)) =
                    runners.find(|(_, runner)| crate::mobile::machine_id(runner) == key)
                else {
                    return;
                };
                (write, name)
            };
            if !self.is_linked(&name) {
                self.state().corrections.waited(&of);
                self.leave_with_another(&of, &name).await;
                return;
            }
            match self.send_write(&write, &name).await {
                Answer::Done(answer) => self.settled(write.id, Told::Taken(answer)),
                Answer::Refused { gone, why } => {
                    self.settled(write.id, Told::Refused { gone, why });
                }
                Answer::Nothing if !self.is_linked(&name) => {}
                Answer::Nothing => {
                    self.state().corrections.waited(&of);
                    tokio::time::sleep(wait).await;
                    wait = (wait * 2).min(LONGEST);
                }
            }
        }
    }

    fn settled(&self, write: u64, told: Told) {
        let mut state = self.state();
        if let Some(said) = state.corrections.settle(write, told) {
            state.view.say(said);
        }
        state.show_kept();
        drop(state);
        self.note(Note::Changed);
    }

    /// `write` as `name` answers it; a machine of before is sent a message without what it does not
    /// know.
    async fn send_write(&self, write: &Write, name: &str) -> Answer {
        let mut write = write.clone();
        // Known as sent before it is: the app may be killed on the way.
        if write.is_message() && !write.tried {
            let mut state = self.state();
            let kept = state
                .corrections
                .change(write.id, |write| write.tried = true);
            if kept.is_err() {
                return Answer::Nothing;
            }
        }
        loop {
            let answer = self.send_signed(&write, name).await;
            let plainer = match &answer {
                Answer::Refused { why, .. } => write.plainer(why),
                _ => None,
            };
            let Some(params) = plainer else {
                return answer;
            };
            write.params = params;
            write.request = None;
        }
    }

    /// `write` as `name` answers it. One that was signed before is sent as it was: a machine that
    /// served it knows it, and answers what it did, a refusal too. A machine of before knows it not,
    /// nor does any past its thirty days: signed again. A message is always known, by the delivery
    /// it names.
    async fn send_signed(&self, write: &Write, name: &str) -> Answer {
        let before = write.request.clone().filter(|_| write.machine == name);
        if let Some(request) = &before {
            let answer = self.answer_to(name, request).await;
            if !matches!(&answer, Answer::Refused { why, .. } if why.starts_with(UNREAD)) {
                return answer;
            }
        }
        let answer = match self.sign_write(write, name) {
            Ok(request) => self.answer_to(name, &request).await,
            Err(answer) => return answer,
        };
        let once = ["document.choose", "document.restore"].contains(&write.method.as_str());
        match answer {
            // Sent before, it may have been done: there is nothing to choose, or to put back, any
            // more.
            Answer::Refused { .. } if before.is_some() && once => Answer::Done(Value::Null),
            answer => answer,
        }
    }

    /// `write` signed for the machine `name` and kept so, before it is sent.
    fn sign_write(&self, write: &Write, name: &str) -> Result<Value, Answer> {
        let refused = |why: String| Answer::Refused { gone: false, why };
        let key = self.key().map_err(|_| Answer::Nothing)?;
        let id = self.request_id();
        let now = SystemTime::now();
        let mut params = write.params.clone();
        // It waited: the words before it there stay in a version.
        if write.waited && write.method == "document.edit" {
            params["apart"] = json!(true);
        }
        let request = Request::sign(&key, &id, name, &write.method, &params, now)
            .map_err(|error| refused(error.to_string()))?;
        let request = serde_json::to_value(&request).expect("a request is JSON");
        let message = flottille_link::Message::Client(request.clone());
        let size = serde_json::to_vec(&message)
            .expect("a message is JSON")
            .len();
        if size > flottille_link::FRAME_LIMIT {
            return Err(refused(TOO_BIG.to_owned()));
        }
        let kept = self.state().corrections.change(write.id, |write| {
            write.request = Some(request.clone());
            name.clone_into(&mut write.machine);
        });
        // Not kept, one sent again would not be known: it waits for the disk.
        kept.map(|()| request).map_err(|_| Answer::Nothing)
    }

    /// What `machine` answers to the signed `request`.
    pub(crate) async fn answer_to(&self, machine: &str, request: &Value) -> Answer {
        let Ok(link) = self.link_of(machine) else {
            return Answer::Nothing;
        };
        let message = flottille_link::Message::Client(request.clone());
        let Ok(mut answers) = link.ask(&message).await else {
            return Answer::Nothing;
        };
        match answers.next().await {
            Some(Ok(answer)) => match answer.get("error") {
                None => Answer::Done(answer["result"].clone()),
                Some(error) if error["code"] == flottille_protocol::code::UNAVAILABLE => {
                    Answer::Nothing
                }
                Some(error) => Answer::Refused {
                    gone: error["code"] == flottille_protocol::code::NOT_FOUND,
                    why: error["message"].as_str().unwrap_or("it refused").to_owned(),
                },
            },
            Some(Err(_)) | None => Answer::Nothing,
        }
    }

    /// The machine `name` is off: what waits for it of `of` is left with another machine of the
    /// user's that is linked and takes it, whose daemon keeps it as it keeps what is written there
    /// (`docs/remote.md`, "Machines are one"). It stays here until that machine itself has it. All
    /// that waits of one document, or of one conversation, is left with one machine, in its order:
    /// two would bring the older words last.
    async fn leave_with_another(&self, of: &str, name: &str) {
        let (writes, others) = {
            let state = self.state();
            let runners = Inner::runners(&state).into_iter().map(|(other, _)| other);
            let others: Vec<String> = runners.filter(|other| other != name).collect();
            (state.corrections.waiting(of), others)
        };
        // One whose answer was lost may have it.
        let mut with = writes.iter().find_map(|write| {
            let offered = write.offered.last();
            write.left_with.as_ref().or(offered).cloned()
        });
        for write in writes.iter().filter(|write| write.left_with.is_none()) {
            let request = match &write.request {
                Some(request) if write.machine == name => request.clone(),
                _ => match self.sign_write(write, name) {
                    Ok(request) => request,
                    Err(_) => return,
                },
            };
            let to = match &with {
                Some(with) => std::slice::from_ref(with),
                None => others.as_slice(),
            };
            let mut left = None;
            for other in to {
                if !self.is_linked(other) {
                    continue;
                }
                let kept = self.state().corrections.change(write.id, |write| {
                    if !write.offered.contains(other) {
                        write.offered.push(other.clone());
                    }
                });
                if kept.is_err() {
                    return;
                }
                match self.answer_to(other, &request).await {
                    Answer::Done(answer) if answer["waits"].is_string() => {
                        let mut state = self.state();
                        let keep = |write: &mut Write| write.left_with = Some(other.clone());
                        let _ = state.corrections.change(write.id, keep);
                        state.corrections.said();
                        left = Some(other.clone());
                    }
                    // Linked there: it was carried to its machine.
                    Answer::Done(answer) => {
                        self.settled(write.id, Told::Taken(answer));
                        left = Some(other.clone());
                    }
                    // It may have it, its answer lost: no other is given what follows.
                    Answer::Nothing => return,
                    // One of before, or one that does not have what it is about: the next.
                    Answer::Refused { .. } => {
                        let mut state = self.state();
                        let _ = state.corrections.change(write.id, |write| {
                            write.offered.retain(|offered| offered != other);
                        });
                        continue;
                    }
                }
                break;
            }
            // What follows it waits here with it.
            let Some(left) = left else {
                return;
            };
            with = Some(left);
        }
    }

    /// Keeps what the user wrote with `method` in `of`, not sent yet: what names it.
    pub(crate) fn write_in(
        &self,
        machine: String,
        (of, title): (String, String),
        method: &str,
        params: Value,
        words: String,
        place: Value,
    ) -> Result<u64, MobileError> {
        let mut state = self.state();
        let mut runners = Inner::runners(&state).into_iter();
        let (_, key) = runners.find(|(name, _)| *name == machine).ok_or_else(|| {
            MobileError::new(format!("{machine} is no longer one of your machines"))
        })?;
        let title = match title.is_empty() {
            true => state.view.document_title(&machine, &of),
            false => title,
        };
        // Its page says what becomes of it, until it no longer waits to (`told_of`).
        let kept = state.corrections.keep(Write {
            id: 0,
            key: crate::mobile::machine_id(&key),
            machine,
            of,
            title,
            method: method.to_owned(),
            params,
            words,
            request: None,
            left_with: None,
            offered: Vec::new(),
            tried: false,
            at: crate::view::now_millis(),
            place,
            waited: false,
        })?;
        state.corrections.awaited.insert(kept);
        Ok(kept)
    }

    /// What its machine made of the write `id`; none when it does not answer for now: what comes of
    /// it later is said by the core.
    pub(crate) async fn told_of(&self, id: u64) -> Option<Told> {
        let told = self.wait_for(id).await;
        let mut state = self.state();
        state.corrections.awaited.remove(&id);
        // It may have come since it was looked at.
        let told = told.or_else(|| state.corrections.told.remove(&id));
        state.show_kept();
        drop(state);
        self.note(Note::Changed);
        told
    }

    async fn wait_for(&self, id: u64) -> Option<Told> {
        let mut changed = self.state().corrections.changed.subscribe();
        let until = tokio::time::Instant::now() + SETTLED;
        loop {
            changed.borrow_and_update();
            let machine = {
                let mut state = self.state();
                if let Some(told) = state.corrections.told.remove(&id) {
                    return Some(told);
                }
                // Its words went with its machine.
                let write = state.corrections.write(id)?;
                write.machine.clone()
            };
            if !self.linked_soon(&machine).await || tokio::time::Instant::now() >= until {
                return None;
            }
            tokio::select! {
                _ = changed.changed() => {}
                _ = tokio::time::sleep(Duration::from_secs(1)) => {}
            }
        }
    }

    /// What became of a choice or a version put back: its machine's answer, none while it waits.
    async fn made(&self, id: u64) -> Result<Option<Value>, MobileError> {
        match self.told_of(id).await {
            Some(Told::Taken(answer)) => Ok(Some(answer)),
            Some(Told::Refused { why, .. }) => Err(MobileError::new(why)),
            None => Ok(None),
        }
    }
}

/// What the answer of a correction has to say besides, as the window says it.
fn notices(answer: &Value) -> Vec<String> {
    let mut said = Vec::new();
    if answer["masked"] == true {
        said.push("What looked like a secret was masked: the text keeps the mask.".to_owned());
    }
    if let Some(over) = answer["over"].as_str() {
        said.push(format!(
            "This document is long: with what you both wrote, it {over}."
        ));
    }
    said
}

impl Core {
    /// Changes the words set aside and keeps them, off the thread of whoever asks.
    async fn asides(
        &self,
        change: impl FnOnce(&mut Corrections) + Send + 'static,
    ) -> Result<(), MobileError> {
        let inner = self.inner.clone();
        let kept = crate::documents::away(move || {
            let mut state = inner.state();
            change(&mut state.corrections);
            let kept = state.corrections.save();
            state.show_kept();
            drop(state);
            inner.note(Note::Changed);
            kept
        });
        self.inner.on(async move { kept.await? }).await
    }
}

#[uniffi::export]
impl Core {
    /// The user made `words` of the passage `place` of `from`, the text of the document they read
    /// (`document.edit`): kept on the phone as this returns, then sent to its machine, whatever page
    /// is open.
    pub async fn correct_document(
        &self,
        machine: String,
        document: String,
        title: String,
        from: String,
        place: u32,
        words: String,
    ) -> Result<DocumentCorrection, MobileError> {
        let inner = self.inner.clone();
        self.inner
            .on(async move {
                let (was, typed) = (from.clone(), words.clone());
                // A long text is read whole: off the threads of the links.
                let text =
                    crate::documents::away(move || field::corrected(&was, place as usize, &typed))
                        .await?
                        .ok_or_else(|| MobileError::new("this passage is no longer there"))?;
                let write = match text == merge::normal(&from) {
                    true => 0,
                    false => inner.write_in(
                        machine.clone(),
                        (document.clone(), title),
                        "document.edit",
                        json!({"document": document, "from": from, "text": text}),
                        words,
                        Value::Null,
                    )?,
                };
                let shown = inner.state().view.document_shown(&machine, &document);
                // Looked at before it is sent: once its machine took it, it waits no more.
                let writes = inner.writes_of(&document);
                inner.send_corrections();
                let text = match shown {
                    None => None,
                    Some(shown) => {
                        let page = move || shown.page(&writes);
                        Some(crate::documents::away(page).await?)
                    }
                };
                Ok(DocumentCorrection { write, text })
            })
            .await
    }

    /// The document as it said `from`, the text a passage typed here before the app went is written
    /// in: its field opens there again, whatever the document says since.
    pub async fn document_typed_in(
        &self,
        machine: String,
        document: String,
        from: String,
    ) -> Result<DocumentText, MobileError> {
        let shown = self.inner.state().view.document_shown(&machine, &document);
        let mut shown = shown.ok_or_else(|| MobileError::new("this document is not read yet"))?;
        shown.read.shown["text"] = json!(from);
        shown.read.shown["choices"] = json!([]);
        self.inner
            .on(crate::documents::away(move || shown.page(&[])))
            .await
    }

    /// What became of the correction `write`, once its machine answered, or as soon as it is known
    /// not to for now.
    pub async fn correction_settled(&self, write: u64) -> Result<DocumentSettled, MobileError> {
        let inner = self.inner.clone();
        self.inner
            .on(async move {
                Ok(match inner.told_of(write).await {
                    Some(Told::Taken(answer)) => DocumentSettled::Saved {
                        notices: notices(&answer),
                    },
                    Some(Told::Refused { .. }) => DocumentSettled::Aside,
                    None if inner.state().corrections.write(write).is_none() => {
                        DocumentSettled::Aside
                    }
                    None => DocumentSettled::Waits,
                })
            })
            .await
    }

    /// Takes the other words of a passage both wrote, or keeps the user's (`document.choose`):
    /// whether its machine did it, else it waits for it.
    pub async fn choose_passage(
        &self,
        machine: String,
        document: String,
        choice: u64,
        take: bool,
    ) -> Result<bool, MobileError> {
        let inner = self.inner.clone();
        self.inner
            .on(async move {
                let params = json!({"document": document, "choice": choice, "take": take});
                let of = (document, String::new());
                let (none, method) = (String::new(), "document.choose");
                let write = inner.write_in(machine, of, method, params, none, Value::Null)?;
                inner.send_corrections();
                Ok(inner.made(write).await?.is_some())
            })
            .await
    }

    /// Puts the version `number` of a document back (`document.restore`): the number of the new
    /// one, 0 when its machine does not say it; none while it waits for that machine.
    pub async fn restore_document(
        &self,
        machine: String,
        document: String,
        number: u64,
    ) -> Result<Option<u64>, MobileError> {
        let inner = self.inner.clone();
        self.inner
            .on(async move {
                let params = json!({"document": document, "version": number});
                let of = (document, String::new());
                let (none, method) = (String::new(), "document.restore");
                let write = inner.write_in(machine, of, method, params, none, Value::Null)?;
                inner.send_corrections();
                let made = inner.made(write).await?;
                Ok(made.map(|made| {
                    let number = made["document"]["version"]["number"].as_u64();
                    number.unwrap_or_default()
                }))
            })
            .await
    }

    /// Words of a document typed on this phone and not `Done` that nothing takes any more, for
    /// `why`: shown as those no machine took are.
    pub async fn set_words_aside(
        &self,
        title: String,
        words: String,
        why: String,
    ) -> Result<(), MobileError> {
        self.asides(move |all| {
            let id = all.number();
            all.set_aside(id, title, words, why, false);
        })
        .await
    }

    /// The user let the words `aside` go.
    pub async fn let_aside_go(&self, aside: u64) -> Result<(), MobileError> {
        self.asides(move |all| all.kept.asides.retain(|one| one.id != aside))
            .await
    }
}

//! What the user writes, until its machine has it: in a document (`docs/documents.md`, "On the
//! phone"), a passage corrected, one both wrote chosen, a version put back; and to a session or a
//! bot, a message ([`crate::messages`]). Each is in a file of the
//! core's own folder before anything is sent, so that an app killed loses nothing, and goes there
//! signed once: its machine knows a request it served already, whether this phone sends it again or
//! another machine of the user's, which was given it while that one was off, brings it. Words that no machine takes are said, and shown until the user let them go.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use flottille_link::{LinkError, PublicKey, Request};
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
/// The pictures and files of a message, in a file each message's: this, and its number.
const ATTACHED: &str = "message-";
/// The waits between two tries on a machine that is linked and does not answer.
const AGAIN: Duration = Duration::from_secs(2);
const LONGEST: Duration = Duration::from_secs(30);
/// The longest for a message whose pictures and files go whole at each try.
const LONGEST_ATTACHED: Duration = Duration::from_secs(600);
/// How long the page waits to say what became of what was written in a document.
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
    /// The message may have been read all the same: another machine had it, or its answer was lost.
    #[serde(default)]
    pub unsure: bool,
}

/// A machine that was given a message to keep, whatever it answered but no: it may bring it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Offered {
    /// Its key: the name may be another's tomorrow, and `name` is what it was called.
    pub key: String,
    pub name: String,
    /// The number of the request it was given.
    pub nonce: Value,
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
    /// The machine that keeps it too while its own is off, by its key.
    #[serde(default)]
    pub left_with: Option<String>,
    #[serde(default)]
    pub offered: Vec<Offered>,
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
    /// Its pictures and files are in a file of their own ([`Corrections::attached`]): how many of
    /// the ones, the names of the others.
    #[serde(default)]
    pub attached: bool,
    #[serde(default)]
    pub pictures: u32,
    #[serde(default)]
    pub files: Vec<String>,
    /// Why it is not sent any more: said once the machines that were given it gave it back, or did
    /// not.
    #[serde(default)]
    ending: Option<String>,
    /// Why its machine, which answers, does not take it for now.
    #[serde(skip)]
    pub why: Option<String>,
    /// It said that it cannot now: it does not have it, and what is written after a message goes.
    #[serde(skip)]
    not_now: bool,
    /// When it is tried again, and how long that is after the last try.
    #[serde(skip)]
    again: Option<Instant>,
    #[serde(skip)]
    pause: Duration,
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

/// What is written in one document or one conversation, for one machine (its key): it goes one at a
/// time, in its order.
type Lane = (String, String);

/// The turn of a [`Lane`], and what wakes it as it waits to try again.
#[derive(Default)]
pub(crate) struct Turn {
    pub taken: tokio::sync::Mutex<()>,
    pub wake: tokio::sync::Notify,
}

/// What there is to do next of a [`Lane`].
enum Next {
    /// To look at it again: one was sent, or put off.
    More,
    /// Nothing before this long.
    Again(Duration),
    Over,
}

/// The corrections as the core holds them.
pub(crate) struct Corrections {
    file: PathBuf,
    kept: Kept,
    told: BTreeMap<u64, Told>,
    /// The writes whose outcome a page waits to say itself.
    awaited: HashSet<u64>,
    turns: HashMap<Lane, Arc<Turn>>,
    /// Those being sent, and whether there may be more to send since.
    sending: HashMap<Lane, bool>,
    /// The machines whose clock refused what this phone signed, by key, until one of them takes it.
    clocks: HashSet<String>,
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
        // What was written beside and is no message's any more, the app killed in between.
        let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
        for file in files.map(|file| file.path()) {
            let name = file.file_name().and_then(|name| name.to_str());
            let id = name.and_then(|name| name.strip_prefix(ATTACHED)?.strip_suffix(".json"));
            let id = id.and_then(|id| id.parse::<u64>().ok());
            if id.is_some_and(|id| kept.writes.iter().all(|write| write.id != id)) {
                let _ = std::fs::remove_file(file);
            }
        }
        let corrections = Corrections {
            file,
            kept,
            told: BTreeMap::new(),
            awaited: HashSet::new(),
            turns: HashMap::new(),
            sending: HashMap::new(),
            clocks: HashSet::new(),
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

    /// Keeps `write` before anything is sent of it, with the pictures and files `attached` to it.
    fn keep(&mut self, mut write: Write, attached: Value) -> Result<u64, MobileError> {
        write.id = self.number();
        let id = write.id;
        if !attached.is_null() {
            write.attached = true;
            write.pictures = attached["images"].as_array().map_or(0, Vec::len) as u32;
            let files = attached["files"].as_array().into_iter().flatten();
            let names = files.filter_map(|file| file["name"].as_str());
            write.files = names.map(str::to_owned).collect();
            write_private(&self.attached_file(id), attached.to_string().as_bytes()).map_err(
                |error| MobileError::new(format!("it cannot be kept on this phone: {error}")),
            )?;
        }
        self.kept.writes.push(write);
        if let Err(error) = self.save() {
            let write = self.kept.writes.pop();
            write.iter().for_each(|write| self.detach(write));
            return Err(error);
        }
        Ok(id)
    }

    fn attached_file(&self, id: u64) -> PathBuf {
        self.file.with_file_name(format!("{ATTACHED}{id}.json"))
    }

    /// The pictures and files of `write`, as its parameters hold them; null for none.
    pub(crate) fn attached(&self, write: &Write) -> Value {
        if !write.attached {
            return Value::Null;
        }
        let read = std::fs::read(self.attached_file(write.id));
        let read = read.ok().and_then(|it| serde_json::from_slice(&it).ok());
        read.unwrap_or_default()
    }

    /// `write` is kept no more: nor is what was attached to it.
    fn detach(&self, write: &Write) {
        if write.attached {
            let _ = std::fs::remove_file(self.attached_file(write.id));
        }
    }

    /// The parameters of `write`, whole.
    fn params(&self, write: &Write) -> Value {
        let mut params = write.params.clone();
        if let Value::Object(attached) = self.attached(write)
            && let Some(params) = params.as_object_mut()
        {
            params.extend(attached);
        }
        params
    }

    /// The request of `write` as it was signed: its parameters are kept once, beside it.
    fn request(&self, write: &Write) -> Option<Value> {
        let mut request = write.request.clone()?;
        if write.attached {
            request["signed"]["params"] = self.params(write).to_string().into();
        }
        Some(request)
    }

    /// Whether `lane` is to be sent by whoever asks: it is not being sent already.
    fn starts(&mut self, lane: &Lane) -> bool {
        match self.sending.get_mut(lane) {
            Some(again) => {
                *again = true;
                false
            }
            None => self.sending.insert(lane.clone(), false).is_none(),
        }
    }

    /// Whether nothing is to be sent of `lane` since it was looked at last.
    fn ends(&mut self, lane: &Lane) -> bool {
        match self.sending.get_mut(lane) {
            Some(again) if *again => {
                *again = false;
                false
            }
            _ => {
                self.sending.remove(lane);
                true
            }
        }
    }

    /// What is written with `write` and goes before it, the first.
    pub(crate) fn before(&self, write: &Write) -> Option<&Write> {
        let writes = self.kept.writes.iter();
        writes
            .take_while(|before| before.id != write.id)
            .find(|before| before.key == write.key && before.of == write.of && !before.is_passed())
    }

    /// The one of `lane` to send now; else how long until there is one, none when nothing waits.
    fn next(&self, lane: &Lane) -> Result<Write, Option<Duration>> {
        let mut soonest: Option<Duration> = None;
        let writes = self.kept.writes.iter();
        for write in writes.filter(|write| write.key == lane.0 && write.of == lane.1) {
            let left = write
                .again
                .map(|again| again.duration_since(Instant::now()));
            let Some(left) = left.filter(|left| !left.is_zero()) else {
                return Ok(write.clone());
            };
            soonest = Some(soonest.map_or(left, |soonest| soonest.min(left)));
            if !write.is_passed() {
                break;
            }
        }
        Err(soonest)
    }

    /// What waits for the machine `key` is tried at once, and as if it had not been.
    fn anew(&mut self, key: &str) {
        for write in self.kept.writes.iter_mut().filter(|write| write.key == key) {
            write.again = None;
            write.pause = Duration::ZERO;
        }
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

    /// `write` waits no more: its words are shown to the user with `why`; `unsure`, it may have been
    /// read.
    fn is_aside(&mut self, mut write: Write, mut why: String, unsure: bool) {
        let message = write.is_message();
        if message && unsure {
            why.push_str(" It may have been read all the same.");
        }
        if write.attached {
            why.push_str(" Its pictures and files are not kept.");
            if write.words.trim().is_empty() {
                write.words = "(no words)".to_owned();
            }
        }
        self.detach(&write);
        self.set_aside(DocumentAside {
            id: write.id,
            title: write.title,
            why,
            words: write.words,
            message,
            unsure: message && unsure,
        });
    }

    fn set_aside(&mut self, aside: DocumentAside) {
        if !aside.words.trim().is_empty() {
            self.kept.asides.push(aside);
        }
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
        self.detach(&write);
        Ok(Some(write))
    }

    /// The messages that wait, the first written first: not one whose page still waits to say what
    /// becomes of it.
    pub(crate) fn messages(&self) -> impl Iterator<Item = &Write> {
        let writes = self.kept.writes.iter();
        writes.filter(|write| {
            write.is_message() && write.ending.is_none() && !self.awaited.contains(&write.id)
        })
    }

    /// The write `id` waits no more: what there is to say of it, when no page waits to. `unsure`: a
    /// message refused, which may have been read all the same.
    fn settle(&mut self, id: u64, told: Told, unsure: bool) -> Option<String> {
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
            match awaited && write.is_message() && !unsure {
                true => self.detach(&write),
                false => {
                    let message = write.is_message();
                    self.is_aside(write, why, unsure);
                    if message {
                        let _ = self.save();
                        self.said();
                        return said;
                    }
                }
            }
        } else {
            self.detach(&write);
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
        self.drop_all(machines.is_empty(), gone, why)
    }

    /// Sets aside the messages their machine refuses from now on, for their age, whoever brings
    /// them.
    fn drop_old(&mut self, now: u64) {
        let old =
            |write: &Write| write.is_message() && write.ending.is_none() && write.too_old(now);
        self.drop_all(false, old, |machine| {
            format!("{machine} did not link to this phone for 30 days.")
        });
    }

    /// Those `goes` names wait no more, for `why`, which says it of a machine: what there is to say
    /// of those with no words to show. `now`: nobody can be asked for them.
    fn drop_all(
        &mut self,
        now: bool,
        goes: impl Fn(&Write) -> bool,
        why: impl Fn(&str) -> String,
    ) -> Vec<String> {
        if !self.kept.writes.iter().any(&goes) {
            return Vec::new();
        }
        let mut said = Vec::new();
        for mut write in std::mem::take(&mut self.kept.writes) {
            if !goes(&write) {
                self.kept.writes.push(write);
                continue;
            }
            let why = why(&write.machine);
            // Those that were given it are asked for it first ([`Inner::end`]).
            if write.is_message() && !write.offered.is_empty() && !now {
                write.ending.get_or_insert(why);
                self.kept.writes.push(write);
                continue;
            }
            said.extend(write.not_made(&why));
            let unsure = write.tried || !write.offered.is_empty();
            self.is_aside(write, why, unsure);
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

    /// The message `id` alone did not go as it was written: what follows it goes.
    fn waited_alone(&mut self, id: u64) {
        let _ = self.change(id, |write| write.waited = true);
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

    /// Whether what is written after it goes before it.
    fn is_passed(&self) -> bool {
        self.ending.is_some() || self.is_message() && self.not_now
    }

    /// Its machine did not take it, for `why`: it is tried again later, and later each time while
    /// the answer is the same.
    fn put_off(&mut self, why: Option<String>, not_now: bool) {
        let least = if not_now { LONGEST } else { AGAIN };
        let most = match self.attached {
            true => LONGEST_ATTACHED,
            false => LONGEST,
        };
        self.pause = match self.why == why && self.not_now == not_now {
            true => (self.pause * 2).clamp(least, most),
            false => least,
        };
        self.again = Some(Instant::now() + self.pause);
        self.why = why;
        self.not_now = not_now;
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
    /// It cannot do it now, for this reason: it did not.
    NotNow(String),
    /// It did not look at the request, dated by a clock that is not its own.
    Unread(String),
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
        for lane in waiting {
            if self.state().corrections.starts(&lane) {
                self.handle.spawn(self.clone().send_all(lane));
            } else {
                // One may go past what waits to be tried again.
                self.turn(&lane.0, &lane.1).wake.notify_waiters();
            }
        }
    }

    pub(crate) fn turn(&self, key: &str, of: &str) -> Arc<Turn> {
        let turns = &mut self.state().corrections.turns;
        turns
            .entry((key.to_owned(), of.to_owned()))
            .or_default()
            .clone()
    }

    /// The link of the machine of key `key` is made, or is gone, or its clock agrees again: what
    /// waits to try again tries.
    pub(crate) fn wake(&self, key: &str) {
        let state = &mut *self.state();
        state.corrections.anew(key);
        for ((of, _), turn) in &state.corrections.turns {
            if of == key {
                turn.wake.notify_waiters();
            }
        }
    }

    /// What the machine `name` answered: whether its clock takes what this phone signs again.
    pub(crate) fn looked_at(&self, name: &str, answer: &Value) {
        let why = answer["error"]["message"].as_str().unwrap_or_default();
        if !why.starts_with(UNREAD) {
            self.clock_agrees(name);
        }
    }

    fn clock_agrees(&self, name: &str) {
        if self.state().corrections.clocks.is_empty() {
            return;
        }
        if let Some(key) = self.key_of(name)
            && self.state().corrections.clocks.remove(&key)
        {
            self.wake(&key);
        }
    }

    /// Sends what waits of `lane`, the first written first, while its machine is linked. Between two
    /// tries nothing holds its turn, so that the user may take one back.
    async fn send_all(self: Arc<Self>, lane: Lane) {
        let turn = self.turn(&lane.0, &lane.1);
        loop {
            // From before it is looked at: what is written meanwhile is not missed.
            let mut woken = std::pin::pin!(turn.wake.notified());
            woken.as_mut().enable();
            let next = {
                let _taken = turn.taken.lock().await;
                self.send_next(&lane).await
            };
            match next {
                Next::More => {}
                Next::Again(after) => {
                    tokio::select! {
                        _ = tokio::time::sleep(after) => {}
                        _ = woken => {}
                    }
                }
                Next::Over => {
                    if self.state().corrections.ends(&lane) {
                        return;
                    }
                }
            }
        }
    }

    /// Sends the first of what waits of `lane` that is not put off; what cannot be sent now is left
    /// with another machine of the user's too.
    async fn send_next(&self, lane: &Lane) -> Next {
        let (key, of) = lane;
        let (next, name) = {
            let state = self.state();
            (state.corrections.next(lane), Inner::named(&state, key))
        };
        if let Ok(write) = &next
            && let Some(why) = &write.ending
        {
            self.end(write, why).await;
            return Next::More;
        }
        let ending = {
            let state = self.state();
            let mut writes = state.corrections.kept.writes.iter();
            writes.any(|write| write.key == *key && write.of == *of && write.ending.is_some())
        };
        let linked = name.filter(|name| {
            let linked = self.is_linked(name);
            if !linked {
                self.state().corrections.waited(of);
            }
            linked
        });
        let Some(name) = linked else {
            let name = Inner::named(&self.state(), key);
            if let Some(name) = name {
                self.leave_with_another(of, key, &name).await;
            }
            // Those that end are still to end.
            return match next {
                Err(Some(after)) if ending => Next::Again(after),
                _ => Next::Over,
            };
        };
        let write = match next {
            Ok(write) => write,
            Err(Some(after)) => return Next::Again(after),
            Err(None) => return Next::Over,
        };
        let message = write.is_message();
        let awaited = || self.state().corrections.awaited.contains(&write.id);
        // Whether its machine may have it is known again as it was, once it answers that it does not.
        let held = |why: Option<String>, not_now: bool, tried: Option<bool>| {
            let mut state = self.state();
            let _ = state.corrections.change(write.id, |write| {
                write.put_off(why, not_now);
                write.tried = tried.unwrap_or(write.tried);
            });
            match not_now {
                true => state.corrections.waited_alone(write.id),
                false => state.corrections.waited(of),
            }
            state.corrections.said();
            state.show_kept();
            drop(state);
            self.note(Note::Changed);
        };
        match self.send_write(&write, &name).await {
            Answer::Done(answer) => self.settled(write.id, Told::Taken(answer), false),
            Answer::Refused { gone, why } => self.refused(&write, gone, why).await,
            // Its page says it at once, as it says a refusal, and its words are back there.
            Answer::NotNow(why) if message && awaited() => self.refused(&write, false, why).await,
            Answer::NotNow(why) if message => {
                // Stopping as it served it, that machine may have done it.
                let done = why.contains("stopping");
                held(
                    Some(format!("{name}: {why}")),
                    !done,
                    (!done).then_some(false),
                );
            }
            Answer::Unread(why) => {
                self.state().corrections.clocks.insert(key.clone());
                held(Some(clock_said(&name, &why)), false, Some(write.tried));
            }
            // Its link gone with the answer, it is left with another at once.
            Answer::NotNow(_) | Answer::Nothing => held(None, false, None),
        }
        Next::More
    }

    /// `write` is refused by its machine. Another that was given it is asked for it back first: it
    /// may have brought it before what it is written to went.
    async fn refused(&self, write: &Write, gone: bool, why: String) {
        let back = match write.offered.is_empty() {
            true => true,
            false => matches!(self.reclaim(write.id, true).await, Ok(None)),
        };
        let unsure = write.is_message() && (write.tried || !back);
        self.settled(write.id, Told::Refused { gone, why }, unsure);
    }

    /// The message `write` is not sent any more, for `why`.
    async fn end(&self, write: &Write, why: &str) {
        let back = matches!(self.reclaim(write.id, true).await, Ok(None));
        let mut state = self.state();
        if let Ok(Some(write)) = state.corrections.take_out(write.id) {
            state.corrections.is_aside(write, why.to_owned(), !back);
            let _ = state.corrections.save();
            state.corrections.said();
        } else {
            // The phone cannot write that it is no more: tried again as any is.
            let _ = state
                .corrections
                .change(write.id, |write| write.put_off(None, false));
        }
        state.show_kept();
        drop(state);
        self.note(Note::Changed);
    }

    fn settled(&self, write: u64, told: Told, unsure: bool) {
        let mut state = self.state();
        if let Some(said) = state.corrections.settle(write, told, unsure) {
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
            if let Err(why) = kept {
                return Answer::NotNow(why.to_string());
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
            let _ = self.state().corrections.change(write.id, |kept| {
                kept.params = write.params.clone();
                kept.request = None;
            });
        }
    }

    /// `write` as `name` answers it. One that was signed before is sent as it was: a machine that
    /// served it knows it, and answers what it did, a refusal too. A machine of before knows it not,
    /// nor does any past its thirty days: signed again. A message is always known, by the delivery
    /// it names.
    async fn send_signed(&self, write: &Write, name: &str) -> Answer {
        let before = match write.machine == name {
            true => self.state().corrections.request(write),
            false => None,
        };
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
            Answer::Refused { why, .. } if why.starts_with(UNREAD) => Answer::Unread(why),
            Answer::Refused { .. } if before.is_some() && once => Answer::Done(Value::Null),
            answer => answer,
        }
    }

    /// `write` signed for the machine `name` and kept so, before it is sent.
    fn sign_write(&self, write: &Write, name: &str) -> Result<Value, Answer> {
        let refused = |why: String| Answer::Refused { gone: false, why };
        let key = self.key().map_err(|why| Answer::NotNow(why.to_string()))?;
        let id = self.request_id();
        let now = SystemTime::now();
        let mut params = self.state().corrections.params(write);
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
            let mut light = request.clone();
            if write.attached {
                light["signed"]["params"] = Value::Null;
            }
            write.request = Some(light);
            name.clone_into(&mut write.machine);
        });
        // Not kept, one sent again would not be known: it waits for the disk.
        kept.map(|()| request)
            .map_err(|why| Answer::NotNow(why.to_string()))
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
        let answer = answers.next().await;
        if let Some(Ok(answer)) = &answer {
            self.looked_at(machine, answer);
        }
        match answer {
            Some(Ok(answer)) => match answer.get("error") {
                None => Answer::Done(answer["result"].clone()),
                Some(error) if error["code"] == flottille_protocol::code::UNAVAILABLE => {
                    let why = error["message"].as_str().unwrap_or("it cannot now");
                    Answer::NotNow(why.to_owned())
                }
                Some(error) => Answer::Refused {
                    gone: error["code"] == flottille_protocol::code::NOT_FOUND,
                    why: error["message"].as_str().unwrap_or("it refused").to_owned(),
                },
            },
            Some(Err(LinkError::Declined { reason, .. })) => Answer::NotNow(reason),
            Some(Err(_)) | None => Answer::Nothing,
        }
    }

    /// The machine `name` is off: what waits for it of `of` is left with another machine of the
    /// user's that is linked and takes it, whose daemon keeps it as it keeps what is written there
    /// (`docs/remote.md`, "Machines are one"). It stays here until that machine itself has it. All
    /// that waits of one document, or of one conversation, is left with one machine, in its order:
    /// two would bring the older words last.
    async fn leave_with_another(&self, of: &str, key: &str, name: &str) {
        let (writes, others) = {
            let state = self.state();
            let runners = Inner::runners(&state).into_iter();
            let runners = runners.map(|(name, key)| (name, crate::mobile::machine_id(&key)));
            let others: Vec<(String, String)> = runners.filter(|(_, other)| other != key).collect();
            (state.corrections.waiting(of), others)
        };
        // One whose answer was lost may have it.
        let mut with = writes.iter().find_map(|write| {
            let offered = write.offered.iter().map(|offered| &offered.key).next_back();
            let with = write.left_with.as_ref().or(offered);
            others.iter().find(|(_, other)| Some(other) == with)
        });
        let waits = |write: &&Write| write.left_with.is_none() && write.ending.is_none();
        for write in writes.iter().filter(waits) {
            let signed = match write.machine == name {
                true => self.state().corrections.request(write),
                false => None,
            };
            let request = match signed {
                Some(request) => request,
                None => match self.sign_write(write, name) {
                    Ok(request) => request,
                    Err(_) => return,
                },
            };
            let to = match with {
                Some(with) => std::slice::from_ref(with),
                None => others.as_slice(),
            };
            let mut left = None;
            for other in to {
                if !self.is_linked(&other.0) {
                    continue;
                }
                let offered = Offered {
                    key: other.1.clone(),
                    name: other.0.clone(),
                    nonce: request["signed"]["nonce"].clone(),
                };
                // Its answer lost then, it may have sent it on.
                let before = write.offered.iter().any(|one| one.key == offered.key);
                let kept = self.state().corrections.change(write.id, |write| {
                    if !write.offered.contains(&offered) {
                        write.offered.push(offered.clone());
                    }
                });
                if kept.is_err() {
                    return;
                }
                match self.answer_to(&other.0, &request).await {
                    Answer::Done(answer) if answer["waits"].is_string() => {
                        let mut state = self.state();
                        let keep = |write: &mut Write| write.left_with = Some(other.1.clone());
                        let _ = state.corrections.change(write.id, keep);
                        state.corrections.said();
                        left = Some(other);
                    }
                    // Linked there: it was carried to its machine.
                    Answer::Done(answer) => {
                        self.settled(write.id, Told::Taken(answer), false);
                        left = Some(other);
                    }
                    // It may have it, its answer lost: no other is given what follows.
                    Answer::Nothing => return,
                    // It refuses for its machine what it may have brought it: it is asked what became
                    // of it before anything is said.
                    Answer::Refused { why, .. } | Answer::NotNow(why) | Answer::Unread(why)
                        if before && !is_its_own(&why) =>
                    {
                        return;
                    }
                    // One of before, one that does not have what it is about, or that can keep no
                    // more: it does not have it. The next.
                    Answer::Refused { .. } | Answer::NotNow(_) | Answer::Unread(_) => {
                        let mut state = self.state();
                        let _ = state.corrections.change(write.id, |write| {
                            write.offered.retain(|one| one.key != offered.key);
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
        (place, attached): (Value, Value),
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
        let write = Write {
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
            attached: false,
            pictures: 0,
            files: Vec::new(),
            ending: None,
            why: None,
            not_now: false,
            again: None,
            pause: Duration::ZERO,
            waited: false,
        };
        let kept = state.corrections.keep(write, attached)?;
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
            let (machine, message) = {
                let mut state = self.state();
                if let Some(told) = state.corrections.told.remove(&id) {
                    return Some(told);
                }
                // Its words went with its machine.
                let write = state.corrections.write(id)?;
                // It waits, or what goes before it does: its page says why.
                let before = state.corrections.before(write);
                if write.is_message()
                    && (write.waited || before.is_some_and(|before| before.why.is_some()))
                {
                    return None;
                }
                (write.machine.clone(), write.is_message())
            };
            // A message its machine is long to answer (a command) is on its way for as long.
            let late = !message && tokio::time::Instant::now() >= until;
            if late || !self.linked_soon(&machine).await {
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

/// Whether a machine that was given what is for another refuses it, for `why`, itself: it is one of
/// before, which keeps nothing, or it gave it back.
fn is_its_own(why: &str) -> bool {
    let not_for_it = why.starts_with(UNREAD) && why.contains(" is for ");
    not_for_it || why.contains("it was taken back")
}

/// Why the machine `name` does not look at what this phone signs, `why` as it says it.
fn clock_said(name: &str, why: &str) -> String {
    match why.strip_prefix(UNREAD).unwrap_or(why) {
        why if why.contains("five minutes") => {
            format!("the clocks of {name} and of this phone do not agree")
        }
        why if why.contains("before this machine started") => {
            format!("{name} just started, and its clock is ahead of this phone's")
        }
        why => format!("{name} does not take it yet: it {why}"),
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
                        Default::default(),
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
                let write =
                    inner.write_in(machine, of, method, params, none, Default::default())?;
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
                let write =
                    inner.write_in(machine, of, method, params, none, Default::default())?;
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
            all.set_aside(DocumentAside {
                id,
                title,
                why,
                words,
                message: false,
                unsure: false,
            });
        })
        .await
    }

    /// The user let the words `aside` go.
    pub async fn let_aside_go(&self, aside: u64) -> Result<(), MobileError> {
        self.asides(move |all| all.kept.asides.retain(|one| one.id != aside))
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_with_pictures_is_tried_later_each_time_up_to_ten_minutes() {
        let kept = json!({"id": 1, "key": "aa", "machine": "server", "document": "agent:a1",
            "title": "Fix the login", "method": "agent.send", "params": {}, "words": ""});
        let mut write: Write = serde_json::from_value(kept).unwrap();
        let waits = |write: &mut Write, why: &str, not_now| {
            write.put_off(Some(why.to_owned()), not_now);
            write.pause.as_secs()
        };
        let clocks = "the clocks do not agree";
        let light: Vec<u64> = (0..6).map(|_| waits(&mut write, clocks, false)).collect();
        assert_eq!(light, [2, 4, 8, 16, 30, 30]);
        write.attached = true;
        let whole: Vec<u64> = (0..6).map(|_| waits(&mut write, clocks, false)).collect();
        assert_eq!(whole, [60, 120, 240, 480, 600, 600]);
        // Its answer changed: it starts again.
        assert_eq!(waits(&mut write, "app has 8 agents already", true), 30);
        assert_eq!(waits(&mut write, "app has 8 agents already", true), 60);
        assert_eq!(waits(&mut write, clocks, false), 2);
    }
}

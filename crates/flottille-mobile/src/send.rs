//! A document sent to a ticket or a pull request from the phone (`docs/documents.md`, "On the
//! phone"), as the window does it: the project is chosen first when the document has none, then the
//! item among those its machine read (`items.list`), then the exact text that goes, as that machine
//! answers it (`items.comment`), is confirmed. The core holds the whole of it, so that a screen made
//! again, or an app put aside, changes nothing of what is on its way. It is asked once: an answer
//! that did not come is said, and nothing is sent again by itself.

use std::cmp::Reverse;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use flottille_link::LinkError;
use flottille_protocol::document::capital;
use flottille_protocol::document_send as words;
use serde_json::{Value, json};
use tokio::sync::watch;

use crate::fuzzy;
use crate::keys::write_private;
use crate::mobile::{Core, Inner};
use crate::search::{FoundPiece, pieces};

/// The items a comment is being posted to: those an app that was killed never knew the end of.
const FILE: &str = "sending.json";

/// What the sheet asks now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, uniffi::Enum)]
pub enum SendStep {
    #[default]
    Closed,
    /// Which project: a bot's document has none.
    Project,
    /// Which ticket or pull request.
    Item,
    /// To confirm the exact text.
    Text,
}

/// What the button of the last step does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum SendAct {
    Send,
    /// Opens the item, to look whether the comment is there.
    Open,
    /// Hands the document to the phone's own sheet: it is too long for a comment.
    Share,
    /// Asks for the exact text again.
    Again,
}

/// What became of a comment, said once.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SendSaid {
    pub words: String,
    pub failed: bool,
}

/// The sheet as it is drawn.
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct SendView {
    /// Moves with each change.
    pub turn: u64,
    /// The number of this opening of the sheet, and the project looked in: what is typed is of both.
    pub opened: u64,
    pub place: String,
    pub step: SendStep,
    pub heading: String,
    /// The items, or the exact text, are being read.
    pub reading: bool,
    /// Why they could not be, why the text cannot go, or did not.
    pub problem: Option<String>,
    /// What goes and who sees it.
    pub sentence: String,
    /// The exact text that goes.
    pub text: Option<String>,
    pub act: Option<SendAct>,
    pub act_said: String,
    /// Whether that button does something now.
    pub ready: bool,
    pub cancel: String,
    /// Where the item is on the web.
    pub url: Option<String>,
    /// The document itself, for [`SendAct::Share`].
    pub title: String,
    pub document: String,
    /// What is to be said over the page, until `Core::send_heard`.
    pub said: Option<SendSaid>,
}

/// A project, a ticket or a pull request found.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SendRow {
    pub key: String,
    /// The heading it is under.
    pub group: String,
    /// `project`, `ticket` or `pull`.
    pub kind: String,
    pub title: Vec<FoundPiece>,
    pub line: String,
}

/// What is found of what is typed, and what is said when nothing is.
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct SendFound {
    pub rows: Vec<SendRow>,
    pub nothing: String,
}

/// A project whose tickets and pull requests are looked in, by its name on the machine asked.
#[derive(Clone, Debug, PartialEq)]
struct At {
    project: String,
    machine: String,
}

impl At {
    fn key(&self) -> String {
        format!("project-{}-{}", self.machine, self.project)
    }
}

/// A ticket or a pull request, as `items.list` gives it.
#[derive(Clone, Debug)]
struct Item {
    kind: String,
    repository: String,
    key: String,
    title: String,
    state: String,
    /// A Jira work item's own status, said in its place.
    status: Option<String>,
    url: Option<String>,
}

impl Item {
    fn of(value: &Value) -> Item {
        let text = |key: &str| value[key].as_str().unwrap_or_default().to_owned();
        Item {
            kind: text("kind"),
            repository: text("repository"),
            key: text("key"),
            title: text("title"),
            state: text("state"),
            status: value["details"]["status"].as_str().map(str::to_owned),
            url: value["url"].as_str().map(str::to_owned),
        }
    }

    fn id(&self) -> String {
        format!("{}-{}-{}", self.kind, self.repository, self.key)
    }

    /// `#12`, or a Jira key as it is.
    fn label(&self) -> String {
        match self.key.bytes().all(|b| b.is_ascii_digit()) {
            true => format!("#{}", self.key),
            false => self.key.clone(),
        }
    }

    fn closed(&self) -> bool {
        matches!(self.state.as_str(), "merged" | "closed")
    }
}

/// The text that goes, as its machine answered it.
struct Exact {
    text: String,
    /// It cannot go as it is, and whether that is for its length.
    held: bool,
    long: bool,
}

/// The comment being confirmed.
struct Draft {
    item: Item,
    exact: Option<Exact>,
    problem: Option<String>,
    sending: bool,
    /// Nobody knows whether it went: it is looked at, never sent again from here.
    unknown: bool,
}

/// The sheet, open on one document.
struct Open {
    number: u64,
    title: String,
    version: u64,
    text: String,
    /// The projects to choose from; one alone is not asked about.
    projects: Vec<At>,
    at: Option<At>,
    items: Option<Result<Vec<Item>, String>>,
    draft: Option<Draft>,
    /// The number of the answer waited for: any other is of what is no longer shown.
    asked: u64,
}

/// What is asked of a machine, and the number its answer is taken by.
struct Ask {
    number: u64,
    machine: String,
    method: &'static str,
    params: Value,
}

#[derive(Default)]
struct Held {
    open: Option<Open>,
    /// The last number given, to an opening or to an answer waited for.
    numbered: u64,
    /// The comments on their way: where each goes and what it says, and its item.
    going: Vec<(String, Value, String)>,
    said: Vec<SendSaid>,
}

/// The documents being sent, as the core holds them.
pub(crate) struct Sending {
    file: PathBuf,
    held: Mutex<Held>,
    turn: watch::Sender<u64>,
}

/// What came back of a request made once.
enum Answer {
    Done(Value),
    /// It was not done.
    Refused(String),
    /// Nothing says whether it was.
    Unknown(String),
}

impl Sending {
    /// What is held at the start, and what there is to say of the comments the app was killed on.
    pub(crate) fn read(folder: &Path) -> (Sending, Vec<String>) {
        let file = folder.join(FILE);
        let left = std::fs::read(&file).ok();
        let left: Vec<String> = left
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let _ = std::fs::remove_file(&file);
        let sending = Sending {
            file,
            held: Mutex::default(),
            turn: watch::Sender::new(0),
        };
        (
            sending,
            left.iter().map(|label| words::lost(label)).collect(),
        )
    }

    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap()
    }

    /// Something of it changed: whoever draws it reads it again.
    fn changed(&self) {
        self.turn.send_modify(|turn| *turn += 1);
    }

    /// The sheet is closed: what is on its way goes on.
    pub(crate) fn close(&self) {
        self.change(|held| held.open = None);
    }

    /// Changes what is held, and says so.
    fn change<T>(&self, change: impl FnOnce(&mut Held) -> T) -> T {
        let changed = change(&mut self.held());
        self.changed();
        changed
    }

    /// Keeps on the disk which items a comment is on its way to.
    fn keep(&self, held: &Held) {
        let labels: Vec<&str> = held
            .going
            .iter()
            .map(|(.., label)| label.as_str())
            .collect();
        let _ = match labels.is_empty() {
            true => std::fs::remove_file(&self.file),
            false => write_private(&self.file, json!(labels).to_string().as_bytes()),
        };
    }

    fn view(&self) -> SendView {
        // The turn first: what changes after it is read again.
        let turn = *self.turn.borrow();
        let held = self.held();
        let said = held.said.first().cloned();
        let view = held.open.as_ref().map(Open::view).unwrap_or_default();
        SendView { turn, said, ..view }
    }
}

impl Held {
    fn number(&mut self) -> u64 {
        self.numbered += 1;
        self.numbered
    }

    /// Asks `method` of the machine of the project chosen, for the sheet open.
    fn ask(&mut self, method: &'static str, params: Value) -> Option<Ask> {
        let number = self.number();
        let open = self.open.as_mut()?;
        open.asked = number;
        Some(Ask {
            number,
            machine: open.at.as_ref()?.machine.clone(),
            method,
            params,
        })
    }

    /// Reads the items of `at`.
    fn look_in(&mut self, at: At) -> Option<Ask> {
        let params = json!({"project": at.project});
        let open = self.open.as_mut()?;
        (open.at, open.items, open.draft) = (Some(at), None, None);
        self.ask("items.list", params)
    }

    /// Asks for the exact text that goes to the item chosen.
    fn read_exact(&mut self) -> Option<Ask> {
        let open = self.open.as_mut()?;
        let text = open.text.clone();
        open.draft.as_mut()?.problem = None;
        let params = open.params(&text, false)?;
        self.ask("items.comment", params)
    }

    /// The sheet open, when what it waits for is the answer `number`.
    fn waiting(&mut self, number: u64) -> Option<&mut Open> {
        self.open.as_mut().filter(|open| open.asked == number)
    }

    /// The answer `number` to what the sheet read came.
    fn answered(&mut self, number: u64, answer: Answer) {
        let Some(open) = self.waiting(number) else {
            return;
        };
        let answer = match answer {
            Answer::Done(answer) => Ok(answer),
            Answer::Refused(why) | Answer::Unknown(why) => {
                Err(as_said(why, open.at.as_ref().map(|at| at.machine.as_str())))
            }
        };
        let Some(draft) = &mut open.draft else {
            open.items = Some(answer.map(|listed| {
                let items = listed["items"].as_array().into_iter().flatten();
                items.map(Item::of).collect()
            }));
            return;
        };
        match answer {
            Err(why) => draft.problem = Some(why),
            Ok(said) => {
                let long = said["length"].as_u64() > said["limit"].as_u64();
                let why = said["problem"].as_str();
                draft.problem = why.map(|why| format!("{}.", capital(why)));
                if long && let Some(why) = &mut draft.problem {
                    *why = words::too_long(why, "Share its Markdown to keep it as a file");
                }
                let url = said["url"].as_str().map(str::to_owned);
                draft.item.url = draft.item.url.take().or(url);
                draft.exact = Some(Exact {
                    text: said["text"].as_str().unwrap_or_default().to_owned(),
                    held: why.is_some(),
                    long,
                });
            }
        }
    }

    /// What became of the comment `number` to `label` of `machine`: said in the sheet that waits for
    /// it, else over the page.
    fn posted(&mut self, number: u64, machine: &str, label: &str, of: &str, answer: Answer) {
        let (why, unknown) = match answer {
            Answer::Done(_) => {
                if self.waiting(number).is_some() {
                    self.open = None;
                }
                let words = format!("{}: {of}", words::sent(label));
                let failed = false;
                return self.said.push(SendSaid { words, failed });
            }
            Answer::Refused(why) => (as_said(why, Some(machine)), false),
            Answer::Unknown(_) => (words::lost(label), true),
        };
        match self.waiting(number).and_then(|open| open.draft.as_mut()) {
            Some(draft) => {
                draft.sending = false;
                draft.problem = Some(why);
                draft.unknown = unknown;
            }
            None => {
                let words = match unknown {
                    true => why,
                    false => format!("{}: {why}", words::not_sent(label)),
                };
                let failed = true;
                self.said.push(SendSaid { words, failed });
            }
        }
    }
}

impl Open {
    /// What `items.comment` takes to send `text` to the item chosen.
    fn params(&self, text: &str, post: bool) -> Option<Value> {
        let item = &self.draft.as_ref()?.item;
        let repository = (item.kind == "pull").then_some(&item.repository);
        Some(
            json!({"project": self.at.as_ref()?.project, "kind": item.kind, "id": item.key,
            "repository": repository, "text": text, "post": post}),
        )
    }

    fn view(&self) -> SendView {
        let place = self.at.as_ref().map(|at| at.project.as_str());
        let several = self.projects.len() > 1;
        let view = SendView {
            opened: self.number,
            place: self.at.as_ref().map(At::key).unwrap_or_default(),
            step: SendStep::Project,
            heading: words::asked(place, several),
            cancel: "Cancel".to_owned(),
            title: self.title.clone(),
            document: self.text.clone(),
            ..SendView::default()
        };
        if self.at.is_none() {
            return view;
        }
        let Some(draft) = &self.draft else {
            return SendView {
                step: SendStep::Item,
                reading: self.items.is_none(),
                problem: self
                    .items
                    .as_ref()
                    .and_then(|read| read.as_ref().err().cloned()),
                ..view
            };
        };
        let label = draft.item.label();
        let exact = draft.exact.as_ref();
        let (act, act_said) = match exact {
            _ if draft.unknown => (SendAct::Open, words::open(&label)),
            None if draft.problem.is_some() => (SendAct::Again, "Try again".to_owned()),
            Some(exact) if exact.long => (SendAct::Share, "Share…".to_owned()),
            _ if draft.sending => (SendAct::Send, words::SENDING.to_owned()),
            _ => (SendAct::Send, words::SEND.to_owned()),
        };
        let cancel = if draft.unknown { "Close" } else { "Cancel" };
        SendView {
            step: SendStep::Text,
            heading: words::question(&draft.item.kind, &label),
            sentence: words::sentence(&self.title, self.version, &label),
            reading: exact.is_none() && draft.problem.is_none(),
            problem: draft.problem.clone(),
            text: exact.map(|exact| exact.text.clone()),
            // Nothing opens an item whose address is not known.
            act: Some(act).filter(|act| *act != SendAct::Open || draft.item.url.is_some()),
            act_said,
            ready: act != SendAct::Send || exact.is_some_and(|exact| !exact.held) && !draft.sending,
            cancel: cancel.to_owned(),
            url: draft.item.url.clone(),
            ..view
        }
    }

    /// What `query` finds of the projects, or of the items of the one chosen: the one of that number
    /// first, then the open ones, the best match, and the last changed.
    fn found(&self, query: &str) -> SendFound {
        let query = query.trim();
        let mut rows = Vec::new();
        match (&self.at, &self.items) {
            (None, _) => {
                let found = self.projects.iter().filter_map(|at| {
                    let found = fuzzy::find(query, &at.project, "")?;
                    let row = SendRow {
                        key: at.key(),
                        group: words::PROJECTS.to_owned(),
                        kind: "project".to_owned(),
                        title: pieces(&found, &at.project),
                        line: format!("on {}", at.machine),
                    };
                    Some((found.score, row))
                });
                let mut found: Vec<_> = found.collect();
                found.sort_by_key(|(score, _)| Reverse(*score));
                rows.extend(found.into_iter().map(|(_, row)| row));
            }
            (Some(at), Some(Ok(items))) => {
                let most = if query.is_empty() {
                    words::LISTED
                } else {
                    words::FOUND
                };
                for (kind, group) in [("ticket", words::TICKETS), ("pull", words::PULLS)] {
                    let mut found: Vec<_> = (items.iter())
                        .filter(|item| item.kind == kind)
                        .filter_map(|item| {
                            let label = item.label();
                            let context = format!("{label} {}", item.key);
                            let found = fuzzy::find(query, &item.title, &context)?;
                            let named = [item.key.as_str(), &label].contains(&query);
                            Some(((named, !item.closed(), found.score), item, found))
                        })
                        .collect();
                    found.sort_by_key(|(first, ..)| Reverse(*first));
                    found.truncate(most);
                    rows.extend(found.into_iter().map(|(_, item, found)| SendRow {
                        key: item.id(),
                        group: group.to_owned(),
                        kind: kind.to_owned(),
                        title: pieces(&found, &item.title),
                        line: self.line(at, item),
                    }));
                }
            }
            // Being read, or refused, which is said.
            _ => return SendFound::default(),
        }
        let nothing = match rows.is_empty() {
            true => {
                let place = self.at.as_ref().map(|at| at.project.as_str());
                words::nothing(place, !query.is_empty())
            }
            false => String::new(),
        };
        SendFound { rows, nothing }
    }

    /// `#12 · open`, with its repository when the items are of several.
    fn line(&self, at: &At, item: &Item) -> String {
        let items = self.items.iter().flatten().flatten();
        let mut paths = items
            .map(|item| item.repository.as_str())
            .filter(|path| !path.is_empty());
        let first = paths.next();
        let several = paths.any(|path| Some(path) != first);
        let place = match item.repository.as_str() {
            "" => None,
            "." => Some(at.project.as_str()),
            path => Some(path),
        };
        let label = item.label();
        let state = item.status.as_ref().unwrap_or(&item.state);
        let said = [
            Some(label.as_str()),
            Some(state.as_str()),
            place.filter(|_| several),
        ];
        said.into_iter().flatten().collect::<Vec<_>>().join(" · ")
    }
}

/// Why, as a sentence starts: with the name of `machine` as it is.
fn as_said(why: String, machine: Option<&str>) -> String {
    match machine.is_some_and(|machine| why.starts_with(machine)) {
        true => why,
        false => capital(&why),
    }
}

/// A title in a sentence, as the window quotes it: its first line, cut at 40 characters.
fn quoted_title(title: &str) -> String {
    let title = title.trim();
    let line = title.lines().next().unwrap_or_default().trim_end();
    let cut: String = line.chars().take(40).collect();
    match cut.len() < title.len() {
        true => format!("{}…", cut.trim_end()),
        false => cut,
    }
}

impl Inner {
    /// The projects a bot's document may go to, each on one machine that is on: the bot's, `bot_s`,
    /// when it has it, else another. Two of a name that declare another tracker or other forges are
    /// not the same one, and are both there.
    fn projects_to_send(&self, bot_s: &str) -> Vec<At> {
        let state = self.state();
        let view = state.view.state();
        let on = |machine: &str| (view.machines.iter()).any(|it| it.name == machine && it.online);
        let mut found: Vec<(At, Value)> = Vec::new();
        let mut listed: Vec<_> = view.listed.iter().filter(|it| on(&it.machine)).collect();
        listed.sort_by_key(|it| (&it.name, it.machine != bot_s, &it.machine));
        for it in listed {
            let project = state.view.listed_project(&it.machine, &it.name);
            let forges = project["repositories"].as_array().map(|repositories| {
                let forges = repositories.iter().map(|one| one["forge"].clone());
                forges.collect::<Vec<Value>>()
            });
            let declares = match project.is_null() {
                true => Value::Null,
                false => json!([project["tracker"], forges]),
            };
            // One an event added says nothing of itself yet: its name tells it.
            let same = |(at, other): &(At, Value)| {
                at.project == it.name
                    && (*other == declares || other.is_null() || declares.is_null())
            };
            if !found.iter().any(same) {
                let at = At {
                    project: it.name.clone(),
                    machine: it.machine.clone(),
                };
                found.push((at, declares));
            }
        }
        found.into_iter().map(|(at, _)| at).collect()
    }

    /// Reads what the sheet waits for. A link just lost is waited for, and it is read once more:
    /// nothing is written by it.
    fn read_for_send(self: &Arc<Self>, ask: Option<Ask>) {
        let Some(ask) = ask else {
            return;
        };
        let inner = self.clone();
        self.handle.spawn(async move {
            let asked = || inner.ask_once(&ask.machine, ask.method, ask.params.clone());
            let mut answer = asked().await;
            if (matches!(answer, Answer::Unknown(_)) || !inner.is_linked(&ask.machine))
                && inner.linked_soon(&ask.machine).await
            {
                answer = asked().await;
            }
            let sending = &inner.sending;
            sending.change(|held| held.answered(ask.number, answer));
        });
    }

    /// `method` on `machine`, sent once: whether it was done, was not, or nobody knows.
    async fn ask_once(&self, machine: &str, method: &str, params: Value) -> Answer {
        let asked = match self.link_of(machine) {
            Ok(link) => self.ask(machine, &link, method, params).await,
            Err(why) => Err(why),
        };
        let mut answers = match asked {
            Ok(answers) => answers,
            // The other side reads a message whole or not at all.
            Err(why) => return Answer::Refused(why.to_string()),
        };
        match answers.next().await {
            Some(Ok(mut answer)) => match answer.get("error") {
                None => Answer::Done(answer["result"].take()),
                Some(error) => {
                    let why = error["message"].as_str().unwrap_or_default().to_owned();
                    let older = format!("{method} is not a method of Flottille's");
                    match error["code"].as_str().unwrap_or_default() {
                        "unknown-method" => Answer::Refused(words::OLDER.to_owned()),
                        "refused" if why.contains(&older) => {
                            Answer::Refused(words::OLDER.to_owned())
                        }
                        "refused" | "not-found" | "invalid-params" => Answer::Refused(why),
                        _ => Answer::Unknown(why),
                    }
                }
            },
            Some(Err(
                why @ (LinkError::Declined { .. }
                | LinkError::NotSent { .. }
                | LinkError::TurnedAway(_)),
            )) => Answer::Refused(why.to_string()),
            Some(Err(why)) => Answer::Unknown(why.to_string()),
            None => Answer::Unknown(format!("the link to {machine} ended before it answered")),
        }
    }
}

#[uniffi::export]
impl Core {
    /// Asks which ticket or pull request the document `title` goes to, as it says `text` in its
    /// `version`: of `project`, as `machine` names it, or of the one the user chooses when it is a
    /// bot's, which has none (`project` empty).
    pub fn send_document(
        &self,
        machine: String,
        project: String,
        title: String,
        version: u64,
        text: String,
    ) {
        let projects = match project.is_empty() {
            true => self.inner.projects_to_send(&machine),
            false => vec![At { project, machine }],
        };
        let ask = self.inner.sending.change(|held| {
            let number = held.number();
            let only = match projects.as_slice() {
                [only] => Some(only.clone()),
                _ => None,
            };
            held.open = Some(Open {
                number,
                title,
                version,
                text,
                projects,
                at: None,
                items: None,
                draft: None,
                asked: 0,
            });
            held.look_in(only?)
        });
        self.inner.read_for_send(ask);
    }

    /// The sheet as it is now.
    pub fn send_view(&self) -> SendView {
        self.inner.sending.view()
    }

    /// The sheet once it is no longer what it was at `turn`.
    pub async fn send_changed(&self, turn: u64) -> SendView {
        let mut turns = self.inner.sending.turn.subscribe();
        // The sender lives as long as the core, which this holds.
        let _ = turns.wait_for(|now| *now > turn).await;
        self.inner.sending.view()
    }

    /// What `query` finds in the step shown.
    pub fn send_found(&self, query: String) -> SendFound {
        let held = self.inner.sending.held();
        let open = held.open.as_ref().filter(|open| open.draft.is_none());
        open.map(|open| open.found(&query)).unwrap_or_default()
    }

    /// The row `key` is chosen: the items of a project are read, or the exact text that goes to an
    /// item asked for.
    pub fn send_choose(&self, key: String) {
        let ask = self.inner.sending.change(|held| {
            let open = held.open.as_mut().filter(|open| open.draft.is_none())?;
            if open.at.is_none() {
                let at = open.projects.iter().find(|at| at.key() == key)?.clone();
                return held.look_in(at);
            }
            let items = open.items.as_ref()?.as_ref().ok()?;
            let item = items.iter().find(|item| item.id() == key)?.clone();
            open.draft = Some(Draft {
                item,
                exact: None,
                problem: None,
                sending: false,
                unknown: false,
            });
            held.read_exact()
        });
        self.inner.read_for_send(ask);
    }

    /// The user confirmed the text shown: that one goes, once.
    pub fn send_post(&self) {
        let post = self.inner.sending.change(|held| {
            let open = held.open.as_ref()?;
            let draft = open.draft.as_ref()?;
            let exact = draft.exact.as_ref()?;
            if draft.sending || draft.unknown || exact.held {
                return None;
            }
            let params = open.params(&exact.text, true)?;
            let machine = open.at.as_ref()?.machine.clone();
            let label = draft.item.label();
            let of = words::of(&quoted_title(&open.title), open.version);
            // The sheet was closed on it, and opened again before its answer.
            let same =
                |(there, one, _): &(String, Value, String)| *there == machine && *one == params;
            let already = held.going.iter().any(same);
            let draft = held.open.as_mut()?.draft.as_mut()?;
            if already {
                draft.problem = Some(format!("This text is on its way to {label} already."));
                return None;
            }
            (draft.sending, draft.problem) = (true, None);
            held.going.push((machine, params.clone(), label.clone()));
            Some((held.ask("items.comment", params)?, label, of))
        });
        let Some((ask, label, of)) = post else {
            return;
        };
        let inner = self.inner.clone();
        self.inner.handle.spawn(async move {
            let sending = &inner.sending;
            // On the disk before anything is sent: an app killed meanwhile says it at its next start.
            sending.keep(&sending.held());
            inner.linked_soon(&ask.machine).await;
            let params = ask.params.clone();
            let answer = inner.ask_once(&ask.machine, ask.method, params).await;
            sending.change(|held| {
                held.going.retain(|(machine, params, _)| {
                    *machine != ask.machine || *params != ask.params
                });
                sending.keep(held);
                held.posted(ask.number, &ask.machine, &label, &of, answer);
            });
        });
    }

    /// What could not be read is asked again; nothing is ever sent by it.
    pub fn send_again(&self) {
        let ask = self.inner.sending.change(|held| {
            let open = held.open.as_mut()?;
            match &open.draft {
                Some(draft) if draft.exact.is_none() && draft.problem.is_some() => {
                    held.read_exact()
                }
                None if matches!(open.items, Some(Err(_))) => {
                    let at = open.at.clone()?;
                    held.look_in(at)
                }
                _ => None,
            }
        });
        self.inner.read_for_send(ask);
    }

    /// Android's Back: the step before, or the sheet closed from the first one and from a comment
    /// that is on its way or may have gone.
    pub fn send_back(&self) {
        self.inner.sending.change(|held| {
            let Some(open) = &mut held.open else {
                return;
            };
            let went = (open.draft.as_ref()).is_some_and(|draft| draft.sending || draft.unknown);
            if open.draft.is_some() && !went {
                (open.draft, open.asked) = (None, 0);
            } else if open.draft.is_none() && open.at.is_some() && open.projects.len() > 1 {
                (open.at, open.items, open.asked) = (None, None, 0);
            } else {
                held.open = None;
            }
        });
    }

    /// The sheet is closed. A comment on its way goes on, and what becomes of it is said.
    pub fn send_close(&self) {
        self.inner.sending.close();
    }

    /// What was to be said over the page was.
    pub fn send_heard(&self) {
        self.inner.sending.change(|held| {
            if !held.said.is_empty() {
                held.said.remove(0);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_is_cut_as_the_window_cuts_it() {
        assert_eq!(quoted_title("The week"), "The week");
        assert_eq!(quoted_title("The week\nin app"), "The week…");
        let long = "What the export needs before the next release";
        assert_eq!(
            quoted_title(long),
            "What the export needs before the next re…"
        );
    }
}

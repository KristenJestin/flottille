//! A project's Memory tab (`docs/memory.md`, "In the window"), after Routines while the memory is
//! on in the project: the project's entries and the global ones as one list, grouped by day under
//! its date, newest first; a Scope filter (This project, Global, Both, the default) beside the
//! others (type, author, dates, ticket, file, the session the rail opened it on) and a search. A
//! row says its type, its title, its time, its author, its scope (`Global` as a chip) and its
//! marks; it unfolds to the entry whole, its sources and links each a link, its revisions folded,
//! and its actions: Pin or Unpin, Edit, Move to global… or Move to a project…, Copy to my rules,
//! Remove…. New entry is at its top. The window writes nothing itself: every change is the
//! daemon's (`memory.*`), and the list shows what the daemon says next.
//!
//! What moves: the tab's sections enter one after the other; a day unfolds when it gets its first
//! row and folds away with its last; a row unfolds when it arrives (at the top of its day as an
//! entry is recorded), folds away when it leaves (removed, moved, or out of a filter) and slides
//! when another comes; a row's detail unfolds and folds; a mark (pinned, the Global chip) unfolds
//! in its row and folds away from it; a line that says nothing was found, a refusal, the session's
//! filter unfold and fold away; the chevrons turn; every button, row and link fades its hover.

use std::collections::{HashMap, HashSet};

use gpui_design_system::{
    Block, Button, Card, Disclosure, EmptyLine, Field, Group, Grouped, Icon, Item, LabelledLine,
    Menu, Placement, SearchField, Section, Segmented, Select, SelectOption, Skeleton, Toast,
    awaiting, changing, enter, palette, presence, presence_of, space, toast,
};
use gpui_kit::base::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, Styled, Subscription, TestSupportExt as _, Window, div,
    px,
};
use serde_json::{Value, json};

use super::forms::{EntryForm, MoveForm};
use super::{Entry, Kind, Owner, counted, entries_of, field_label, kinds_of};
use crate::a11y::Told as _;
use crate::commands::{ShellOf, boxed, line_field, perform_later, spaced};
use crate::opening::{For, OPENING, said_opening};
use crate::shell::Selection;

/// What the daemon's answers to the tab's requests lead to.
#[derive(Clone, Debug, PartialEq)]
pub enum Then {
    /// `memory.settings` of the project: whether its tab shows.
    Settings { asked: u64 },
    /// `memory.list`, the read `asked`: its first page, or the next one after `more`.
    Listed { asked: u64, more: bool },
    /// `memory.types`.
    Types,
    /// `memory.show` of `id`: its revisions.
    Shown { id: String },
    /// `pin`, `unpin` or `remove` of `id`.
    Acted { what: &'static str, id: String },
    /// The form's save: `memory.write`, or `memory.edit` of the entry `editing`, with the opening
    /// it was asked from.
    Saved { editing: Option<String>, asked: For },
    /// `memory.move` of `id`, with the opening it was asked from.
    Moved { id: String, asked: For },
    /// `rules.append` of an entry: to `project`'s rules, or to the user's for a global entry.
    Copied { project: Option<String> },
    /// `memory.notes` of a bot's memory, the read `asked`: its notes waiting.
    Notes { asked: u64 },
    /// `memory.file_now` of a bot's memory.
    Filed,
}

/// What File now on a bot's memory does: the writer files every note waiting, not this bot's alone.
pub const FILE_NOW_ALL: &str =
    "File now files every note waiting: this bot's, and those of the other bots and sessions.";

/// The entries a page of the list holds.
pub const PAGE: usize = 50;

/// The scopes of the filter, in their order; Both is the default.
const SCOPES: [(&str, &str); 3] = [
    ("project", "This project"),
    ("global", "Global"),
    ("both", "Both"),
];

/// Who wrote it, as the author filter offers it.
const AUTHORS: [(&str, &str); 4] = [
    ("anyone", "Anyone"),
    ("flottille", "Flottille"),
    ("writer", "The memory writer"),
    ("user", "You"),
];

/// The fields of the filters typed in.
struct Typed {
    search: Entity<InputState>,
    since: Entity<InputState>,
    until: Entity<InputState>,
    ticket: Entity<InputState>,
    file: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

/// A day of the list as drawn: its key, how many rows it holds, and its rows.
type DayRows = (String, usize, Vec<(String, Placement, Entry)>);

/// A day of the list: its key (`2026-11-12`) and its date as the user reads it.
fn day_of(ms: u64) -> (String, String) {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let said = crate::session::said_at(ms);
    let date = said.split(", ").next().unwrap_or(&said).to_owned();
    let mut words = date.split(' ');
    let (day, month, year) = (words.next(), words.next(), words.next());
    let key = match (day, month, year) {
        (Some(day), Some(month), Some(year)) => {
            let month = MONTHS.iter().position(|m| *m == month).unwrap_or(0) + 1;
            format!("{year}-{month:02}-{:0>2}", day)
        }
        _ => date.clone(),
    };
    (key, date)
}

pub struct MemoryTab {
    shell: ShellOf,
    /// A project's, or a bot's own memory.
    owner: Owner,
    /// The project of a project's tab; empty for a bot's.
    project: String,
    /// Whether the memory is on in the project, on this machine and in its own file: the tab shows
    /// while it is; `None` until the daemon said.
    on: Option<bool>,
    settings_asked: u64,
    /// The list was asked once the tab was first shown.
    started: bool,
    asked: u64,
    read: Option<Result<Vec<Entry>, String>>,
    kinds: Vec<Kind>,
    rows: Grouped<String, Entry>,
    /// The date each day of the list says.
    days: HashMap<String, String>,
    folded_days: HashSet<String>,
    /// The rows unfolded to their entry whole.
    open: HashSet<String>,
    /// The revisions of each entry whose fold was opened, once read.
    revisions: HashMap<String, Vec<Value>>,
    revisions_open: HashSet<String>,
    menus: HashMap<String, Entity<Menu>>,
    scope: usize,
    kind: Option<String>,
    author: usize,
    /// The session the rail opened the tab on: its id and its title.
    session: Option<(String, String)>,
    /// The next page's cursor, while one remains, and how many every page holds together.
    cursor: Option<String>,
    total: Option<u64>,
    loading_more: bool,
    typed: Option<Typed>,
    /// The entry asked to be removed.
    removing: Option<String>,
    /// A pin asked, until the daemon lists it so.
    pinning: HashMap<String, bool>,
    form: Entity<EntryForm>,
    mover: Entity<MoveForm>,
    /// A bot's notes waiting for the memory writer, and why they wait when a batch failed.
    waiting: (usize, Option<String>),
    notes_asked: u64,
    filing: bool,
}

impl MemoryTab {
    pub fn new(shell: ShellOf, project: String, cx: &mut Context<Self>) -> Self {
        Self::of(shell, Owner::Project(project), cx)
    }

    /// The list of a bot's own memory (`docs/memory.md`, "A bot's memory"): the same list and
    /// actions, its entries alone, asked of the machine it runs on.
    pub fn for_bot(
        shell: ShellOf,
        id: String,
        machine: Option<String>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::of(shell, Owner::Bot { id, machine }, cx)
    }

    fn of(shell: ShellOf, owner: Owner, cx: &mut Context<Self>) -> Self {
        let form = {
            let (shell, owner) = (shell.clone(), owner.clone());
            cx.new(|_| EntryForm::new(shell, owner))
        };
        let mover = {
            let (shell, owner) = (shell.clone(), owner.clone());
            cx.new(|_| MoveForm::new(shell, owner))
        };
        Self {
            shell,
            project: owner.project().unwrap_or_default().to_owned(),
            owner,
            on: None,
            settings_asked: 0,
            started: false,
            asked: 0,
            read: None,
            kinds: Vec::new(),
            rows: Grouped::new("memory-days"),
            days: HashMap::new(),
            folded_days: HashSet::new(),
            open: HashSet::new(),
            revisions: HashMap::new(),
            revisions_open: HashSet::new(),
            menus: HashMap::new(),
            scope: 2,
            kind: None,
            author: 0,
            session: None,
            cursor: None,
            total: None,
            loading_more: false,
            typed: None,
            removing: None,
            pinning: HashMap::new(),
            form,
            mover,
            waiting: (0, None),
            notes_asked: 0,
            filing: false,
        }
    }

    pub fn form(&self) -> &Entity<EntryForm> {
        &self.form
    }

    pub fn mover(&self) -> &Entity<MoveForm> {
        &self.mover
    }

    /// Whether the memory is on in the project: its tab shows.
    pub fn on(&self) -> bool {
        self.on == Some(true)
    }

    /// Whether the memory is on in the project, once the daemon said.
    pub fn known(&self) -> Option<bool> {
        self.on
    }

    /// The entries listed, once read.
    pub fn entries(&self) -> &[Entry] {
        match &self.read {
            Some(Ok(entries)) => entries,
            _ => &[],
        }
    }

    /// A field the tab's filters are typed in, by its id: the tests type in it.
    pub fn input(&self, id: &str) -> Option<Entity<InputState>> {
        let typed = self.typed.as_ref()?;
        match id {
            "memory-search" => Some(typed.search.clone()),
            "memory-since" => Some(typed.since.clone()),
            "memory-until" => Some(typed.until.clone()),
            "memory-ticket" => Some(typed.ticket.clone()),
            "memory-file" => Some(typed.file.clone()),
            _ => None,
        }
    }

    /// Whose memory it shows.
    pub fn owner(&self) -> &Owner {
        &self.owner
    }

    fn ask(&self, method: &str, params: Value, then: Then, cx: &mut App) {
        perform_later(&self.shell, self.owner.command(method, params, then), cx);
    }

    /// Asks whether the memory is on in the project: read when the page opens, for its tab.
    pub fn read_settings(&mut self, cx: &mut App) {
        self.settings_asked += 1;
        let asked = self.settings_asked;
        let params = match self.owner.project() {
            Some(project) => json!({"project": project}),
            None => json!({}),
        };
        self.ask("memory.settings", params, Then::Settings { asked }, cx);
    }

    /// Reads the list, and the types, the first time the tab is shown.
    pub fn ensure(&mut self, cx: &mut Context<Self>) {
        if !self.started {
            self.started = true;
            let this = cx.entity().downgrade();
            cx.defer(move |cx| {
                this.update(cx, |this, cx| {
                    this.read(cx);
                    this.ask("memory.types", json!({}), Then::Types, cx);
                })
                .ok();
            });
        }
    }

    fn typed_text(
        &self,
        field: impl Fn(&Typed) -> &Entity<InputState>,
        cx: &App,
    ) -> Option<String> {
        let typed = self.typed.as_ref()?;
        let text = field(typed).read(cx).value().trim().to_owned();
        (!text.is_empty()).then_some(text)
    }

    /// The words searched, as typed.
    fn words(&self, cx: &App) -> Option<String> {
        self.typed_text(|typed| &typed.search, cx)
    }

    /// Asks the daemon for the entries the filters keep, and a bot's notes waiting.
    pub fn read(&mut self, cx: &mut App) {
        self.read_notes(cx);
        self.asked += 1;
        self.loading_more = false;
        let params = self.list_params(cx);
        let asked = self.asked;
        self.ask(
            "memory.list",
            params,
            Then::Listed { asked, more: false },
            cx,
        );
    }

    /// A bot's notes waiting: a note it made never vanishes without a trace on its page.
    fn read_notes(&mut self, cx: &mut App) {
        if self.owner.bot().is_none() {
            return;
        }
        self.notes_asked += 1;
        let asked = self.notes_asked;
        self.ask("memory.notes", json!({}), Then::Notes { asked }, cx);
    }

    /// A note taken, filed or held back: a bot's memory reads its notes waiting again.
    pub fn notes_changed(&mut self, name: &str, cx: &mut App) {
        if self.started
            && matches!(
                name,
                "memory.noted" | "memory.filed" | "memory.writer_waiting"
            )
        {
            self.read_notes(cx);
        }
    }

    /// The bot's notes waiting, and why, once read.
    pub fn waiting(&self) -> &(usize, Option<String>) {
        &self.waiting
    }

    fn file_now(&mut self, cx: &mut Context<Self>) {
        self.filing = true;
        self.ask("memory.file_now", json!({}), Then::Filed, cx);
        cx.notify();
    }

    /// Reads the next page, after those shown: the "Show more" at the list's end, and the page's
    /// scroll reaching it. One page at a time.
    pub fn load_more(&mut self, cx: &mut App) {
        let Some(cursor) = self.cursor.clone() else {
            return;
        };
        if self.loading_more {
            return;
        }
        self.loading_more = true;
        let mut params = self.list_params(cx);
        params["cursor"] = json!(cursor);
        let asked = self.asked;
        self.ask(
            "memory.list",
            params,
            Then::Listed { asked, more: true },
            cx,
        );
    }

    /// The number of the read the list stands at: a test answers in its name.
    pub fn read_number(&self) -> u64 {
        self.asked
    }

    /// Whether a page after those shown remains.
    pub fn has_more(&self) -> bool {
        self.cursor.is_some()
    }

    /// What the filters ask the daemon: the same for each page.
    fn list_params(&self, cx: &App) -> Value {
        let mut params = match &self.owner {
            Owner::Project(project) => json!({"project": project, "scope": SCOPES[self.scope].0,
                "state": "all", "limit": PAGE}),
            Owner::Bot { id, .. } => json!({"bot": id, "state": "all", "limit": PAGE}),
        };
        let texts = [
            ("words", self.words(cx)),
            ("since", self.typed_text(|t| &t.since, cx)),
            ("until", self.typed_text(|t| &t.until, cx)),
            ("ticket", self.typed_text(|t| &t.ticket, cx)),
            ("file", self.typed_text(|t| &t.file, cx)),
        ];
        for (key, text) in texts {
            if let Some(text) = text {
                params[key] = json!(text);
            }
        }
        if let Some(kind) = &self.kind {
            params["type"] = json!(kind);
        }
        if let Some((session, _)) = &self.session {
            params["session"] = json!(session);
        }
        if self.author > 0 {
            params["by"] = json!(AUTHORS[self.author].0);
        }
        params
    }

    /// Shows the entries filed from what the session `session` noted: the rail's line opens the
    /// tab so.
    pub fn filter_session(&mut self, session: String, title: String, cx: &mut Context<Self>) {
        self.session = Some((session, title));
        self.scope = 0;
        self.started = true;
        self.read(cx);
        cx.notify();
    }

    /// An event of the memory that may change what the tab shows.
    pub fn changed(&mut self, name: &str, data: &Value, cx: &mut Context<Self>) {
        if name == "memory.settings_changed" && data.get("on").is_some() {
            self.read_settings(cx);
        }
        if !self.started {
            return;
        }
        match name {
            "memory.written" | "memory.changed" | "memory.filed" | "memory.cut" => {
                if let Some(id) = data["id"].as_str() {
                    self.revisions.remove(id);
                    if self.revisions_open.contains(id) {
                        self.ask(
                            "memory.show",
                            json!({"id": id}),
                            Then::Shown { id: id.to_owned() },
                            cx,
                        );
                    }
                }
                self.read(cx);
            }
            "memory.type_changed" => self.ask("memory.types", json!({}), Then::Types, cx),
            _ => {}
        }
    }

    /// What the daemon answered to a request of the tab.
    pub fn answered(
        &mut self,
        then: Then,
        answer: Result<Value, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match then {
            Then::Settings { asked } => {
                if asked == self.settings_asked {
                    let on = answer.as_ref().is_ok_and(|answer| {
                        answer["on"] != false && answer["project"]["on"] != false
                    });
                    if self.on != Some(on) {
                        self.on = Some(on);
                        cx.notify();
                    }
                }
            }
            Then::Listed { asked, more } => {
                if more {
                    self.loading_more = false;
                }
                if asked == self.asked {
                    // A next page that failed leaves the list as it is: the failure is said, and
                    // "Show more" stays to try again.
                    if more && let Err(why) = &answer {
                        toast(
                            Toast::failure("The next entries were not read").detail(why.clone()),
                            cx,
                        );
                        cx.notify();
                        return;
                    }
                    if let Ok(answer) = &answer {
                        self.cursor = answer["cursor"].as_str().map(str::to_owned);
                        if let Some(total) = answer["total"].as_u64() {
                            self.total = Some(total);
                        }
                    }
                    let read = answer.map(|answer| {
                        let mut entries = match (more, &self.read) {
                            (true, Some(Ok(before))) => before.clone(),
                            _ => Vec::new(),
                        };
                        for entry in entries_of(&answer) {
                            if !entries.iter().any(|known| known.id == entry.id) {
                                entries.push(entry);
                            }
                        }
                        entries
                    });
                    if let Ok(entries) = &read {
                        self.pinning.retain(|id, pinned| {
                            entries.iter().any(|e| e.id == *id && e.pinned != *pinned)
                        });
                    }
                    let known = read.is_ok();
                    if self.read.as_ref() != Some(&read) {
                        self.read = Some(read);
                        cx.notify();
                    }
                    if known
                        && let Some([id, _]) =
                            self.form.update(cx, |form, cx| form.unread.read(asked, cx))
                    {
                        self.edit(&id, window, cx);
                    }
                }
            }
            Then::Notes { asked } => {
                if asked == self.notes_asked
                    && let (Ok(answer), Some(bot)) = (answer, self.owner.bot())
                {
                    let mine: Vec<&Value> = answer["notes"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|note| note["agent"] == bot)
                        .collect();
                    let why = mine.iter().find_map(|note| {
                        let project = note["project"].as_str()?;
                        answer["projects"][project]["why"]
                            .as_str()
                            .map(str::to_owned)
                    });
                    let waiting = (mine.len(), why);
                    if self.waiting != waiting {
                        self.waiting = waiting;
                        cx.notify();
                    }
                }
            }
            Then::Filed => {
                self.filing = false;
                if let Err(why) = answer {
                    toast(Toast::failure("The notes were not filed").detail(why), cx);
                }
                self.read_notes(cx);
                cx.notify();
            }
            Then::Types => {
                if let Ok(answer) = answer {
                    self.kinds = kinds_of(&answer);
                    let kinds = self.kinds.clone();
                    self.form.update(cx, |form, cx| form.set_kinds(kinds, cx));
                    cx.notify();
                }
            }
            Then::Shown { id } => {
                if let Ok(answer) = answer {
                    let revisions = answer["revisions"].as_array().cloned().unwrap_or_default();
                    self.revisions.insert(id, revisions);
                    cx.notify();
                }
            }
            Then::Acted { what, id } => match answer {
                Err(why) => {
                    self.pinning.remove(&id);
                    let title = match what {
                        "remove" => format!("{id} was not removed"),
                        _ => format!("{id} was not changed"),
                    };
                    toast(Toast::failure(title).detail(why), cx);
                    cx.notify();
                }
                // A bot's list is read again from its machine: another machine's events never
                // reach this window.
                Ok(_) if matches!(self.owner, Owner::Bot { .. }) => {
                    self.read(cx);
                }
                Ok(_) => {}
            },
            Then::Saved { editing, asked } => {
                if let Some(id) = &editing {
                    let read = self.asked;
                    self.form
                        .update(cx, |form, _| form.unread.answered(id, read));
                }
                self.read(cx);
                match answer {
                    Ok(answer) => {
                        self.form
                            .update(cx, |form, cx| form.answered(&asked, None, cx));
                        let id = answer["entry"]["id"]
                            .as_str()
                            .unwrap_or_default()
                            .to_owned();
                        let said = match editing {
                            Some(_) => format!("{id} is kept as you wrote it"),
                            None => format!("{id} is in the memory"),
                        };
                        toast(Toast::success(said), cx);
                    }
                    Err(why) => {
                        let open = self
                            .form
                            .update(cx, |form, cx| form.answered(&asked, Some(&why), cx));
                        if !open {
                            let said = match editing {
                                Some(id) => format!("{id} was not kept as you wrote it"),
                                None => "The entry was not kept".to_owned(),
                            };
                            toast(Toast::failure(said).detail(why), cx);
                        }
                    }
                }
            }
            Then::Moved { id, asked } => match answer {
                Ok(answer) => {
                    self.mover
                        .update(cx, |mover, cx| mover.answered(&asked, None, cx));
                    let to = answer["entry"]["id"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned();
                    let said = match to == id {
                        true => format!("{id} is moved"),
                        false => format!("{id} is moved: it is {to} now"),
                    };
                    self.open.remove(&id);
                    toast(Toast::success(said), cx);
                    self.read(cx);
                }
                Err(why) => {
                    let open = self
                        .mover
                        .update(cx, |mover, cx| mover.answered(&asked, Some(&why), cx));
                    if !open {
                        toast(
                            Toast::failure(format!("{id} was not moved")).detail(why),
                            cx,
                        );
                    }
                }
            },
            Then::Copied { project } => match answer {
                Ok(_) => {
                    let shell = self.shell.clone();
                    let (said, where_) = match &project {
                        Some(_) => (
                            "Copied to this project's rules",
                            "Edit it there: the project's Settings, Instructions, Rules.",
                        ),
                        None => (
                            "Copied to your rules",
                            "Edit it there: Settings, Agents, Rules for every project.",
                        ),
                    };
                    toast(
                        Toast::success(said)
                            .detail(where_)
                            .action("Open", move |window, cx| {
                                let selection = match &project {
                                    Some(project) => Selection::ProjectSettings(project.clone()),
                                    None => Selection::Settings,
                                };
                                shell
                                    .update(cx, |shell, cx| shell.open(selection, window, cx))
                                    .ok();
                            }),
                        cx,
                    );
                }
                Err(why) => toast(Toast::failure("Not copied to the rules").detail(why), cx),
            },
        }
        let _ = window;
    }

    fn entry(&self, id: &str) -> Option<&Entry> {
        self.entries().iter().find(|entry| entry.id == id)
    }

    fn toggle(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.open.remove(id) {
            self.open.insert(id.to_owned());
        }
        cx.notify();
    }

    fn pinned(&self, entry: &Entry) -> bool {
        self.pinning.get(&entry.id).copied().unwrap_or(entry.pinned)
    }

    fn pin(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(entry) = self.entry(id) else {
            return;
        };
        let pinned = !self.pinned(entry);
        self.pinning.insert(id.to_owned(), pinned);
        let what = if pinned { "pin" } else { "unpin" };
        self.ask(
            "memory.pin",
            json!({"id": id, "pinned": pinned}),
            Then::Acted {
                what,
                id: id.to_owned(),
            },
            cx,
        );
        cx.notify();
    }

    fn remove(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.removing.take() else {
            return;
        };
        self.open.remove(&id);
        self.ask(
            "memory.remove",
            json!({"id": id}),
            Then::Acted {
                what: "remove",
                id: id.clone(),
            },
            cx,
        );
        cx.notify();
    }

    /// Copies the entry to the rules, in their part added from the memory: a project entry to that
    /// project's, a global one to the user's (`rules.append`, which the daemon does at once).
    fn copy_to_rules(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(entry) = self.entry(id) else {
            return;
        };
        let project = entry.project.clone().filter(|_| !entry.global());
        let text = entry.as_rule();
        self.ask(
            "rules.append",
            json!({"project": project, "text": text}),
            Then::Copied { project },
            cx,
        );
    }

    /// An entry whose save is not read again yet opens once it is: filled with what it was, it
    /// would be saved back so.
    fn edit(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.form.update(cx, |form, cx| form.unread.waits(id, cx)) {
            self.read(cx);
            return;
        }
        if let Some(entry) = self.entry(id).cloned() {
            self.form
                .update(cx, |form, cx| form.open_edit(&entry, window, cx));
        }
    }

    fn move_entry(&mut self, id: &str, cx: &mut Context<Self>) {
        let (projects, bots) = self
            .shell
            .upgrade()
            .map(|shell| {
                let snapshot = shell.read(cx).snapshot();
                let projects = snapshot
                    .projects
                    .iter()
                    .map(|project| project.name.clone())
                    .collect();
                // A move runs in one machine's store: the bots it may go to are those of the
                // machine the entry is on, which this tab asks.
                let this = snapshot.this_machine.as_ref();
                let machine_of =
                    |bot: &crate::model::Bot| bot.machine.clone().filter(|m| Some(m) != this);
                let machine = match &self.owner {
                    Owner::Project(_) => self
                        .shell
                        .machine()
                        .map(str::to_owned)
                        .filter(|m| Some(m) != this),
                    Owner::Bot { id, .. } => snapshot.bot(id).and_then(machine_of),
                };
                let bots = snapshot
                    .bots
                    .iter()
                    .filter(|bot| machine_of(bot) == machine)
                    .cloned()
                    .collect();
                (projects, bots)
            })
            .unwrap_or_default();
        if let Some(entry) = self.entry(id).cloned() {
            self.mover
                .update(cx, |mover, cx| mover.open(&entry, projects, bots, cx));
        }
    }

    fn new_entry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut sources: Vec<(String, String)> = Vec::new();
        // A bot's own entry is of no project: nothing of one is its source.
        if let Some(shell) = self
            .shell
            .upgrade()
            .filter(|_| self.owner.project().is_some())
        {
            let shell = shell.read(cx);
            for session in shell.snapshot().live_sessions_of(&self.project) {
                sources.push((format!("session:{}", session.id), session.title.clone()));
            }
            if let Some(page) = shell.main().read(cx).project_page() {
                for item in page.read(cx).items().read(cx).rows() {
                    let kind = if item.kind == "pull" {
                        "pull"
                    } else {
                        "ticket"
                    };
                    sources.push((
                        format!("{kind}:{}", item.label()),
                        format!("{} {}", item.label(), item.title),
                    ));
                }
            }
        }
        let kinds = self.kinds.clone();
        self.form.update(cx, |form, cx| {
            form.set_kinds(kinds, cx);
            form.open_new(sources, window, cx)
        });
    }

    /// Opens what a source names: a session its page, a pull request or a ticket its detail.
    fn open_source(
        &mut self,
        kind: &str,
        value: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (project, kind, value) = (self.project.clone(), kind.to_owned(), value.to_owned());
        if self.owner.project().is_none() && kind != "session" {
            return;
        }
        self.shell
            .update(cx, |shell, cx| match kind.as_str() {
                "session" => shell.open(Selection::Session(value), window, cx),
                "pull" | "ticket" => shell.open_item_of(&project, &kind, &value, window, cx),
                _ => {}
            })
            .ok();
    }

    /// Unfolds the row of `id`, whatever filters were chosen: a step's `filed as M-230` asks it.
    pub fn reveal(&mut self, id: &str, cx: &mut Context<Self>) {
        self.started = true;
        self.session = None;
        self.show_entry(id, cx);
        self.read(cx);
    }

    /// Unfolds the row of `id`, as a link to another entry asks.
    fn show_entry(&mut self, id: &str, cx: &mut Context<Self>) {
        self.open.insert(id.to_owned());
        if self.entry(id).is_none() {
            // Out of the filters: the list is read again without them.
            self.kind = None;
            self.author = 0;
            self.scope = 2;
            self.session = None;
            self.read(cx);
        }
        cx.notify();
    }

    fn toggle_revisions(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.revisions_open.remove(id) {
            self.revisions_open.insert(id.to_owned());
            if !self.revisions.contains_key(id) {
                self.ask(
                    "memory.show",
                    json!({"id": id}),
                    Then::Shown { id: id.to_owned() },
                    cx,
                );
            }
        }
        cx.notify();
    }

    fn make_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.typed.is_some() {
            return;
        }
        let search = line_field("Search the titles, bodies and fields", window, cx);
        let since = line_field("2026-11-01", window, cx);
        let until = line_field("2026-11-30", window, cx);
        let ticket = line_field("#212", window, cx);
        let file = line_field("src/upload", window, cx);
        let subscriptions = [&search, &since, &until, &ticket, &file]
            .into_iter()
            .map(|field| {
                cx.subscribe(field, |this, _, event, cx| {
                    if matches!(event, InputEvent::Change) {
                        this.read(cx);
                    }
                })
            })
            .collect();
        self.typed = Some(Typed {
            search,
            since,
            until,
            ticket,
            file,
            _subscriptions: subscriptions,
        });
    }
}

// What it draws.

impl MemoryTab {
    /// The entries read, every page so far: the daemon kept those the filters keep.
    fn shown(&self) -> Vec<Entry> {
        self.entries().to_vec()
    }

    fn filters(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let this = cx.entity().downgrade();
        let scope = Segmented::new("memory-scope", "Scope", SCOPES, self.scope).on_choose({
            let this = this.clone();
            move |at, _, cx| {
                this.update(cx, |tab, cx| {
                    tab.scope = at;
                    tab.read(cx);
                    cx.notify();
                })
                .ok();
            }
        });
        let kinds = std::iter::once(SelectOption::new("all", "All types")).chain(
            self.kinds
                .iter()
                .map(|kind| SelectOption::new(kind.name.clone(), kind.name.clone())),
        );
        let chosen_kind = self
            .kind
            .as_ref()
            .and_then(|kind| self.kinds.iter().position(|k| k.name == *kind))
            .map_or(0, |at| at + 1);
        let names: Vec<String> = self.kinds.iter().map(|kind| kind.name.clone()).collect();
        let kind = Select::new("memory-type-filter", kinds, chosen_kind)
            .fit()
            .on_choose({
                let this = this.clone();
                move |at, _, cx| {
                    let kind = at.checked_sub(1).and_then(|at| names.get(at).cloned());
                    this.update(cx, |tab, cx| {
                        tab.kind = kind;
                        tab.read(cx);
                        cx.notify();
                    })
                    .ok();
                }
            });
        let author = Select::new(
            "memory-author-filter",
            AUTHORS.map(|(key, title)| SelectOption::new(key, title)),
            self.author,
        )
        .fit()
        .on_choose({
            let this = this.clone();
            move |at, _, cx| {
                this.update(cx, |tab, cx| {
                    tab.author = at;
                    tab.read(cx);
                    cx.notify();
                })
                .ok();
            }
        });
        let labelled = |id: &'static str, label: &'static str, control: AnyElement| {
            div()
                .flex()
                .items_center()
                .gap(space::SM)
                .child(
                    div()
                        .id(id)
                        .reads(label)
                        .text_size(px(13.))
                        .text_color(p.mute)
                        .child(label)
                        .test_support(),
                )
                .child(control)
        };
        let Some(typed) = &self.typed else {
            return div().into_any_element();
        };
        let short = |id: &'static str, label: &'static str, input: &Entity<InputState>| {
            div().w(px(150.)).child(Field::new(
                id,
                label,
                boxed(
                    ElementId::Name(format!("{id}-box").into()),
                    Input::new(input),
                    cx,
                ),
            ))
        };
        let session = presence_of(
            "memory-session-filter-block",
            self.session
                .as_ref()
                .map(|(_, title)| SharedString::from(format!("Noted in {title}"))),
            {
                let this = this.clone();
                move |said| {
                    div()
                        .flex()
                        .items_center()
                        .gap(space::SM)
                        .child(
                            div()
                                .id("memory-session-filter")
                                .reads(said.clone())
                                .text_size(px(13.))
                                .child(said)
                                .test_support(),
                        )
                        .child(
                            Button::quiet("memory-session-filter-clear", "Show all").on_click(
                                move |_, _, cx| {
                                    this.update(cx, |tab, cx| {
                                        tab.session = None;
                                        tab.read(cx);
                                        cx.notify();
                                    })
                                    .ok();
                                },
                            ),
                        )
                        .into_any_element()
                }
            },
        )
        .space(space::MD);
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_end()
                    .gap(space::LG)
                    // A bot's own memory is one scope.
                    .when(self.owner.project().is_some(), |row| row.child(scope))
                    .child(labelled(
                        "memory-type-filter-label",
                        "Type",
                        kind.into_any_element(),
                    ))
                    .child(labelled(
                        "memory-author-filter-label",
                        "Author",
                        author.into_any_element(),
                    ))
                    .child(
                        div().w(px(240.)).child(
                            SearchField::new("memory-search", &typed.search, "Search the memory")
                                .placeholder("Search the titles, bodies and fields"),
                        ),
                    ),
            )
            .child(spaced(
                space::MD,
                div()
                    .flex()
                    .flex_wrap()
                    .items_end()
                    .gap(space::LG)
                    .child(short("memory-since", "Since", &typed.since))
                    .child(short("memory-until", "Until", &typed.until))
                    .child(short(
                        "memory-ticket",
                        "Ticket or pull request",
                        &typed.ticket,
                    ))
                    .child(short("memory-file", "File or folder", &typed.file)),
            ))
            .child(session)
            .into_any_element()
    }

    fn menu(&mut self, entry: &Entry, cx: &mut Context<Self>) -> Entity<Menu> {
        let id = entry.id.clone();
        let movable = !entry.recorded();
        let global = entry.global();
        if let Some(menu) = self.menus.get(&id) {
            return menu.clone();
        }
        let this = cx.entity().downgrade();
        let menu = cx.new(|cx| {
            let menu_id = ElementId::Name(format!("memory-entry-{id}-more").into());
            let mut menu = Menu::new(menu_id, "More", cx);
            if movable {
                let (this, id) = (this.clone(), id.clone());
                let label = if global {
                    "Move to a project…"
                } else {
                    "Move to global…"
                };
                menu = menu.entry(
                    "memory-entry-move",
                    label,
                    Some(Icon::Change),
                    move |_, cx| {
                        this.update(cx, |tab, cx| tab.move_entry(&id, cx)).ok();
                    },
                );
            }
            menu = menu.entry("memory-entry-copy", "Copy to my rules", Some(Icon::Copy), {
                let (this, id) = (this.clone(), id.clone());
                move |_, cx| {
                    this.update(cx, |tab, cx| tab.copy_to_rules(&id, cx)).ok();
                }
            });
            menu.danger("memory-entry-remove", "Remove…", {
                let (this, id) = (this.clone(), id.clone());
                move |_, cx| {
                    this.update(cx, |tab, cx| {
                        tab.removing = Some(id.clone());
                        cx.notify();
                    })
                    .ok();
                }
            })
        });
        self.menus.insert(id, menu.clone());
        menu
    }

    /// What a source says, by its kind.
    fn source_said(kind: &str) -> (&'static str, Icon) {
        match kind {
            "session" => ("Session", crate::glyphs::AGENTS),
            "pull" => ("Pull request", crate::glyphs::PULL_REQUEST),
            "ticket" => ("Ticket", crate::glyphs::TICKET),
            "commit" => ("Commit", Icon::Branch),
            "file" => ("File", Icon::File),
            "message" => ("Your message", Icon::Text),
            "request" => ("Request", Icon::Key),
            _ => ("Source", Icon::Text),
        }
    }

    /// The entry whole, under its row: its body, its fields, its files, its sources and links,
    /// its revisions folded, and its actions.
    fn detail(&mut self, entry: &Entry, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let row = format!("memory-entry-{}", entry.id);
        let part = |name: &str| ElementId::Name(format!("{row}-{name}").into());
        let this = cx.entity().downgrade();
        let mut column = div()
            .min_w_0()
            .flex()
            .flex_col()
            .pt(space::SM)
            .pb(space::MD)
            .px(space::LG);
        if !entry.body.trim().is_empty() {
            let said = SharedString::from(entry.body.clone());
            column = column.child(
                div()
                    .id(part("body"))
                    .w_full()
                    .min_w_0()
                    .reads(said.clone())
                    .text_size(px(13.))
                    .line_height(px(20.))
                    .whitespace_normal()
                    .child(said)
                    .test_support(),
            );
        }
        for (name, value) in &entry.fields {
            let said = SharedString::from(value.clone());
            column = column.child(
                div()
                    .pt(space::SM)
                    .flex()
                    .gap(space::MD)
                    .child(
                        div()
                            .w(px(112.))
                            .flex_none()
                            .text_size(px(12.5))
                            .text_color(p.faint)
                            .child(SharedString::from(field_label(name))),
                    )
                    .child(
                        div()
                            .id(part(&format!("field-{name}")))
                            .reads(said.clone())
                            .flex_1()
                            .min_w_0()
                            .text_size(px(13.))
                            .line_height(px(20.))
                            .child(said)
                            .test_support(),
                    ),
            );
        }
        let mut lines: Vec<AnyElement> = Vec::new();
        for (at, (repository, path)) in entry.files.iter().enumerate() {
            let shown = match repository.as_str() {
                "." | "" => path.clone(),
                repository => format!("{repository}/{path}"),
            };
            lines.push(
                LabelledLine::new(
                    part(&format!("file-{at}")),
                    Icon::File,
                    "File",
                    shown.clone(),
                )
                .child(SharedString::from(shown))
                .into_any_element(),
            );
        }
        for (at, (kind, value)) in entry.sources.iter().enumerate() {
            let (label, glyph) = Self::source_said(kind);
            let shown = match kind.as_str() {
                "session" => entry
                    .noted
                    .iter()
                    .find(|noted| noted.session.as_deref() == Some(value))
                    .and_then(|noted| noted.title.clone())
                    .unwrap_or_else(|| value.clone()),
                _ => value.clone(),
            };
            let mut line =
                LabelledLine::new(part(&format!("source-{at}")), glyph, label, shown.clone())
                    .child(SharedString::from(shown));
            if matches!(kind.as_str(), "session" | "pull" | "ticket") {
                let (this, kind, value) = (this.clone(), kind.clone(), value.clone());
                line = line.on_click(move |_, window, cx| {
                    this.update(cx, |tab, cx| tab.open_source(&kind, &value, window, cx))
                        .ok();
                });
            }
            lines.push(line.into_any_element());
        }
        for (at, (kind, other, way)) in entry.links.iter().enumerate() {
            let label = match (kind.as_str(), way.as_str()) {
                ("replaces", "to") => "Replaces",
                ("replaces", _) => "Replaced by",
                _ => "Related",
            };
            let (this, other_id) = (this.clone(), other.clone());
            lines.push(
                LabelledLine::new(
                    part(&format!("link-{at}")),
                    Icon::Unlink,
                    label,
                    other.clone(),
                )
                .child(SharedString::from(other.clone()))
                .on_click(move |_, _, cx| {
                    this.update(cx, |tab, cx| tab.show_entry(&other_id, cx))
                        .ok();
                })
                .into_any_element(),
            );
        }
        if !lines.is_empty() {
            column = column.child(spaced(space::SM, gpui_design_system::lines_block(lines)));
        }
        let noted: Vec<String> = entry
            .noted
            .iter()
            .filter_map(|noted| noted.title.clone())
            .collect();
        if entry.by == "writer" {
            let said = SharedString::from(match noted.is_empty() {
                true => "Filed by the memory writer".to_owned(),
                false => format!(
                    "Filed by the memory writer from a note of {}",
                    noted.join(", ")
                ),
            });
            column = column.child(
                div()
                    .id(part("noted"))
                    .reads(said.clone())
                    .pt(space::SM)
                    .text_size(px(12.5))
                    .text_color(p.mute)
                    .child(said)
                    .test_support(),
            );
        }
        // Its revisions, folded: read when first unfolded.
        if entry.updated_at > entry.written_at || entry.corrected {
            let open = self.revisions_open.contains(&entry.id);
            let revisions = self.revisions.get(&entry.id).cloned().unwrap_or_default();
            let body = revisions.iter().enumerate().fold(
                div().flex().flex_col(),
                |column, (at, revision)| {
                    let said = SharedString::from(format!(
                        "{} · {}",
                        crate::session::said_at(revision["at"].as_u64().unwrap_or_default()),
                        revision["title"].as_str().unwrap_or_default()
                    ));
                    column.child(
                        div()
                            .id(part(&format!("revision-{at}")))
                            .reads(said.clone())
                            .py(space::XS)
                            .text_size(px(12.5))
                            .text_color(p.mute)
                            .child(said)
                            .test_support(),
                    )
                },
            );
            let id = entry.id.clone();
            column = column.child(spaced(
                space::SM,
                Disclosure::new(part("revisions"), "Revisions", open)
                    .summary(match revisions.len() {
                        0 => "What it said before".to_owned(),
                        count => super::counted(count, "revision", "revisions"),
                    })
                    .body(body)
                    .on_toggle({
                        let this = this.clone();
                        move |_, _, cx| {
                            this.update(cx, |tab, cx| tab.toggle_revisions(&id, cx))
                                .ok();
                        }
                    }),
            ));
        }
        // Its actions: Pin and Edit, the rest in its menu.
        let pinned = self.pinned(entry);
        let menu = self.menu(entry, cx);
        let id = entry.id.clone();
        let actions = div()
            .flex()
            .items_center()
            .gap(space::SM)
            .child(
                Button::secondary(part("pin"), if pinned { "Unpin" } else { "Pin" }).on_click({
                    let (this, id) = (this.clone(), id.clone());
                    move |_, _, cx| {
                        this.update(cx, |tab, cx| tab.pin(&id, cx)).ok();
                    }
                }),
            )
            .children((!entry.recorded()).then(|| {
                let (this, id) = (this.clone(), id.clone());
                let waits = self.form.read(cx).unread.is_awaited(&id, cx);
                Button::secondary(part("edit"), if waits { OPENING } else { "Edit" })
                    .disabled(waits)
                    .on_click(move |_, window, cx| {
                        this.update(cx, |tab, cx| tab.edit(&id, window, cx)).ok();
                    })
            }))
            .child(menu);
        let _ = window;
        column.child(spaced(space::MD, actions)).into_any_element()
    }

    fn row(&mut self, entry: &Entry, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let id = format!("memory-entry-{}", entry.id);
        let open = self.open.contains(&entry.id);
        let mut tags = vec![entry.kind.clone()];
        if entry.global() {
            tags.push("Global".to_owned());
        }
        let pinned = self.pinned(entry);
        for mark in entry.marks() {
            if mark != "pinned" {
                tags.push(mark.to_owned());
            }
        }
        if pinned {
            tags.push("pinned".to_owned());
        }
        let line = format!("{} · {}", crate::session::clock(entry.at), entry.author());
        let entry_id = entry.id.clone();
        let mut row = gpui_design_system::ListRow::new(
            ElementId::Name(id.clone().into()),
            SharedString::from(entry.title.clone()),
        )
        .line(SharedString::from(line))
        .on_click(cx.listener(move |tab, _, _, cx| tab.toggle(&entry_id, cx)));
        for tag in tags {
            row = row.tag(tag);
        }
        let waits = self.form.read(cx).unread.is_awaited(&entry.id, cx);
        row = said_opening(row, waits);
        let detail = self.detail(entry, window, cx);
        // The kit's card: the row, then the entry whole as a block that unfolds with its line.
        // Named for the tests and the guard of the texts that leave their card.
        div()
            .id(ElementId::Name(format!("{id}-card").into()))
            .child(
                Card::new().child(row).block(
                    Block::new()
                        .present(ElementId::Name(format!("{id}-detail").into()), open)
                        .child(detail),
                ),
            )
            .test_support()
            .into_any_element()
    }

    fn list(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (now, reduce) = (cx.background_executor().now(), cx.reduce_motion());
        let shown = self.shown();
        // The days shown before stay while their last rows fold away.
        let mut days: Vec<String> = self
            .rows
            .groups()
            .filter(|group| group.rows().next().is_some())
            .map(|group| group.group.clone())
            .collect();
        for entry in &shown {
            let (key, date) = day_of(entry.at);
            self.days.insert(key.clone(), date);
            if !days.contains(&key) {
                days.push(key);
            }
        }
        // The newest day first.
        days.sort_by(|a, b| b.cmp(a));
        if self.read.is_some() {
            self.rows.sync(
                days,
                shown
                    .into_iter()
                    .map(|entry| (entry.id.clone(), day_of(entry.at).0, entry)),
                now,
                reduce,
            );
        }
        let groups: Vec<DayRows> = self
            .rows
            .groups()
            .map(|group| {
                (
                    group.group.clone(),
                    group.len(),
                    group
                        .rows()
                        .map(|row| (row.key.to_owned(), row.placement, row.value.clone()))
                        .collect(),
                )
            })
            .collect();
        let mut column = div().flex().flex_col();
        for (day, count, rows) in groups {
            let mut items = div().flex().flex_col().gap(space::SM).pt(space::SM);
            for (key, placement, entry) in rows {
                let row = self.row(&entry, window, cx);
                items = items.child(
                    Item::new(
                        ElementId::Name(format!("memory-entry-item-{key}").into()),
                        placement,
                        row,
                    )
                    .gap(space::SM),
                );
            }
            let title = self.days.get(&day).cloned().unwrap_or_else(|| day.clone());
            let open = !self.folded_days.contains(&day);
            let this = cx.entity().downgrade();
            let toggled = day.clone();
            column = column.child(
                Group::new(
                    ElementId::Name(format!("memory-day-{day}").into()),
                    title,
                    count,
                )
                .open(open)
                .on_toggle(move |open, _, cx| {
                    let toggled = toggled.clone();
                    this.update(cx, |tab, cx| {
                        if open {
                            tab.folded_days.remove(&toggled);
                        } else {
                            tab.folded_days.insert(toggled);
                        }
                        cx.notify();
                    })
                    .ok();
                })
                .child(items),
            );
        }
        column.into_any_element()
    }

    /// What the empty list says: nothing yet, or nothing for what was searched.
    fn none_said(&self, cx: &App) -> Option<String> {
        let read = matches!(&self.read, Some(Ok(_)));
        if !read || !self.shown().is_empty() {
            return None;
        }
        let mut searched = Vec::new();
        if let Some(words) = self.words(cx) {
            searched.push(format!("\"{words}\""));
        }
        let typed = [
            ("since", self.typed_text(|t| &t.since, cx)),
            ("until", self.typed_text(|t| &t.until, cx)),
            ("ticket", self.typed_text(|t| &t.ticket, cx)),
            ("file", self.typed_text(|t| &t.file, cx)),
        ];
        for (name, text) in typed {
            if let Some(text) = text {
                searched.push(format!("{name} {text}"));
            }
        }
        if let Some(kind) = &self.kind {
            searched.push(format!("type {kind}"));
        }
        if self.author > 0 {
            searched.push(format!("by {}", AUTHORS[self.author].1));
        }
        if let Some((_, title)) = &self.session {
            searched.push(format!("noted in {title}"));
        }
        Some(match searched.is_empty() {
            true => "No entry yet. Flottille records what happens here as it happens, and the \
                     memory writer files what the agents note."
                .to_owned(),
            false => format!("Nothing found for {}.", searched.join(", ")),
        })
    }
}

impl MemoryTab {
    /// A bot's notes the memory writer has not filed yet, why when a batch failed, and File now:
    /// the line unfolds while some wait, its count fades to its new words, its reason unfolds.
    fn waiting_line(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let (count, why) = self.waiting.clone();
        let line = div()
            .flex()
            .items_center()
            .gap(space::MD)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(changing(
                        "memory-bot-notes-waiting-change",
                        SharedString::from(counted(
                            count,
                            "note waiting to be filed",
                            "notes waiting to be filed",
                        )),
                        |said| {
                            div()
                                .id("memory-bot-notes-waiting")
                                .reads(said.clone())
                                .text_size(px(13.))
                                .child(said)
                                .test_support()
                                .into_any_element()
                        },
                    ))
                    .child(
                        presence_of(
                            "memory-bot-notes-why-block",
                            why.map(SharedString::from),
                            move |said| {
                                div()
                                    .id("memory-bot-notes-why")
                                    .reads(said.clone())
                                    .text_size(px(12.5))
                                    .text_color(p.mute)
                                    .child(said)
                                    .test_support()
                                    .into_any_element()
                            },
                        )
                        .space(space::XS),
                    )
                    .child(
                        div()
                            .id("memory-bot-file-now-said")
                            .pt(space::XS)
                            .reads(FILE_NOW_ALL)
                            .text_size(px(12.5))
                            .text_color(p.mute)
                            .child(FILE_NOW_ALL)
                            .test_support(),
                    ),
            )
            .child(
                Button::secondary("memory-bot-file-now", "File now")
                    .disabled(self.filing)
                    .on_click(cx.listener(|this, _, _, cx| this.file_now(cx))),
            );
        presence(
            "memory-bot-notes-block",
            self.owner.bot().is_some() && count > 0,
            line,
        )
        .space(space::XL)
        .into_any_element()
    }
}

impl Render for MemoryTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.ensure(cx);
        self.make_typed(window, cx);
        // Every page's count, as the daemon says it, not the rows read so far.
        let count = self.total.unwrap_or(self.shown().len() as u64);
        let sentence = match &self.owner {
            Owner::Project(_) => {
                "What happened in this project and why, each dated: what Flottille recorded, \
                 what the memory writer filed from the agents' notes, and your own entries. The \
                 global ones are read in every project."
            }
            Owner::Bot { .. } => {
                "What this bot keeps of how it works for you, each dated: what the memory \
                 writer filed from its notes, and your own entries. Only this bot reads them."
            }
        };
        let header = Section::new("memory-entries", "Memory")
            .count(count.to_string())
            .sentence(sentence)
            .action(
                Button::secondary("memory-new", "New entry")
                    .leading(Icon::Plus)
                    .on_click(cx.listener(|tab, _, window, cx| tab.new_entry(window, cx))),
            )
            .child(self.filters(cx));
        let failed = match &self.read {
            Some(Err(why)) => Some(SharedString::from(why.clone())),
            _ => None,
        };
        let waiting = self.waiting_line(cx);
        let list = self.list(window, cx);
        let none = self.none_said(cx).map(SharedString::from);
        let more = div().flex().justify_center().child(
            Button::quiet("memory-more", "Show more")
                .disabled(self.loading_more)
                .on_click(cx.listener(|tab, _, _, cx| tab.load_more(cx))),
        );
        let content = div()
            .flex()
            .flex_col()
            .child(list)
            .child(presence("memory-more-block", self.has_more(), more).space(space::MD))
            .child(
                presence_of("memory-none-block", none, |said| {
                    EmptyLine::new("memory-none", Icon::Text, said).into_any_element()
                })
                .space(space::MD),
            )
            .child(crate::commands::problem_line(
                "memory-problem",
                failed,
                space::MD,
                cx,
            ));
        let (this, again) = (cx.entity().downgrade(), cx.entity().downgrade());
        let removing = self
            .removing
            .as_ref()
            .and_then(|id| self.entry(id))
            .map_or_else(String::new, |entry| entry.title.clone());
        let confirm = crate::dialogs::confirm(
            "memory-remove-confirm",
            format!("Remove the entry {removing}?"),
            self.removing.is_some(),
            cx,
        )
        .sentence("It is deleted with its revisions: no session recalls it any more.")
        .action("Remove entry")
        .on_confirm(move |_, cx| {
            this.update(cx, |tab, cx| tab.remove(cx)).ok();
        })
        .on_cancel(move |_, cx| {
            again
                .update(cx, |tab, cx| {
                    tab.removing = None;
                    cx.notify();
                })
                .ok();
        });
        div()
            .id("memory-tab")
            .flex()
            .flex_col()
            .child(enter("enter-memory-tab-header", 0, header))
            .child(waiting)
            .child(div().pt(space::XL).child(enter(
                "enter-memory-tab-list",
                1,
                awaiting(
                    "memory-awaiting",
                    self.read.is_none(),
                    Skeleton::new("memory-skeleton").h(px(120.)),
                    content,
                ),
            )))
            .child(self.form.clone())
            .child(self.mover.clone())
            .child(confirm)
    }
}

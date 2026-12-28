//! The memory's tab of Settings (`docs/memory.md`, "In the window"): the switch "Keep the memory of
//! the work" at its top; what a session is given (the digest's size); how long it is kept; the
//! memory writer (its model, the notes waiting, why, and File now); the types (New type, Edit,
//! Retire); the global entries, each saying whether the hub has it. Every value is edited in a
//! dialog (rule 13), opened over Settings by the window's host. The window writes nothing
//! itself: each change is the daemon's (`memory.set`, `memory.file_now`, `memory.type_set`,
//! `memory.type_retire`), and the tab shows what the daemon says next.
//!
//! What moves: the sections enter one after the other, and fold away with the switch; the line of
//! the notes waiting, a refusal under a field, the notice of a model Flottille picked unfold and
//! fold away; a type or a global entry unfolds into its list and folds away from it; a value
//! changed fades in where the former one was; every button and row fades its hover.

use std::collections::HashMap;

use gpui_design_system::{
    Button, Card, Chosen, EmptyLine, Field, Icon, ListCard, ListRow, Listing, Menu, Modal,
    ModelChoice, RadioChoices, Section, Skeleton, Switch, Toast, Type as _, awaiting, changing,
    enter, palette, presence, presence_of, space, toast,
};
use gpui_kit::base::input::InputState;
use gpui_kit::{
    AnyElement, App, Context, ElementId, Entity, FocusHandle, Focusable as _, InteractiveElement,
    IntoElement, ParentElement, Render, SharedString, Styled, TestSupportExt as _, Window, div, px,
};
use serde_json::{Value, json};

use super::{Entry, Kind, counted, entries_of, kinds_of};
use crate::a11y::Told as _;
use crate::actions::Command;
use crate::commands::{ShellOf, boxed, line_field, menu_of, perform_later, spaced, stack};
use crate::modals::Modals;
use crate::opening::{For, OPENING, Opened, Unread, said_opening};
use crate::providers::{Providers, next_read};

/// The ids of its dialogs in the window's host.
pub const KEEP_MODAL: &str = "memory-keep-form";
pub const GIVEN_MODAL: &str = "memory-given-form";
pub const TYPE_MODAL: &str = "memory-type-form";

/// What the switch says under its label.
pub const SWITCH_HINT: &str = "Flottille records what happens in each project, agents note the \
     why of their choices, and a session starts with a few lines of it. Nothing waits for you: \
     you correct, move or remove what is wrong.";

/// What the memory writer's choice says of its cost.
pub const WRITER_COST: &str = "Each turn that noted something is filed by a run of this model, \
     on your own quota.";

/// An element's id made of words.
fn named(id: String) -> ElementId {
    ElementId::Name(id.into())
}

/// What the daemon's answers to the tab's requests lead to.
#[derive(Clone, Debug, PartialEq)]
pub enum Then {
    /// `memory.settings`, the read `asked`.
    Settings { asked: u64 },
    /// `memory.notes`.
    Notes { asked: u64 },
    /// `memory.types`.
    Types { asked: u64 },
    /// `memory.list` of the global entries: the first page, or the next after `more`.
    Global { asked: u64, more: bool },
    /// `memory.set` of `what` (`on`, `writer`, `keep`, `digest`).
    Set(For<&'static str>),
    /// `memory.file_now`.
    Filed,
    /// `memory.type_set` of the type named.
    TypeSaved { asked: For<String>, added: bool },
    /// `memory.type_retire` of `name`.
    TypeRetired { name: String },
}

/// The fields of the dialog of how long it is kept.
struct KeepFields {
    recorded: Entity<InputState>,
    written: Entity<InputState>,
    entries: Entity<InputState>,
    notes: Entity<InputState>,
}

/// The fields of a type's dialog.
struct TypeFields {
    name: Entity<InputState>,
    when: Entity<InputState>,
    fields: Entity<InputState>,
}

pub struct MemorySettings {
    shell: ShellOf,
    modals: Entity<Modals>,
    providers: Providers,
    /// Read the first time the tab is shown.
    started: bool,
    asked: u64,
    /// `memory.settings`, once answered.
    settings: Option<Result<Value, String>>,
    /// What the switch was asked to become, until the daemon says it.
    switching: Option<bool>,
    writer_pending: bool,
    notes_asked: u64,
    /// `memory.notes`, once answered.
    notes: Option<Value>,
    filing: bool,
    types_asked: u64,
    kinds: Option<Vec<Kind>>,
    type_rows: Listing<Kind>,
    menus: HashMap<String, Entity<Menu>>,
    global_asked: u64,
    /// The global entries' next page, while one remains, and how many there are in all.
    global_cursor: Option<String>,
    global_total: Option<u64>,
    global_loading: bool,
    global: Option<Vec<Entry>>,
    global_rows: Listing<Entry>,
    /// What was saved and is not read again, on which Edit waits: `keep` and `digest`, and the
    /// types.
    unread: Unread,
    unread_types: Unread,
    keep_form: Opened,
    keep_fields: Option<KeepFields>,
    keep_problem: Option<SharedString>,
    given_form: Opened,
    given_field: Option<Entity<InputState>>,
    given_problem: Option<SharedString>,
    type_form: Opened,
    /// The type edited; none for a new one.
    type_editing: Option<Kind>,
    type_fields: Option<TypeFields>,
    type_writers: usize,
    type_scopes: usize,
    type_problem: Option<SharedString>,
    /// The type asked to be retired.
    retiring: Option<String>,
}

/// The writers a type of the user's may have, as the dialog offers them.
const WRITERS: [(&str, &str, &str); 2] = [
    (
        "agents",
        "Agents and you",
        "Filed by the memory writer from the agents' notes, or written by you.",
    ),
    ("user", "You alone", "Only you write entries of it."),
];

/// The scopes a type may take, as the dialog offers them.
const SCOPES: [(&str, &str, &str); 3] = [
    (
        "both",
        "A project or global",
        "Kept in a project, or about you in every project.",
    ),
    ("project", "A project", "Kept with the project it is about."),
    (
        "global",
        "Global",
        "About you, read in every project; it names none.",
    ),
];

impl MemorySettings {
    pub fn new(shell: ShellOf, modals: Entity<Modals>) -> Self {
        let unread = Unread::of(&shell, "memory/settings");
        let unread_types = Unread::of(&shell, "memory/types");
        Self {
            shell,
            modals,
            providers: Providers::default(),
            started: false,
            asked: 0,
            settings: None,
            switching: None,
            writer_pending: false,
            notes_asked: 0,
            notes: None,
            filing: false,
            types_asked: 0,
            kinds: None,
            type_rows: Listing::default(),
            menus: HashMap::new(),
            global_asked: 0,
            global_cursor: None,
            global_total: None,
            global_loading: false,
            global: None,
            global_rows: Listing::default(),
            unread,
            unread_types,
            keep_form: Opened::default(),
            keep_fields: None,
            keep_problem: None,
            given_form: Opened::default(),
            given_field: None,
            given_problem: None,
            type_form: Opened::default(),
            type_editing: None,
            type_fields: None,
            type_writers: 0,
            type_scopes: 0,
            type_problem: None,
            retiring: None,
        }
    }

    /// The providers, as Settings knows them: the writer's model is chosen among theirs.
    pub fn set_providers(&mut self, providers: &Providers, cx: &mut Context<Self>) {
        if self.providers != *providers {
            self.providers = providers.clone();
            cx.notify();
        }
    }

    /// Whether it asked the daemon already ([`Self::ensure`]).
    pub fn is_started(&self) -> bool {
        self.started
    }

    /// Reads it all the first time the tab is shown.
    pub fn ensure(&mut self, cx: &mut Context<Self>) {
        if !self.started {
            self.started = true;
            let this = cx.entity().downgrade();
            cx.defer(move |cx| {
                this.update(cx, |this, cx| this.read(cx)).ok();
            });
        }
    }

    /// Asks the daemon for everything the tab says.
    pub fn read(&mut self, cx: &mut App) {
        self.started = true;
        self.read_settings(cx);
        self.read_notes(cx);
        self.read_types(cx);
        self.read_global(cx);
    }

    fn ask(&self, method: &str, params: Value, then: Then, cx: &mut App) {
        perform_later(
            &self.shell,
            Command::Ask {
                method: method.to_owned(),
                params,
                then: crate::extensions::Then::Memory(super::Then::Settings(then)),
            },
            cx,
        );
    }

    fn read_settings(&mut self, cx: &mut App) {
        self.asked = next_read();
        let asked = self.asked;
        self.ask("memory.settings", json!({}), Then::Settings { asked }, cx);
    }

    fn read_notes(&mut self, cx: &mut App) {
        self.notes_asked += 1;
        let asked = self.notes_asked;
        self.ask("memory.notes", json!({}), Then::Notes { asked }, cx);
    }

    fn read_types(&mut self, cx: &mut App) {
        self.types_asked = next_read();
        let asked = self.types_asked;
        self.ask("memory.types", json!({}), Then::Types { asked }, cx);
    }

    fn read_global(&mut self, cx: &mut App) {
        self.global_asked += 1;
        self.global_loading = false;
        let asked = self.global_asked;
        self.ask(
            "memory.list",
            json!({"scope": "global", "limit": super::tab::PAGE}),
            Then::Global { asked, more: false },
            cx,
        );
    }

    /// Reads the global entries' next page: "Show more", and Settings' scroll reaching it.
    pub fn load_more_global(&mut self, cx: &mut App) {
        let Some(cursor) = self.global_cursor.clone() else {
            return;
        };
        if self.global_loading {
            return;
        }
        self.global_loading = true;
        let asked = self.global_asked;
        self.ask(
            "memory.list",
            json!({"scope": "global", "limit": super::tab::PAGE, "cursor": cursor}),
            Then::Global { asked, more: true },
            cx,
        );
    }

    /// An event of the memory: what it changes is read again, once the tab was shown.
    pub fn changed(&mut self, name: &str, global: bool, cx: &mut Context<Self>) {
        if !self.started {
            return;
        }
        match name {
            "memory.settings_changed" => {
                self.read_settings(cx);
                self.read_notes(cx);
            }
            "memory.noted" | "memory.filed" | "memory.writer_waiting" => self.read_notes(cx),
            "memory.type_changed" => self.read_types(cx),
            "memory.written" | "memory.changed" if global => self.read_global(cx),
            // The hub took one, or one was not shared: what each row says of the hub changes.
            "memory.shared" | "memory.not_shared" => self.read_global(cx),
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
                if asked == self.asked {
                    let known = answer.is_ok();
                    self.settings = Some(answer);
                    if known {
                        self.settings_known(window, cx);
                    }
                    self.switching = None;
                    self.writer_pending = false;
                    cx.notify();
                }
            }
            Then::Notes { asked } => {
                if asked == self.notes_asked
                    && let Ok(notes) = answer
                {
                    self.notes = Some(notes);
                    cx.notify();
                }
            }
            Then::Types { asked } => {
                if asked == self.types_asked
                    && let Ok(answer) = answer
                {
                    let now = kinds_of(&answer);
                    let before = self.kinds.take().unwrap_or_default();
                    // A row's menu is made again when what it offers changed; else it stays, open
                    // as the user may have it.
                    let offers = |kinds: &[Kind], name: &str| {
                        let kind = kinds.iter().find(|kind| kind.name == name);
                        kind.map(can_be_retired)
                    };
                    self.menus
                        .retain(|name, _| offers(&before, name) == offers(&now, name));
                    self.kinds = Some(now);
                    if let Some([name, _]) = self.unread_types.read(asked, cx) {
                        let mut kinds = self.kinds.iter().flatten();
                        if let Some(kind) = kinds.find(|kind| kind.name == name).cloned() {
                            self.open_type(Some(kind), window, cx);
                        }
                    }
                    cx.notify();
                }
            }
            Then::Global { asked, more } => {
                if more {
                    self.global_loading = false;
                }
                if asked == self.global_asked
                    && let Ok(answer) = answer
                {
                    self.global_cursor = answer["cursor"].as_str().map(str::to_owned);
                    if let Some(total) = answer["total"].as_u64() {
                        self.global_total = Some(total);
                    }
                    let mut entries = match (more, self.global.take()) {
                        (true, Some(before)) => before,
                        _ => Vec::new(),
                    };
                    for entry in entries_of(&answer) {
                        if !entries.iter().any(|known| known.id == entry.id) {
                            entries.push(entry);
                        }
                    }
                    self.global = Some(entries);
                    cx.notify();
                }
            }
            Then::Set(asked) => {
                self.switching = None;
                self.writer_pending = false;
                let kept = answer.is_ok();
                let keep = self.keep_form.answered(&asked, kept);
                let given = self.given_form.answered(&asked, kept);
                match answer {
                    Ok(settings) => self.settings = Some(Ok(settings)),
                    Err(why) if keep => self.keep_problem = Some(why.into()),
                    Err(why) if given => self.given_problem = Some(why.into()),
                    Err(why) => {
                        let said = match asked.what {
                            "keep" => "How long the memory is kept was not changed",
                            "digest" => "What a session is given was not changed",
                            "writer" => "The memory writer was not changed",
                            _ => "The memory was not turned on or off",
                        };
                        toast(Toast::failure(said).detail(why), cx)
                    }
                }
                self.read_settings(cx);
                // What the daemon answers a save it kept is what it has now.
                if kept {
                    self.settings_known(window, cx);
                }
                cx.notify();
            }
            Then::Filed => {
                self.filing = false;
                if let Err(why) = answer {
                    toast(Toast::failure("The notes were not filed").detail(why), cx);
                }
                self.read_notes(cx);
                cx.notify();
            }
            Then::TypeSaved { asked, added } => {
                let its = self.type_form.answered(&asked, answer.is_ok());
                let name = asked.what;
                self.read_types(cx);
                match answer {
                    Ok(_) => {
                        let said = match added {
                            true => format!("{name} is a type of the memory"),
                            false => format!("{name} is kept"),
                        };
                        toast(Toast::success(said), cx);
                    }
                    Err(why) if its => self.type_problem = Some(why.into()),
                    Err(why) => toast(
                        Toast::failure(format!("{name} was not kept")).detail(why),
                        cx,
                    ),
                }
                cx.notify();
            }
            Then::TypeRetired { name } => {
                match answer {
                    Ok(_) => {
                        toast(
                            Toast::success(format!("{name} is retired"))
                                .detail("It takes no new entry; its entries stay."),
                            cx,
                        );
                        self.read_types(cx);
                    }
                    Err(why) => {
                        toast(
                            Toast::failure(format!("{name} was not retired")).detail(why),
                            cx,
                        );
                    }
                }
                cx.notify();
            }
        }
    }

    fn said(&self) -> Option<&Value> {
        self.settings.as_ref().and_then(|read| read.as_ref().ok())
    }

    /// How many global entries are read so far, every page.
    pub fn global_len(&self) -> usize {
        self.global.as_ref().map_or(0, Vec::len)
    }

    /// Whether the memory is on on this machine, as the switch shows it.
    pub fn on(&self) -> bool {
        self.switching
            .unwrap_or_else(|| self.said().is_none_or(|said| said["on"] != false))
    }

    /// A field of its dialogs, by the id of its box less `-box`: the tests type in it.
    pub fn input(&self, id: &str) -> Option<Entity<InputState>> {
        let keep = self.keep_fields.as_ref();
        let kind = self.type_fields.as_ref();
        match id {
            "memory-keep-recorded-days" => keep.map(|f| f.recorded.clone()),
            "memory-keep-written-days" => keep.map(|f| f.written.clone()),
            "memory-keep-entries" => keep.map(|f| f.entries.clone()),
            "memory-keep-notes" => keep.map(|f| f.notes.clone()),
            "memory-given-tokens" => self.given_field.clone(),
            "memory-type-name" => kind.map(|f| f.name.clone()),
            "memory-type-when" => kind.map(|f| f.when.clone()),
            "memory-type-fields" => kind.map(|f| f.fields.clone()),
            _ => None,
        }
    }

    fn flip(&mut self, cx: &mut Context<Self>) {
        let on = !self.on();
        self.switching = Some(on);
        self.ask(
            "memory.set",
            json!({"on": on}),
            Then::Set(For::no_form("on")),
            cx,
        );
        cx.notify();
    }

    fn choose_writer(
        &mut self,
        provider: String,
        model: Option<String>,
        effort: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.writer_pending = true;
        self.ask(
            "memory.set",
            json!({"writer": {"provider": provider, "model": model, "effort": effort}}),
            Then::Set(For::no_form("writer")),
            cx,
        );
        cx.notify();
    }

    fn file_now(&mut self, cx: &mut Context<Self>) {
        self.filing = true;
        self.ask("memory.file_now", json!({}), Then::Filed, cx);
        cx.notify();
    }

    // The dialogs.

    pub fn keep_is_open(&self) -> bool {
        self.keep_form.is_open()
    }

    pub fn given_is_open(&self) -> bool {
        self.given_form.is_open()
    }

    pub fn type_is_open(&self) -> bool {
        self.type_form.is_open()
    }

    pub fn keep_focus(&self, cx: &App) -> Option<FocusHandle> {
        Some(
            self.keep_fields
                .as_ref()?
                .recorded
                .read(cx)
                .focus_handle(cx),
        )
    }

    pub fn given_focus(&self, cx: &App) -> Option<FocusHandle> {
        Some(self.given_field.as_ref()?.read(cx).focus_handle(cx))
    }

    pub fn type_focus(&self, cx: &App) -> Option<FocusHandle> {
        let fields = self.type_fields.as_ref()?;
        let first = match self.type_editing {
            Some(_) => &fields.when,
            None => &fields.name,
        };
        Some(first.read(cx).focus_handle(cx))
    }

    fn set(field: &Entity<InputState>, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        field.update(cx, |field, cx| field.set_value(text, window, cx));
    }

    fn typed(field: &Entity<InputState>, cx: &App) -> String {
        field.read(cx).value().trim().to_owned()
    }

    fn keep(&self) -> Value {
        self.said()
            .map(|said| said["keep"].clone())
            .unwrap_or(Value::Null)
    }

    /// The settings held are the last asked: a dialog asked while they were being saved opens.
    fn settings_known(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self
            .unread
            .read(self.asked, cx)
            .as_ref()
            .map(|[what, _]| what.as_str())
        {
            Some("keep") => self.open_keep(window, cx),
            Some(_) => self.open_given(window, cx),
            None => {}
        }
    }

    /// Edit on `what` of the settings, which says that it waits.
    fn edit_button(&self, id: &'static str, what: &str, cx: &App) -> Button {
        let waits = self.unread.is_awaited(what, cx);
        Button::secondary(id, if waits { OPENING } else { "Edit" })
            .disabled(self.settings.is_none() || waits)
    }

    /// Nothing asked before opens over the dialog asked now.
    fn forget_asked(&mut self, cx: &mut Context<Self>) {
        self.unread.forget(cx);
        self.unread_types.forget(cx);
    }

    /// Opens how long the memory keeps what it holds, its fields made as it opens.
    /// Saved and not read again yet, it opens once it is: filled with what it was, it would be
    /// saved back so. So do the two others.
    pub fn open_keep(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.forget_asked(cx);
        if self.unread.waits("keep", cx) {
            self.read_settings(cx);
            return;
        }
        if self.keep_fields.is_none() {
            self.keep_fields = Some(KeepFields {
                recorded: line_field("365", window, cx),
                written: line_field("until removed", window, cx),
                entries: line_field("20000", window, cx),
                notes: line_field("20", window, cx),
            });
        }
        let keep = self.keep();
        let number = |key: &str| keep[key].as_u64().map(|n| n.to_string());
        let fields = self.keep_fields.as_ref().expect("made above");
        let values = [
            (fields.recorded.clone(), number("recorded_days")),
            (fields.written.clone(), number("written_days")),
            (fields.entries.clone(), number("entries")),
            (fields.notes.clone(), number("notes")),
        ];
        for (field, value) in values {
            Self::set(&field, value.as_deref().unwrap_or_default(), window, cx);
        }
        self.keep_problem = None;
        self.keep_form.open(());
        self.modals
            .update(cx, |modals, cx| modals.open(KEEP_MODAL, cx));
        cx.notify();
    }

    fn save_keep(&mut self, cx: &mut Context<Self>) {
        let Some(fields) = &self.keep_fields else {
            return;
        };
        let mut keep = serde_json::Map::new();
        let read = [
            ("recorded_days", &fields.recorded, "Recorded entries"),
            ("written_days", &fields.written, "Written entries"),
            ("entries", &fields.entries, "Entries per project"),
            ("notes", &fields.notes, "Notes per session"),
        ];
        for (key, field, label) in read {
            let typed = Self::typed(field, cx);
            if key == "written_days" && typed.is_empty() {
                // Empty: until the user removes them.
                keep.insert(key.to_owned(), json!(0));
                continue;
            }
            match typed.replace([',', ' '], "").parse::<u64>() {
                Ok(value) => {
                    keep.insert(key.to_owned(), json!(value));
                }
                Err(_) => {
                    self.keep_problem = Some(format!("{label}: a whole number.").into());
                    cx.notify();
                    return;
                }
            }
        }
        let asked = self.keep_form.ask("keep");
        self.unread.saving("keep", "keep", &asked, cx);
        self.ask("memory.set", json!({"keep": keep}), Then::Set(asked), cx);
        cx.notify();
    }

    /// Opens what a session is given, its field made as it opens.
    pub fn open_given(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.forget_asked(cx);
        if self.unread.waits("digest", cx) {
            self.read_settings(cx);
            return;
        }
        if self.given_field.is_none() {
            self.given_field = Some(line_field("600", window, cx));
        }
        let tokens = self
            .said()
            .and_then(|said| said["digest"].as_u64())
            .unwrap_or(600);
        let field = self.given_field.clone().expect("made above");
        Self::set(&field, &tokens.to_string(), window, cx);
        self.given_problem = None;
        self.given_form.open(());
        self.modals
            .update(cx, |modals, cx| modals.open(GIVEN_MODAL, cx));
        cx.notify();
    }

    fn save_given(&mut self, cx: &mut Context<Self>) {
        let Some(field) = &self.given_field else {
            return;
        };
        let Ok(tokens) = Self::typed(field, cx)
            .replace([',', ' '], "")
            .parse::<u64>()
        else {
            self.given_problem = Some("A whole number of tokens, 0 to 1,500.".into());
            cx.notify();
            return;
        };
        let asked = self.given_form.ask("digest");
        self.unread.saving("digest", "digest", &asked, cx);
        self.ask(
            "memory.set",
            json!({"digest": tokens}),
            Then::Set(asked),
            cx,
        );
        cx.notify();
    }

    /// Opens a type's form, `kind` to edit or a new one, its fields made as it opens.
    pub fn open_type(&mut self, kind: Option<Kind>, window: &mut Window, cx: &mut Context<Self>) {
        self.forget_asked(cx);
        if kind
            .as_ref()
            .is_some_and(|kind| self.unread_types.waits(&kind.name, cx))
        {
            self.read_types(cx);
            return;
        }
        if self.type_fields.is_none() {
            self.type_fields = Some(TypeFields {
                name: line_field("runbook", window, cx),
                when: line_field("How to run an operation by hand, step by step.", window, cx),
                fields: line_field("steps, risks?", window, cx),
            });
        }
        let fields = self.type_fields.as_ref().expect("made above");
        let (name, when, field_names) = (
            fields.name.clone(),
            fields.when.clone(),
            fields.fields.clone(),
        );
        let said_fields = kind
            .as_ref()
            .map(|kind| {
                kind.fields
                    .iter()
                    .map(|(name, required)| match required {
                        true => name.clone(),
                        false => format!("{name}?"),
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default();
        Self::set(
            &name,
            kind.as_ref().map_or("", |kind| kind.name.as_str()),
            window,
            cx,
        );
        Self::set(
            &when,
            kind.as_ref().map_or("", |kind| kind.when.as_str()),
            window,
            cx,
        );
        Self::set(&field_names, &said_fields, window, cx);
        self.type_writers = kind
            .as_ref()
            .and_then(|kind| WRITERS.iter().position(|(key, ..)| *key == kind.writers))
            .unwrap_or(0);
        self.type_scopes = kind
            .as_ref()
            .and_then(|kind| SCOPES.iter().position(|(key, ..)| *key == kind.scopes))
            .unwrap_or(0);
        self.type_editing = kind;
        self.type_problem = None;
        self.type_form.open(());
        self.modals
            .update(cx, |modals, cx| modals.open(TYPE_MODAL, cx));
        cx.notify();
    }

    fn save_type(&mut self, cx: &mut Context<Self>) {
        let Some(fields) = &self.type_fields else {
            return;
        };
        let name = Self::typed(&fields.name, cx);
        let when = Self::typed(&fields.when, cx);
        if name.is_empty() || when.is_empty() {
            return;
        }
        let mut params = json!({"name": name, "when": when});
        // A built-in type keeps its writers, its scopes and its fields: only its sentence is
        // the user's.
        let built_in = self
            .type_editing
            .as_ref()
            .is_some_and(|kind| kind.by == "built-in");
        if !built_in {
            params["writers"] = json!(WRITERS[self.type_writers].0);
            params["scopes"] = json!(SCOPES[self.type_scopes].0);
            let typed = Self::typed(&fields.fields, cx);
            let named: Vec<Value> = typed
                .split(',')
                .map(str::trim)
                .filter(|field| !field.is_empty())
                .map(|field| match field.strip_suffix('?') {
                    Some(optional) => json!({"name": optional.trim(), "required": false}),
                    None => json!({"name": field, "required": true}),
                })
                .collect();
            params["fields"] = json!(named);
        }
        let added = self.type_editing.is_none();
        let asked = self.type_form.ask(name);
        if !added {
            let name = &asked.what;
            self.unread_types.saving(name, name, &asked, cx);
        }
        self.ask(
            "memory.type_set",
            params,
            Then::TypeSaved { asked, added },
            cx,
        );
        cx.notify();
    }

    fn retire(&mut self, cx: &mut Context<Self>) {
        let Some(name) = self.retiring.take() else {
            return;
        };
        self.ask(
            "memory.type_retire",
            json!({"name": name}),
            Then::TypeRetired { name },
            cx,
        );
        cx.notify();
    }

    /// The dialog of how long it is kept, drawn by the window's host.
    pub fn keep_dialog(this: &Entity<Self>, window: &mut Window, cx: &mut App) -> Modal {
        let closed = this.downgrade();
        let open = this.read(cx).keep_form.is_open();
        let modal = crate::dialogs::modal_of(KEEP_MODAL, "How long it is kept", open, this, cx)
            .sentence(
                "This machine's: what the memory drops on its own, about once an hour. A pinned \
                 entry, and one another entry links to, are never dropped.",
            )
            .on_close(move |_, cx| {
                closed
                    .update(cx, |this, cx| {
                        this.keep_form.close();
                        cx.notify();
                    })
                    .ok();
            });
        let s = this.read(cx);
        let Some(fields) = &s.keep_fields else {
            return modal;
        };
        let field = |id: &'static str,
                     label: &'static str,
                     hint: &'static str,
                     input: gpui_kit::base::input::Input| {
            spaced(
                space::MD,
                Field::new(id, label, boxed(named(format!("{id}-box")), input, cx)).hint(hint),
            )
        };
        let body = stack(space::MD)
            .child(field(
                "memory-keep-recorded-days",
                "Recorded entries, in days",
                "What Flottille recorded itself: 365 by default.",
                gpui_kit::base::input::Input::new(&fields.recorded),
            ))
            .child(field(
                "memory-keep-written-days",
                "Written entries, in days",
                "Empty: kept until you remove them, the default.",
                gpui_kit::base::input::Input::new(&fields.written),
            ))
            .child(field(
                "memory-keep-entries",
                "Entries per project",
                "Above it, the oldest recorded ones go first: 20,000 by default.",
                gpui_kit::base::input::Input::new(&fields.entries),
            ))
            .child(field(
                "memory-keep-notes",
                "Notes per session",
                "What an agent, and a session, may note: 20 by default.",
                gpui_kit::base::input::Input::new(&fields.notes),
            ))
            .child(crate::commands::problem_line(
                "memory-keep-problem",
                s.keep_problem.clone(),
                space::MD,
                cx,
            ));
        modal.child(body).action(
            Button::primary("memory-keep-save", "Save")
                .disabled(s.keep_form.is_waiting())
                .on_click(window.listener_for(this, |this, _, _, cx| this.save_keep(cx))),
        )
    }

    /// The dialog of the digest's size, drawn by the window's host.
    pub fn given_dialog(this: &Entity<Self>, window: &mut Window, cx: &mut App) -> Modal {
        let closed = this.downgrade();
        let open = this.read(cx).given_form.is_open();
        let modal = crate::dialogs::modal_of(
            GIVEN_MODAL,
            "What a session is given",
            open,
            this,
            cx,
        )
        .sentence(
            "The few lines a session starts with: what Flottille saw happen and your own words, \
             never an agent's reading.",
        )
        .on_close(move |_, cx| {
            closed
                .update(cx, |this, cx| {
                    this.given_form.close();
                    cx.notify();
                })
                .ok();
        });
        let s = this.read(cx);
        let Some(field) = &s.given_field else {
            return modal;
        };
        modal
            .child(
                Field::new(
                    "memory-given-tokens",
                    "At most, in tokens",
                    boxed(
                        "memory-given-tokens-box",
                        gpui_kit::base::input::Input::new(field),
                        cx,
                    ),
                )
                .hint("600 by default, about 15 lines; 0 gives none.")
                .error(s.given_problem.clone()),
            )
            .action(
                Button::primary("memory-given-save", "Save")
                    .disabled(s.given_form.is_waiting())
                    .on_click(window.listener_for(this, |this, _, _, cx| this.save_given(cx))),
            )
    }

    /// A type's dialog, New type or its edit, drawn by the window's host.
    pub fn type_dialog(this: &Entity<Self>, window: &mut Window, cx: &mut App) -> Modal {
        let closed = this.downgrade();
        let open = this.read(cx).type_form.is_open();
        let editing = this.read(cx).type_editing.clone();
        let title = match &editing {
            Some(kind) => format!("Edit {}", kind.name),
            None => "New type".to_owned(),
        };
        let modal = crate::dialogs::modal_of(TYPE_MODAL, title, open, this, cx)
            .sentence(
                "What an entry is, and when to use it: the memory writer chooses a type by \
                 reading its sentence.",
            )
            .on_close(move |_, cx| {
                closed
                    .update(cx, |this, cx| {
                        this.type_form.close();
                        cx.notify();
                    })
                    .ok();
            });
        let s = this.read(cx);
        let Some(fields) = &s.type_fields else {
            return modal;
        };
        let built_in = editing.as_ref().is_some_and(|kind| kind.by == "built-in");
        let named = editing.is_some();
        let writers = {
            let this = this.downgrade();
            let mut radios = RadioChoices::new("memory-type-writers", "Who writes it");
            for (key, title, line) in WRITERS {
                radios = radios.choice(key, title, line);
            }
            radios.chosen(s.type_writers).on_choose(move |at, _, cx| {
                this.update(cx, |this, cx| {
                    this.type_writers = at;
                    cx.notify();
                })
                .ok();
            })
        };
        let scopes = {
            let this = this.downgrade();
            let mut radios = RadioChoices::new("memory-type-scopes", "Where it is kept");
            for (key, title, line) in SCOPES {
                radios = radios.choice(key, title, line);
            }
            radios.chosen(s.type_scopes).on_choose(move |at, _, cx| {
                this.update(cx, |this, cx| {
                    this.type_scopes = at;
                    cx.notify();
                })
                .ok();
            })
        };
        let own = div()
            .flex()
            .flex_col()
            .child(spaced(space::MD, writers))
            .child(spaced(space::MD, scopes))
            .child(spaced(
                space::MD,
                Field::new(
                    "memory-type-fields",
                    "Its fields",
                    boxed(
                        "memory-type-fields-box",
                        gpui_kit::base::input::Input::new(&fields.fields),
                        cx,
                    ),
                )
                .optional()
                .hint("Beyond the title and the body, separated by commas; ? after one that may stay empty."),
            ));
        let ready = !Self::typed(&fields.name, cx).is_empty()
            && !Self::typed(&fields.when, cx).is_empty()
            && !s.type_form.is_waiting();
        let body = stack(space::MD)
            .child(
                presence("memory-type-name-block", !named, {
                    Field::new(
                        "memory-type-name",
                        "Name",
                        boxed(
                            "memory-type-name-box",
                            gpui_kit::base::input::Input::new(&fields.name),
                            cx,
                        ),
                    )
                    .hint("Lower-case words joined by _, as decision or runbook.")
                })
                .space(space::MD),
            )
            .child(spaced(
                space::MD,
                Field::new(
                    "memory-type-when",
                    "When to use it",
                    boxed(
                        "memory-type-when-box",
                        gpui_kit::base::input::Input::new(&fields.when),
                        cx,
                    ),
                )
                .hint("One or two sentences: what it is for, and when an entry is of it."),
            ))
            .child(presence("memory-type-own-block", !built_in, own).space(space::MD))
            .child(crate::commands::problem_line(
                "memory-type-problem",
                s.type_problem.clone(),
                space::MD,
                cx,
            ));
        modal.child(body).action(
            Button::primary(
                "memory-type-save",
                match (s.type_form.is_waiting(), named) {
                    (true, _) => "Saving…",
                    (false, true) => "Save",
                    (false, false) => "Create",
                },
            )
            .disabled(!ready)
            .on_click(window.listener_for(this, |this, _, _, cx| this.save_type(cx))),
        )
    }
}

// The sections.

impl MemorySettings {
    fn switch(&self, cx: &mut Context<Self>) -> AnyElement {
        Card::new()
            .id("memory-switch")
            .child(
                div().p(space::LG).child(
                    Switch::new("memory-on", self.on(), "Keep the memory of the work")
                        .hint(SWITCH_HINT)
                        .disabled(self.switching.is_some() || self.settings.is_none())
                        .on_click(cx.listener(|this, _, _, cx| this.flip(cx))),
                ),
            )
            .into_any_element()
    }

    /// A card of the tab, the kit's: `body` in it, a skeleton of `height` in its place while the
    /// daemon has not said the memory's settings (rule 11).
    fn framed(&self, id: &'static str, height: f32, body: impl IntoElement) -> AnyElement {
        awaiting(
            named(format!("{id}-wait")),
            self.settings.is_none(),
            Skeleton::new(named(format!("{id}-skeleton"))).h(px(height)),
            Card::new().id(id).child(body),
        )
        .into_any_element()
    }

    /// One labelled value of a card, the words fading in where the former ones were.
    fn value_line(id: &'static str, label: &'static str, value: String, cx: &App) -> AnyElement {
        let p = palette(cx);
        let value_id = ElementId::Name(id.into());
        let said = SharedString::from(value);
        div()
            .flex()
            .items_center()
            .gap(space::MD)
            .py(space::XS)
            .child(
                div()
                    .w(px(200.))
                    .flex_none()
                    .text_size(px(13.))
                    .text_color(p.mute)
                    .child(label),
            )
            .child(changing(named(format!("{id}-change")), said, move |said| {
                div()
                    .id(value_id.clone())
                    .reads(said.clone())
                    .flex_1()
                    .min_w_0()
                    .mono(12.5)
                    .child(said)
                    .test_support()
                    .into_any_element()
            }))
            .into_any_element()
    }

    /// What a card of the tab holds, with the card's padding.
    fn card(id: &'static str) -> gpui_kit::Stateful<gpui_kit::Div> {
        div()
            .id(named(format!("{id}-body")))
            .px(space::LG)
            .py(space::MD)
            .flex()
            .flex_col()
    }

    fn given(&self, cx: &mut Context<Self>) -> AnyElement {
        let tokens = self.said().and_then(|said| said["digest"].as_u64());
        let said = match tokens {
            Some(0) => "None".to_owned(),
            Some(tokens) => format!("{tokens} tokens"),
            None => "600 tokens".to_owned(),
        };
        Section::new("memory-given", "What a session is given")
            .sentence(
                "A session starts with a few lines of its project's memory, before your words. \
                 It recalls the rest when it needs it.",
            )
            .action(
                self.edit_button("memory-given-edit", "digest", cx)
                    .on_click(cx.listener(|this, _, window, cx| this.open_given(window, cx))),
            )
            .child(
                self.framed(
                    "memory-given-card",
                    44.,
                    Self::card("memory-given-card")
                        .child(Self::value_line("memory-given-size", "At most", said, cx))
                        .test_support(),
                ),
            )
            .into_any_element()
    }

    fn keep_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let keep = self.keep();
        let known = self.settings.is_some();
        let days = |key: &str, none: &str| match keep[key].as_u64() {
            _ if !known => "…".to_owned(),
            Some(1) => "1 day".to_owned(),
            Some(days) => format!("{days} days"),
            None => none.to_owned(),
        };
        let number = |key: &str, fallback: u64| {
            if !known {
                return "…".to_owned();
            }
            let n = keep[key].as_u64().unwrap_or(fallback);
            // Thousands apart, as the user reads them.
            let digits = n.to_string();
            let mut said = String::new();
            for (at, digit) in digits.chars().enumerate() {
                if at > 0 && (digits.len() - at).is_multiple_of(3) {
                    said.push(',');
                }
                said.push(digit);
            }
            said
        };
        Section::new("memory-keep", "How long it is kept")
            .sentence("What this machine drops on its own: never a pinned entry.")
            .action(
                self.edit_button("memory-keep-edit", "keep", cx)
                    .on_click(cx.listener(|this, _, window, cx| this.open_keep(window, cx))),
            )
            .child(
                self.framed(
                    "memory-keep-card",
                    140.,
                    Self::card("memory-keep-card")
                        .child(Self::value_line(
                            "memory-keep-recorded",
                            "Recorded entries",
                            days("recorded_days", "365 days"),
                            cx,
                        ))
                        .child(Self::value_line(
                            "memory-keep-written",
                            "Written entries",
                            days("written_days", "Until removed"),
                            cx,
                        ))
                        .child(Self::value_line(
                            "memory-keep-entries",
                            "Entries per project",
                            number("entries", 20_000),
                            cx,
                        ))
                        .child(Self::value_line(
                            "memory-keep-notes",
                            "Notes per session",
                            number("notes", 20),
                            cx,
                        ))
                        .test_support(),
                ),
            )
            .into_any_element()
    }

    /// How many notes wait, and why, as the daemon says it.
    fn waiting(&self) -> (usize, Option<String>) {
        let Some(notes) = &self.notes else {
            return (0, None);
        };
        let count = notes["notes"].as_array().map_or(0, Vec::len);
        let why = notes["projects"]
            .as_object()
            .into_iter()
            .flatten()
            .find_map(|(_, project)| project["why"].as_str().map(str::to_owned));
        (count, why)
    }

    fn writer(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let writer = self.said().map(|said| said["writer"].clone());
        let chosen = match writer.as_ref().and_then(|w| w["provider"].as_str()) {
            Some(provider) => self
                .providers
                .chosen_running(provider, writer.as_ref().and_then(|w| w["model"].as_str())),
            None => Chosen::First,
        };
        let picked = writer.as_ref().is_some_and(|w| w["picked"] == true);
        let effort = writer
            .as_ref()
            .and_then(|w| w["effort"].as_str())
            .map(|effort| SharedString::from(effort.to_owned()));
        let smallest = Providers::smallest();
        let this = cx.entity().downgrade();
        let model = ModelChoice::new("memory-writer-choice", "Model", chosen)
            .models(self.providers.model_entries_giving(&smallest))
            .effort(effort)
            .picked(picked)
            .cost(WRITER_COST)
            .disabled(self.writer_pending || self.settings.is_none())
            .on_choose(move |chosen, effort, _, cx| {
                if let Chosen::Model(provider, model) = chosen {
                    let (provider, model) = (provider.to_string(), model.map(|m| m.to_string()));
                    let effort = effort.map(|e| e.to_string());
                    this.update(cx, |this, cx| {
                        this.choose_writer(provider, model, effort, cx)
                    })
                    .ok();
                }
            });
        let (count, why) = self.waiting();
        let waiting = div()
            .flex()
            .items_center()
            .gap(space::MD)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    // The count fades to its new words; the reason unfolds and folds away.
                    .child(changing(
                        "memory-notes-waiting-change",
                        SharedString::from(counted(count, "note waiting", "notes waiting")),
                        |said| {
                            div()
                                .id("memory-notes-waiting")
                                .reads(said.clone())
                                .text_size(px(13.))
                                .child(said)
                                .test_support()
                                .into_any_element()
                        },
                    ))
                    .child(
                        presence_of(
                            "memory-notes-why-block",
                            why.map(SharedString::from),
                            move |said| {
                                div()
                                    .id("memory-notes-why")
                                    .reads(said.clone())
                                    .text_size(px(12.5))
                                    .text_color(p.mute)
                                    .child(said)
                                    .test_support()
                                    .into_any_element()
                            },
                        )
                        .space(space::XS),
                    ),
            )
            .child(
                Button::secondary("memory-file-now", "File now")
                    .disabled(self.filing)
                    .on_click(cx.listener(|this, _, _, cx| this.file_now(cx))),
            );
        let card = Self::card("memory-writer-card")
            .child(model)
            .child(
                presence(
                    "memory-writer-picked-line",
                    picked,
                    div()
                        .id("memory-writer-picked")
                        .text_size(px(12.5))
                        .text_color(p.mute)
                        .child(
                            "Flottille picked the smallest model of the first provider ready. \
                             Choose another here.",
                        )
                        .test_support(),
                )
                .space(space::SM),
            )
            .child(presence("memory-notes-line", count > 0, waiting).space(space::MD))
            .test_support();
        let card = self.framed("memory-writer-card", 96., card);
        Section::new("memory-writer", "The memory writer")
            .sentence(
                "An agent Flottille runs in the background to file what the agents noted: it \
                 picks the type, finds what the memory holds of the same thing and updates it.",
            )
            .child(card)
            .into_any_element()
    }

    fn type_row(&mut self, kind: &Kind, cx: &mut Context<Self>) -> ListRow {
        let menu = {
            let (edit, retire) = (cx.entity().downgrade(), cx.entity().downgrade());
            let (edited, retired) = (kind.name.clone(), kind.name.clone());
            let can_be_retired = can_be_retired(kind);
            menu_of(
                &mut self.menus,
                "memory-type",
                &kind.name,
                cx,
                move |_, menu| {
                    let menu = menu.entry("memory-type-edit", "Edit", Some(Icon::Edit), {
                        let edited = edited.clone();
                        move |window, cx| {
                            edit.update(cx, |this, cx| {
                                // As it was read last, not as it was when the menu was made.
                                let mut kinds = this.kinds.iter().flatten();
                                if let Some(kind) = kinds.find(|kind| kind.name == edited).cloned()
                                {
                                    this.open_type(Some(kind), window, cx);
                                }
                            })
                            .ok();
                        }
                    });
                    match can_be_retired {
                        false => menu,
                        true => menu.danger("memory-type-retire", "Retire…", move |_, cx| {
                            let retired = retired.clone();
                            retire
                                .update(cx, |this, cx| {
                                    this.retiring = Some(retired);
                                    cx.notify();
                                })
                                .ok();
                        }),
                    }
                },
            )
        };
        let edited = kind.clone();
        let waits = self.unread_types.is_awaited(&kind.name, cx);
        let row =
            ListRow::new(
                ElementId::Name(format!("memory-type-{}", kind.name).into()),
                SharedString::from(kind.name.clone()),
            )
            .mono()
            .line(SharedString::from(kind.when.clone()))
            .meta(SharedString::from(format!(
                "{} · {}",
                kind.said(),
                kind.defined_by()
            )))
            .more(menu)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_type(Some(edited.clone()), window, cx)
            }));
        let row = match kind.retired {
            true => row.tag("retired"),
            false => row,
        };
        said_opening(row, waits)
    }

    fn types(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let (now, reduce) = (cx.background_executor().now(), cx.reduce_motion());
        if let Some(kinds) = &self.kinds {
            self.type_rows.sync(
                kinds.iter().map(|kind| (kind.name.clone(), kind.clone())),
                now,
                reduce,
            );
        }
        let rows: Vec<(String, gpui_design_system::Placement, Kind)> = self
            .type_rows
            .rows()
            .map(|row| (row.key.to_owned(), row.placement, row.value.clone()))
            .collect();
        let mut list = ListCard::new("memory-types-list");
        for (key, placement, kind) in rows {
            let row = self.type_row(&kind, cx);
            list = list.item(
                ElementId::Name(format!("memory-type-item-{key}").into()),
                placement,
                row,
            );
        }
        let count = self.kinds.as_ref().map_or(0, Vec::len);
        let retiring = self.retiring.clone().unwrap_or_default();
        let (this, again) = (cx.entity().downgrade(), cx.entity().downgrade());
        let confirm = crate::dialogs::confirm(
            "memory-type-retire-confirm",
            format!("Retire the type {retiring}?"),
            self.retiring.is_some(),
            cx,
        )
        .sentence("It takes no new entry. Its entries stay, and you can still edit them.")
        .action("Retire type")
        .on_confirm(move |_, cx| {
            this.update(cx, |this, cx| this.retire(cx)).ok();
        })
        .on_cancel(move |_, cx| {
            again
                .update(cx, |this, cx| {
                    this.retiring = None;
                    cx.notify();
                })
                .ok();
        });
        div()
            .child(
                Section::new("memory-types", "Types")
                    .count(count.to_string())
                    .sentence(
                        "What an entry is, and when to use it. The memory writer reads each \
                         sentence to choose, and may define a type when none fits.",
                    )
                    .action(
                        Button::secondary("memory-type-new", "New type")
                            .leading(Icon::Plus)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.open_type(None, window, cx)),
                            ),
                    )
                    .child(list),
            )
            .child(confirm)
            .into_any_element()
    }

    fn global_section(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let (now, reduce) = (cx.background_executor().now(), cx.reduce_motion());
        if let Some(entries) = &self.global {
            self.global_rows.sync(
                entries
                    .iter()
                    .map(|entry| (entry.id.clone(), entry.clone())),
                now,
                reduce,
            );
        }
        let mut list = ListCard::new("memory-global-list");
        for row in self.global_rows.rows() {
            let entry = row.value;
            let mut parts = vec![entry.kind.clone(), crate::session::said_at(entry.at)];
            if !entry.marks().is_empty() {
                parts.push(entry.marks().join(", "));
            }
            let line = parts.join(" · ");
            // Whether the hub has it, or it waits on this machine (`docs/memory.md`): its own
            // line, which fades to its new words as the hub takes the entry.
            let hub_id = format!("memory-global-{}-hub", entry.id);
            let hub = presence_of(
                named(format!("{hub_id}-block")),
                entry.hub_said().map(SharedString::from),
                move |said| {
                    changing(named(format!("{hub_id}-change")), said, move |said| {
                        div()
                            .id(named(hub_id))
                            .reads(said.clone())
                            .text_size(px(12.))
                            .text_color(p.faint)
                            .child(said)
                            .test_support()
                            .into_any_element()
                    })
                    .into_any_element()
                },
            );
            list = list.item(
                ElementId::Name(format!("memory-global-item-{}", row.key).into()),
                row.placement,
                ListRow::new(
                    ElementId::Name(format!("memory-global-{}", entry.id).into()),
                    SharedString::from(entry.title.clone()),
                )
                .leading(
                    gpui_design_system::icon(crate::tree::GLOBE)
                        .size(px(14.))
                        .text_color(p.faint),
                )
                .line(SharedString::from(line))
                .below(hub),
            );
        }
        let shown = self.global.as_ref().map_or(0, Vec::len);
        let count = self.global_total.unwrap_or(shown as u64);
        let empty = self.global.as_ref().is_some_and(Vec::is_empty);
        let more = div().flex().justify_center().child(
            Button::quiet("memory-global-more", "Show more")
                .disabled(self.global_loading)
                .on_click(cx.listener(|this, _, _, cx| this.load_more_global(cx))),
        );
        Section::new("memory-global", "Global entries")
            .count(count.to_string())
            .sentence(
                "What is about you and holds in any project: read in every project, and kept in \
                 your hub when you have one, so that it follows you to each machine.",
            )
            // A skeleton until the daemon first listed them (rule 11).
            .child(awaiting(
                "memory-global-wait",
                self.global.is_none(),
                Skeleton::new("memory-global-skeleton").h(px(104.)),
                div()
                    .flex()
                    .flex_col()
                    .child(presence("memory-global-list-block", shown > 0, list))
                    .child(
                        presence(
                            "memory-global-more-block",
                            self.global_cursor.is_some(),
                            more,
                        )
                        .space(space::MD),
                    )
                    .child(presence(
                        "memory-global-none-block",
                        empty,
                        EmptyLine::new(
                            "memory-global-none",
                            crate::tree::GLOBE,
                            "No global entry yet. The memory writer files here what an agent \
                             learns of how you work; you can move an entry of a project here.",
                        ),
                    )),
            ))
            .into_any_element()
    }
}

/// Whether a type's menu offers to retire it: Flottille's own stay, and one retired is.
fn can_be_retired(kind: &Kind) -> bool {
    kind.by != "built-in" && !kind.retired
}

impl Render for MemorySettings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let on = self.on();
        let sections = [
            ("given", self.given(cx)),
            ("keep", self.keep_section(cx)),
            ("writer", self.writer(cx)),
            ("types", self.types(cx)),
            ("global", self.global_section(cx)),
        ];
        // The sections enter one after the other, under the switch, and fold away with it.
        let column = sections.into_iter().enumerate().fold(
            div().flex().flex_col(),
            |column, (n, (part, section))| {
                column.child(
                    presence(
                        ElementId::Name(format!("memory-{part}-block").into()),
                        on,
                        enter(
                            ElementId::Name(format!("enter-memory-{part}").into()),
                            1 + n,
                            section,
                        ),
                    )
                    .space(space::XXL),
                )
            },
        );
        div()
            .id("memory-settings")
            .flex()
            .flex_col()
            .child(enter("enter-memory-switch", 0, self.switch(cx)))
            .child(column)
    }
}

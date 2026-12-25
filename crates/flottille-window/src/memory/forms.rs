//! The dialogs of a project's Memory tab: **New entry** and an entry's **Edit** (one form: a type,
//! a scope, a date, a title, a body, the type's own fields, and for a new one its sources picked
//! among the project's sessions, tickets and pull requests), and **Move** (to the other scope, to
//! another project, or into the own memory of a bot of its machine). A refusal of the daemon (the clean check of a global entry among them)
//! unfolds under the form, saying why, and the dialog stays.

use std::collections::HashMap;

use gpui_design_system::{
    Button, ChipOption, ChipPicker, Field, RadioChoices, Select, SelectOption, follow_theme,
    palette, presence, space,
};
use gpui_kit::base::input::{Input, InputEvent, InputState, TextareaState};
use gpui_kit::{
    AppContext as _, Context, ElementId, Entity, InteractiveElement, IntoElement, ParentElement,
    Render, SharedString, Styled, Subscription, TestSupportExt as _, Window, div, px,
};
use serde_json::{Value, json};

use super::tab::Then;
use super::{Entry, Kind, Owner, field_label};
use crate::commands::{ShellOf, boxed, line_field, perform_later, spaced, stack};

fn ask(
    shell: &ShellOf,
    owner: &Owner,
    method: &str,
    params: Value,
    then: Then,
    cx: &mut gpui_kit::App,
) {
    perform_later(shell, owner.command(method, params, then), cx);
}

/// The form's fields, made the first time it opens (a field needs the window).
struct Fields {
    title: Entity<InputState>,
    body: Entity<TextareaState>,
    at: Entity<InputState>,
    search: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

pub struct EntryForm {
    shell: ShellOf,
    /// A project's tab, or a bot's own memory, whose new entries are its own.
    owner: Owner,
    project: String,
    open: bool,
    /// The entry edited; none for a new one.
    editing: Option<Entry>,
    fields: Option<Fields>,
    /// The fields of each type, by their names, made as a type needs them.
    own: HashMap<String, Entity<InputState>>,
    kinds: Vec<Kind>,
    /// The type chosen, by its name.
    kind: String,
    /// A new entry is of the project (`false`) or global (`true`).
    global: bool,
    /// What its sources may be: `kind:value` and what they say.
    offered: Vec<(String, String)>,
    sources: Vec<SharedString>,
    problem: Option<SharedString>,
    saving: bool,
    /// How many times it was opened: an answer is for the opening it was asked from alone.
    opening: u64,
}

impl EntryForm {
    pub fn new(shell: ShellOf, owner: Owner) -> Self {
        Self {
            shell,
            project: owner.project().unwrap_or_default().to_owned(),
            owner,
            open: false,
            editing: None,
            fields: None,
            own: HashMap::new(),
            kinds: Vec::new(),
            kind: "memo".to_owned(),
            global: false,
            offered: Vec::new(),
            sources: Vec::new(),
            problem: None,
            saving: false,
            opening: 0,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// The title's field, once the form was opened.
    pub fn title_field(&self) -> Option<&Entity<InputState>> {
        self.fields.as_ref().map(|fields| &fields.title)
    }

    pub fn set_kinds(&mut self, kinds: Vec<Kind>, cx: &mut Context<Self>) {
        if self.kinds != kinds {
            self.kinds = kinds;
            cx.notify();
        }
    }

    /// The types a new entry may be of, in the scope chosen.
    fn writable(&self) -> Vec<&Kind> {
        // A bot's own entry is of no project, as a global one is.
        let scope = if self.global || self.owner.bot().is_some() {
            "global"
        } else {
            "project"
        };
        self.kinds
            .iter()
            .filter(|kind| kind.written_by_the_user() && kind.takes(scope))
            .collect()
    }

    fn make_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.fields.is_some() {
            return;
        }
        let title = line_field("One line: what happened, or what is so", window, cx);
        let at = line_field("now", window, cx);
        let search = line_field("A session, a ticket, a pull request", window, cx);
        let body = cx.new(|cx| {
            let mut field = TextareaState::new(window, cx)
                .auto_grow(3, 10)
                .placeholder("What a session recalling it should know");
            follow_theme(&mut field, cx);
            field
        });
        let mut subscriptions = vec![cx.subscribe(&title, |this, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                this.problem = None;
                cx.notify();
            }
        })];
        subscriptions.push(cx.subscribe(&body, |this, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                this.problem = None;
                cx.notify();
            }
        }));
        self.fields = Some(Fields {
            title,
            body,
            at,
            search,
            _subscriptions: subscriptions,
        });
    }

    fn own_field(
        &mut self,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        if let Some(field) = self.own.get(name) {
            return field.clone();
        }
        let field = line_field("", window, cx);
        self.own.insert(name.to_owned(), field.clone());
        field
    }

    /// Opens New entry: a memo of the project, now, with nothing written.
    pub fn open_new(
        &mut self,
        offered: Vec<(String, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.make_fields(window, cx);
        let fields = self.fields.as_ref().expect("made above");
        let (title, body, at) = (fields.title.clone(), fields.body.clone(), fields.at.clone());
        title.update(cx, |f, cx| f.set_value("", window, cx));
        body.update(cx, |f, cx| f.set_value("", window, cx));
        at.update(cx, |f, cx| f.set_value("", window, cx));
        for field in self.own.values().cloned().collect::<Vec<_>>() {
            field.update(cx, |f, cx| f.set_value("", window, cx));
        }
        self.editing = None;
        self.global = false;
        let kind = {
            let writable = self.writable();
            writable
                .iter()
                .find(|kind| kind.name == "memo")
                .or(writable.first())
                .map_or_else(|| "memo".to_owned(), |kind| kind.name.clone())
        };
        self.kind = kind;
        self.offered = offered;
        self.sources = Vec::new();
        self.problem = None;
        self.saving = false;
        self.opening += 1;
        self.open = true;
        cx.notify();
    }

    /// Opens an entry's Edit, with what it says now.
    pub fn open_edit(&mut self, entry: &Entry, window: &mut Window, cx: &mut Context<Self>) {
        self.make_fields(window, cx);
        let fields = self.fields.as_ref().expect("made above");
        let (title, body, at) = (fields.title.clone(), fields.body.clone(), fields.at.clone());
        title.update(cx, |f, cx| f.set_value(&entry.title, window, cx));
        body.update(cx, |f, cx| f.set_value(&entry.body, window, cx));
        at.update(cx, |f, cx| f.set_value("", window, cx));
        for (name, value) in &entry.fields {
            let field = self.own_field(name, window, cx);
            field.update(cx, |f, cx| f.set_value(value, window, cx));
        }
        self.kind = entry.kind.clone();
        self.global = entry.global();
        self.editing = Some(entry.clone());
        self.offered = Vec::new();
        self.sources = Vec::new();
        self.problem = None;
        self.saving = false;
        self.opening += 1;
        self.open = true;
        cx.notify();
    }

    pub fn saved(&mut self, asked: u64, cx: &mut Context<Self>) {
        if asked != self.opening {
            return;
        }
        self.saving = false;
        self.open = false;
        cx.notify();
    }

    /// The daemon refused what the opening `asked` sent. Whether it is still open.
    pub fn refused(&mut self, asked: u64, why: String, cx: &mut Context<Self>) -> bool {
        if !self.open || asked != self.opening {
            return false;
        }
        self.saving = false;
        self.problem = Some(why.into());
        cx.notify();
        true
    }

    fn kind(&self) -> Option<&Kind> {
        self.kinds.iter().find(|kind| kind.name == self.kind)
    }

    fn ready(&self, cx: &gpui_kit::App) -> bool {
        let Some(fields) = &self.fields else {
            return false;
        };
        let titled = !fields.title.read(cx).value().trim().is_empty();
        let required = self.kind().is_none_or(|kind| {
            kind.fields
                .iter()
                .filter(|(_, required)| *required)
                .all(|(name, _)| {
                    self.own
                        .get(name)
                        .is_some_and(|field| !field.read(cx).value().trim().is_empty())
                })
        });
        titled && required && !self.saving
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        if !self.ready(cx) {
            return;
        }
        let Some(fields) = &self.fields else {
            return;
        };
        let title = fields.title.read(cx).value().trim().to_owned();
        let body = fields.body.read(cx).value().trim().to_owned();
        let at = fields.at.read(cx).value().trim().to_owned();
        let own: serde_json::Map<String, Value> = self
            .kind()
            .map(|kind| kind.fields.clone())
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(name, _)| {
                let value = self.own.get(&name)?.read(cx).value().trim().to_owned();
                Some((name, json!(value)))
            })
            .collect();
        let mut params = json!({"title": title, "body": body, "fields": own});
        if !at.is_empty() {
            params["at"] = json!(at);
        }
        let (method, editing) = match &self.editing {
            Some(entry) => {
                params["id"] = json!(entry.id);
                ("memory.edit", Some(entry.id.clone()))
            }
            None => {
                params["type"] = json!(self.kind);
                match (self.global, self.owner.bot()) {
                    (_, Some(bot)) => {
                        params["scope"] = json!("bot");
                        params["bot"] = json!(bot);
                    }
                    (true, None) => params["scope"] = json!("global"),
                    (false, None) => {
                        params["scope"] = json!("project");
                        params["project"] = json!(self.project);
                        let sources: Vec<Value> = self
                            .sources
                            .iter()
                            .filter_map(|key| key.split_once(':'))
                            .map(|(kind, value)| json!({"kind": kind, "value": value}))
                            .collect();
                        params["sources"] = json!(sources);
                    }
                }
                ("memory.write", None)
            }
        };
        self.saving = true;
        self.problem = None;
        ask(
            &self.shell,
            &self.owner,
            method,
            params,
            Then::Saved {
                editing,
                opening: self.opening,
            },
            cx,
        );
        cx.notify();
    }
}

impl Render for EntryForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let this = cx.entity().downgrade();
        let editing = self.editing.clone();
        let title = match &editing {
            Some(entry) => format!("Edit {}", entry.id),
            None => "New entry".to_owned(),
        };
        let modal = crate::dialogs::modal("memory-entry-form", title, self.open, cx)
            .sentence(match editing {
                Some(_) => "Kept as you write it: the memory writer no longer updates it.",
                None => "Kept as you write it, dated, and recalled by the sessions it concerns.",
            })
            .wide()
            .on_close(move |_, cx| {
                this.update(cx, |this, cx| {
                    this.open = false;
                    cx.notify();
                })
                .ok();
            });
        let Some(fields) = &self.fields else {
            return modal.into_any_element();
        };
        let (title_field, body_field, at_field, search) = (
            fields.title.clone(),
            fields.body.clone(),
            fields.at.clone(),
            fields.search.clone(),
        );
        let new = editing.is_none();
        // The type and the scope are chosen for a new entry: an entry edited keeps them.
        let kinds: Vec<Kind> = self.writable().into_iter().cloned().collect();
        let chosen = kinds
            .iter()
            .position(|kind| kind.name == self.kind)
            .unwrap_or(0);
        let kind = {
            let this = cx.entity().downgrade();
            let names: Vec<String> = kinds.iter().map(|kind| kind.name.clone()).collect();
            Select::new(
                "memory-form-type",
                kinds.iter().map(|kind| {
                    SelectOption::new(kind.name.clone(), kind.name.clone()).line(kind.when.clone())
                }),
                chosen,
            )
            .on_choose(move |at, _, cx| {
                if let Some(name) = names.get(at).cloned() {
                    this.update(cx, |this, cx| {
                        this.kind = name;
                        cx.notify();
                    })
                    .ok();
                }
            })
        };
        let scope = {
            let this = cx.entity().downgrade();
            RadioChoices::new("memory-form-scope", "Where it is kept")
                .choice(
                    "project",
                    "This project",
                    "Kept with the project, read by its sessions.",
                )
                .choice(
                    "global",
                    "Global",
                    "About you, read in every project: it names none.",
                )
                .chosen(usize::from(self.global))
                .on_choose(move |at, _, cx| {
                    this.update(cx, |this, cx| {
                        this.global = at == 1;
                        cx.notify();
                    })
                    .ok();
                })
        };
        let own: Vec<(String, bool)> = self
            .kind()
            .map(|kind| kind.fields.clone())
            .unwrap_or_default();
        let mut own_fields = div().flex().flex_col();
        for (name, required) in own {
            let field = self.own_field(&name, window, cx);
            let id = format!("memory-form-field-{name}");
            let labelled = Field::new(
                ElementId::Name(id.clone().into()),
                SharedString::from(field_label(&name)),
                boxed(
                    ElementId::Name(format!("{id}-box").into()),
                    Input::new(&field),
                    cx,
                ),
            );
            own_fields = own_fields.child(spaced(
                space::MD,
                if required {
                    labelled
                } else {
                    labelled.optional()
                },
            ));
        }
        let sources = {
            let this = cx.entity().downgrade();
            ChipPicker::new(
                "memory-form-sources",
                "Sources",
                &search,
                self.offered
                    .iter()
                    .map(|(key, said)| ChipOption::new(key.clone(), said.clone())),
                self.sources.clone(),
            )
            .placeholder("A session, a ticket, a pull request")
            .on_change(move |chosen, _, cx| {
                this.update(cx, |this, cx| {
                    this.sources = chosen;
                    cx.notify();
                })
                .ok();
            })
        };
        let body = div()
            .id("memory-form-body-box")
            .min_h(px(84.))
            .px(space::MD)
            .py(space::SM)
            .rounded(px(10.))
            .bg(p.field)
            .border_1()
            .border_color(p.line2)
            .text_size(px(13.))
            .line_height(px(20.))
            .child(body_field)
            .test_support();
        let column = stack(space::MD)
            .child(
                presence(
                    "memory-form-type-block",
                    new,
                    Field::new("memory-form-type-field", "Type", kind),
                )
                .space(space::MD),
            )
            // A bot's own entry is kept in its memory: there is nothing to choose.
            .child(
                presence(
                    "memory-form-scope-block",
                    new && self.owner.bot().is_none(),
                    scope,
                )
                .space(space::MD),
            )
            .child(spaced(
                space::MD,
                Field::new(
                    "memory-form-title",
                    "Title",
                    boxed("memory-form-title-box", Input::new(&title_field), cx),
                ),
            ))
            .child(own_fields)
            .child(spaced(
                space::MD,
                crate::commands::optional_line("memory-form-optional", cx),
            ))
            .child(spaced(
                space::MD,
                Field::new("memory-form-body", "Body", body),
            ))
            .child(spaced(
                space::MD,
                Field::new(
                    "memory-form-at",
                    "When it happened",
                    boxed("memory-form-at-box", Input::new(&at_field), cx),
                )
                .hint("A day, 2026-11-12, or an instant, 2026-11-12T14:03Z; now when left empty."),
            ))
            .child(
                presence("memory-form-sources-block", new && !self.global, sources)
                    .space(space::MD),
            )
            .child(crate::commands::problem_line(
                "memory-form-problem",
                self.problem.clone(),
                space::MD,
                cx,
            ));
        let ready = self.ready(cx);
        modal
            .child(column)
            .action(
                Button::primary(
                    "memory-form-save",
                    match (self.saving, new) {
                        (true, _) => "Saving…",
                        (false, true) => "Create",
                        (false, false) => "Save",
                    },
                )
                .disabled(!ready)
                .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
            )
            .into_any_element()
    }
}

/// Where an entry may be moved.
#[derive(Clone, Debug, PartialEq)]
enum Place {
    Global,
    Project(String),
    /// A bot's own memory, on the entry's machine.
    Bot(Box<crate::model::Bot>),
}

/// Move: to the other scope, to another project, or into a bot's own memory.
pub struct MoveForm {
    shell: ShellOf,
    owner: Owner,
    project: String,
    open: bool,
    entry: Option<Entry>,
    /// Where it may go.
    places: Vec<Place>,
    chosen: usize,
    problem: Option<SharedString>,
    saving: bool,
    /// How many times it was opened: an answer is for the opening it was asked from alone.
    opening: u64,
}

impl MoveForm {
    pub fn new(shell: ShellOf, owner: Owner) -> Self {
        Self {
            shell,
            project: owner.project().unwrap_or_default().to_owned(),
            owner,
            open: false,
            entry: None,
            places: Vec::new(),
            chosen: 0,
            problem: None,
            saving: false,
            opening: 0,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Opens it on `entry`: a project's entry may go global or to another project, a global one to
    /// a project; either into the memory of one of `bots`, those of its machine
    /// (`docs/memory.md`, "A bot's memory"), but the one it is of.
    pub fn open(
        &mut self,
        entry: &Entry,
        projects: Vec<String>,
        bots: Vec<crate::model::Bot>,
        cx: &mut Context<Self>,
    ) {
        let mut places = Vec::new();
        if !entry.global() {
            places.push(Place::Global);
        }
        places.extend(
            projects
                .into_iter()
                .filter(|project| entry.global() || *project != self.project)
                .map(Place::Project),
        );
        places.extend(
            bots.into_iter()
                .filter(|bot| entry.bot.as_ref() != Some(&bot.id))
                .map(|bot| Place::Bot(Box::new(bot))),
        );
        self.places = places;
        self.chosen = 0;
        self.entry = Some(entry.clone());
        self.problem = None;
        self.saving = false;
        self.opening += 1;
        self.open = true;
        cx.notify();
    }

    pub fn moved(&mut self, asked: u64, cx: &mut Context<Self>) {
        if asked != self.opening {
            return;
        }
        self.saving = false;
        self.open = false;
        cx.notify();
    }

    /// The daemon refused what the opening `asked` sent. Whether it is still open.
    pub fn refused(&mut self, asked: u64, why: String, cx: &mut Context<Self>) -> bool {
        if !self.open || asked != self.opening {
            return false;
        }
        self.saving = false;
        self.problem = Some(why.into());
        cx.notify();
        true
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let (Some(entry), Some(place)) = (&self.entry, self.places.get(self.chosen)) else {
            return;
        };
        let params = match place {
            Place::Global => json!({"id": entry.id, "scope": "global"}),
            Place::Project(project) => {
                json!({"id": entry.id, "scope": "project", "project": project})
            }
            Place::Bot(bot) => json!({"id": entry.id, "scope": "bot", "bot": bot.id}),
        };
        self.saving = true;
        self.problem = None;
        ask(
            &self.shell,
            &self.owner,
            "memory.move",
            params,
            Then::Moved {
                id: entry.id.clone(),
                opening: self.opening,
            },
            cx,
        );
        cx.notify();
    }
}

impl Render for MoveForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        let title = match &self.entry {
            Some(entry)
                if entry.global()
                    && !self
                        .places
                        .iter()
                        .any(|place| matches!(place, Place::Bot(_))) =>
            {
                format!("Move {} to a project", entry.id)
            }
            Some(entry) => format!("Move {}", entry.id),
            None => "Move".to_owned(),
        };
        let places = self.places.clone();
        let select = {
            let this = cx.entity().downgrade();
            Select::new(
                "memory-move-to",
                places.iter().map(|place| match place {
                    Place::Global => SelectOption::new("global", "Global")
                        .line("About you, read in every project: it may name none."),
                    Place::Project(project) => SelectOption::new(project.clone(), project.clone()),
                    Place::Bot(bot) => {
                        crate::bots::option(bot, format!("bot-{}", bot.id)).group("Bots")
                    }
                }),
                self.chosen,
            )
            .on_choose(move |at, _, cx| {
                this.update(cx, |this, cx| {
                    this.chosen = at;
                    this.problem = None;
                    cx.notify();
                })
                .ok();
            })
        };
        crate::dialogs::modal("memory-move-form", title, self.open, cx)
            .sentence(
                "It leaves its sources, files and links, which were its place's, and takes a new \
                 id when it changes scope.",
            )
            .on_close(move |_, cx| {
                this.update(cx, |this, cx| {
                    this.open = false;
                    cx.notify();
                })
                .ok();
            })
            .child(
                stack(space::MD)
                    .child(spaced(
                        space::MD,
                        Field::new("memory-move-field", "To", select),
                    ))
                    .child(crate::commands::problem_line(
                        "memory-move-problem",
                        self.problem.clone(),
                        space::MD,
                        cx,
                    )),
            )
            .action(
                Button::primary(
                    "memory-move-save",
                    if self.saving { "Moving…" } else { "Move" },
                )
                .disabled(self.saving || self.places.is_empty())
                .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
            )
    }
}

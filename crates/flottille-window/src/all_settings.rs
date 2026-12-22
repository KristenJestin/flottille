//! The settings of all machines (`docs/remote.md`, "Settings for all machines"): those a machine
//! often overrides, then the guidance and the rest of "Shared, personal". On All machines, a
//! section for each subject chooses the value every machine follows (where none is shared yet, it
//! shows Flottille's default and says so), saved with `settings.share`, which this device's key signs. On a machine, a section it
//! changed is marked as its own, with the way back to all machines' value (`settings.use_all`),
//! and a value it cannot follow is said there. Everything is read from `settings.shared` and
//! `connection.list`; the daemon checks and keeps.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use gpui_design_system::color::mix;
use gpui_design_system::follow_theme;
use gpui_design_system::motion::HOVER;
use gpui_design_system::{
    Button, Chosen, EmptyLine, Field, Icon, Item, Listing, ModelChoice, ModelEntry, Section,
    Segmented, Select, SelectOption, Switch, Toast, fade, palette, presence, presence_of, space,
    toast,
};
use gpui_kit::base::input::{Input, InputEvent, InputState, TextareaState};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, Focusable as _,
    InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement,
    Styled, Subscription, TestSupportExt as _, Window, div, px,
};
use serde_json::{Map, Value, json};

use crate::a11y::Told as _;
use crate::actions::Command;
use crate::commands::{boxed, boxed_short, line_field, perform_later};
use crate::shared_mark::{OnlyMark, SharedMark};

/// The sections of All machines, top to bottom, after About you.
pub const SECTIONS: [&str; 13] = [
    "all-new-sessions",
    "all-models",
    "all-sessions",
    "all-workspaces",
    "all-updates",
    "all-connections",
    "all-rules",
    "all-guidance",
    "all-review",
    "all-tool-results",
    "all-appearance",
    "all-specs",
    "all-subscriptions",
];

/// The guidance texts, each in a field of several lines.
const TEXTS: [&str; 8] = [
    "rules",
    "judge.guidance",
    "compaction.guidance",
    "review.guidance",
    "review.guidance.spec",
    "review.guidance.bugs",
    "review.guidance.standards",
    "review.guidance.security",
];

/// The label of each guidance text.
fn text_label(name: &str) -> &'static str {
    match name {
        "rules" => "Rules for every project",
        "judge.guidance" => "The Auto judge's guidance",
        "compaction.guidance" => "The compaction model's guidance",
        "review.guidance" => "Review's guidance",
        "review.guidance.spec" => "Review: the spec",
        "review.guidance.bugs" => "Review: bugs",
        "review.guidance.standards" => "Review: project rules",
        _ => "Review: security",
    }
}

/// The values chosen among words: each word as the value says it, and as the window does.
fn words_of(name: &str) -> &'static [(&'static str, &'static str)] {
    match name {
        "tool_results.unchanged" | "tool_results.outline" | "tool_results.filters" => {
            &[("true", "On"), ("false", "Off")]
        }
        "appearance.shade" => &[("light", "Light"), ("dark", "Dark")],
        "specs.mode" => &[
            ("\"internal\"", "Kept in Flottille"),
            ("\"ticket\"", "Written to the ticket"),
        ],
        _ => &[],
    }
}

/// The values that are some of a list, and the extension and the key whose options they are.
const SUBSETS: [(&str, &str, &str); 4] = [
    ("review.passes", "review", "passes"),
    (
        "autosubscriptions.created_pull",
        "autosubscriptions",
        "created_pull",
    ),
    (
        "autosubscriptions.branch_pull",
        "autosubscriptions",
        "branch_pull",
    ),
    ("autosubscriptions.ticket", "autosubscriptions", "ticket"),
];

/// What All machines says under a value no machine shared yet: what it shows is the default.
pub const DEFAULT_SAID: &str = "Flottille's default: nothing is shared yet.";

/// The values each section of All machines chooses.
fn names_of(section: &str) -> &'static [&'static str] {
    match section {
        "all-new-sessions" => &["new_session", "new_session_title_rule"],
        "all-models" => &[
            "judge",
            "compactor",
            "review.spec_model",
            "review.bugs_model",
            "review.standards_model",
            "review.security_model",
            "review.verifier_model",
        ],
        "all-sessions" => &[
            "sessions.end_inactive_days",
            "sessions.resume_at_reset",
            "sessions.remind_unanswered_minutes",
        ],
        "all-workspaces" => &["workspaces_folder"],
        "all-updates" => &["update.check"],
        "all-connections" => &["connections"],
        "all-rules" => &["rules"],
        "all-guidance" => &["judge.guidance", "compaction.guidance"],
        "all-review" => &[
            "review.passes",
            "review.guidance",
            "review.guidance.spec",
            "review.guidance.bugs",
            "review.guidance.standards",
            "review.guidance.security",
        ],
        "all-tool-results" => &[
            "tool_results.limit",
            "tool_results.unchanged",
            "tool_results.outline",
            "tool_results.filters",
        ],
        "all-appearance" => &["appearance.shade"],
        "all-specs" => &["specs.mode", "specs.language"],
        "all-subscriptions" => &[
            "autosubscriptions.created_pull",
            "autosubscriptions.branch_pull",
            "autosubscriptions.ticket",
        ],
        _ => &[],
    }
}

/// The label of each model of the "Models" section, and of the new sessions'.
fn model_label(name: &str) -> &'static str {
    match name {
        "new_session" => "Start on",
        "judge" => "Auto judge",
        "compactor" => "Compaction model",
        "review.spec_model" => "Review: the spec",
        "review.bugs_model" => "Review: bugs",
        "review.standards_model" => "Review: project rules",
        "review.security_model" => "Review: security",
        _ => "Review: checking the findings",
    }
}

/// The values a block of a machine's page may hold as its own, by the block's key.
fn names_on_a_machine(part: &str) -> &'static [&'static str] {
    match part {
        "new-sessions" => &["new_session"],
        "title-rule" => &["new_session_title_rule"],
        "judge" => &["judge"],
        "sessions" => &[
            "sessions.end_inactive_days",
            "sessions.resume_at_reset",
            "sessions.remind_unanswered_minutes",
        ],
        "workspaces" => &["workspaces_folder"],
        "version" => &["update.check"],
        "compaction" => &["compactor", "compaction.guidance"],
        "review" => &[
            "review.spec_model",
            "review.bugs_model",
            "review.standards_model",
            "review.security_model",
            "review.verifier_model",
            "review.passes",
            "review.guidance",
            "review.guidance.spec",
            "review.guidance.bugs",
            "review.guidance.standards",
            "review.guidance.security",
        ],
        "connections" => &["connections"],
        "rules" => &["rules"],
        "guidance" => &["judge.guidance"],
        "tool-results" => &[
            "tool_results.limit",
            "tool_results.unchanged",
            "tool_results.outline",
            "tool_results.filters",
        ],
        "appearance" => &["appearance.shade"],
        "specs" => &["specs.mode", "specs.language"],
        "autosubscriptions" => &[
            "autosubscriptions.created_pull",
            "autosubscriptions.branch_pull",
            "autosubscriptions.ticket",
        ],
        _ => &[],
    }
}

/// What a block of a machine says stays its own, whatever All machines holds.
fn stays(part: &str) -> Option<&'static str> {
    match part {
        "appearance" => Some(APPEARANCE_STAYS),
        "version" => Some(CHANNEL_STAYS),
        _ => None,
    }
}

pub const APPEARANCE_STAYS: &str = "The colours of this machine's desktop theme (Omarchy) stay \
                                    this machine's.";
/// What All machines' Appearance says stays each machine's.
pub const THEMES_STAY: &str = "The colours of each machine's desktop theme stay that machine's.";
pub const CHANNEL_STAYS: &str = "The update channel stays this machine's.";
/// What All machines says when none of this machine's connections can be shared.
pub const NO_CONNECTION: &str = "No https:// connection of this machine can be shared: add one \
                                 that names no vault entry.";
/// Why All machines does not offer the connections `names`, which name a vault entry.
pub fn names_an_entry(names: &str) -> String {
    format!(
        "Not offered: {names}. A connection that names a vault entry is not shared with all \
         machines: a vault entry stays on its own machine."
    )
}

/// The choice of a model that shares nothing.
const OWN: &str = "own";
/// The choice of no judge, or of no compaction model.
const NONE: &str = "none";

/// A connection All machines may share: this machine's, or one shared already.
#[derive(Clone, Debug, PartialEq)]
pub struct Shareable {
    pub name: String,
    pub url: String,
    /// What `settings.share` takes for it: its declaration.
    pub declaration: Value,
}

/// Why a value saved for all machines stayed on this machine alone: the hub open does not keep
/// `names` (one of a version before them), as a save online and one the hub took later say it.
pub fn hub_lacks(names: &str) -> String {
    format!("The hub does not keep {names} yet: update the hub to share it.")
}

/// What the daemon says (`settings.shared`), and the connections All machines may share.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shown {
    /// All machines' values by name, with a hub.
    pub all: Option<BTreeMap<String, String>>,
    /// The values the machine holds itself.
    pub own: Vec<String>,
    /// Why a value is ignored on the machine, by name.
    pub ignored: BTreeMap<String, String>,
    /// Where a change of all machines went: `sent`, `later` or `old-hub`.
    pub hub: Option<String>,
    pub connections: Vec<Shareable>,
    /// This machine's `https://` connections left out of them for the vault entry they name.
    pub naming_an_entry: Vec<String>,
    /// Flottille's default of the guidance and the rest, by name: what All machines shows of a
    /// value no machine shared.
    pub defaults: BTreeMap<String, String>,
    /// A save that stopped after some of its values were shared: what was saved and why the rest
    /// was not (the window's own, beside the values read again).
    pub unsaved: Option<String>,
    /// The values of a save the hub does not keep, which stayed this machine's own (the window's
    /// own: each value is shared alone, one answered `old-hub` is one of them).
    pub kept_here: Vec<String>,
}

impl Shown {
    pub fn of(shared: &Value, connections: &Value) -> Shown {
        let texts = |value: &Value| -> Option<BTreeMap<String, String>> {
            Some(
                value
                    .as_object()?
                    .iter()
                    .filter_map(|(name, text)| Some((name.clone(), text.as_str()?.to_owned())))
                    .collect(),
            )
        };
        let all = texts(&shared["all"]);
        let mut shareable: Vec<Shareable> = connections["connections"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(shareable)
            .collect();
        // One shared already that this machine runs otherwise stays listed, as shared.
        for declaration in all
            .iter()
            .filter_map(|all| all.get("connections"))
            .filter_map(|value| serde_json::from_str::<Vec<Value>>(value).ok())
            .flatten()
        {
            let name = declaration["name"].as_str().unwrap_or_default().to_owned();
            let url = declaration["url"].as_str().unwrap_or_default().to_owned();
            match shareable.iter_mut().find(|known| known.name == name) {
                Some(known) => (known.url, known.declaration) = (url, declaration),
                None => shareable.push(Shareable {
                    name,
                    url,
                    declaration,
                }),
            }
        }
        shareable.sort_by(|a, b| a.name.cmp(&b.name));
        let naming_an_entry = connections["connections"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|listed| is_https(listed) && names_a_vault_entry(listed))
            .filter_map(|listed| listed["name"].as_str())
            .filter(|name| shareable.iter().all(|shared| shared.name != *name))
            .map(str::to_owned)
            .collect();
        Shown {
            all,
            own: shared["own"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect(),
            ignored: texts(&shared["ignored"]).unwrap_or_default(),
            hub: shared["hub"].as_str().map(str::to_owned),
            connections: shareable,
            naming_an_entry,
            defaults: texts(&shared["defaults"]).unwrap_or_default(),
            unsaved: shared["unsaved"].as_str().map(str::to_owned),
            kept_here: shared["kept_here"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect(),
        }
    }

    fn value(&self, name: &str) -> &str {
        self.all
            .as_ref()
            .and_then(|all| all.get(name))
            .map_or("", String::as_str)
    }

    /// What All machines shows of `name`: all machines' value, else Flottille's default.
    pub fn shown_value(&self, name: &str) -> &str {
        match self.value(name) {
            "" => self.defaults.get(name).map_or("", String::as_str),
            value => value,
        }
    }

    /// Whether All machines shows Flottille's default of `name`: no machine shared one.
    pub fn is_default(&self, name: &str) -> bool {
        self.all.is_some() && self.value(name).is_empty() && self.defaults.contains_key(name)
    }

    /// The names of the connections All machines shares.
    fn shared_connections(&self) -> BTreeSet<String> {
        serde_json::from_str::<Vec<Value>>(self.value("connections"))
            .unwrap_or_default()
            .iter()
            .filter_map(|declaration| declaration["name"].as_str().map(str::to_owned))
            .collect()
    }
}

/// What the field of `name` shows of `shown`: all machines' value, else Flottille's default.
fn field_shows(shown: &Shown, name: &str) -> String {
    field_text(name, shown.shown_value(name))
}

/// A word with its first letter in capital.
fn capitalized(word: &str) -> String {
    let mut letters = word.chars();
    letters
        .next()
        .map(|first| first.to_uppercase().chain(letters).collect())
        .unwrap_or_default()
}

fn is_https(listed: &Value) -> bool {
    listed["url"]
        .as_str()
        .is_some_and(|url| url.starts_with("https://"))
}

/// Whether a listed connection names a vault entry, in its requests or its program's variables.
fn names_a_vault_entry(listed: &Value) -> bool {
    ["env", "headers", "secrets"]
        .iter()
        .any(|key| !listed[key].is_null())
}

/// A listed connection that may be shared: reached over `https://`, naming no vault entry, with
/// nothing wrong in its address. Its declaration is the listing's keys alone.
fn shareable(listed: &Value) -> Option<Shareable> {
    let name = listed["name"].as_str()?.to_owned();
    let url = listed["url"].as_str()?.to_owned();
    let of_this_machine = names_a_vault_entry(listed) || !listed["command"].is_null();
    if !is_https(listed) || of_this_machine || !listed["url_fault"].is_null() {
        return None;
    }
    let declaration: Map<String, Value> = [
        "name",
        "about",
        "url",
        "only",
        "except",
        "client_id",
        "enabled",
    ]
    .iter()
    .filter(|key| !listed[**key].is_null())
    .map(|key| (key.to_string(), listed[*key].clone()))
    .collect();
    Some(Shareable {
        name,
        url,
        declaration: Value::Object(declaration),
    })
}

/// A model as a value says it: the choice and the effort.
fn chosen_of(value: &str) -> (Chosen, Option<String>) {
    match value {
        "" => (Chosen::Choice(OWN.into()), None),
        NONE => (Chosen::Choice(NONE.into()), None),
        value => {
            let slot: Value = serde_json::from_str(value).unwrap_or_default();
            let text = |key: &str| slot[key].as_str().map(str::to_owned);
            match text("provider") {
                Some(provider) => (
                    Chosen::Model(provider.into(), text("model").map(Into::into)),
                    text("effort"),
                ),
                None => (Chosen::Choice(OWN.into()), None),
            }
        }
    }
}

/// The value a choice of a model is, as `settings.share` takes it.
fn value_of(chosen: &Chosen, effort: Option<&str>) -> String {
    match chosen {
        Chosen::Choice(choice) if choice.as_ref() == NONE => NONE.to_owned(),
        Chosen::Model(provider, model) => {
            let mut slot = json!({"provider": provider.to_string()});
            if let Some(model) = model {
                slot["model"] = json!(model.to_string());
            }
            if let Some(effort) = effort {
                slot["effort"] = json!(effort);
            }
            slot.to_string()
        }
        _ => String::new(),
    }
}

/// What the sections of All machines hold that is not saved yet.
#[derive(Default)]
struct Edits {
    models: BTreeMap<&'static str, (Chosen, Option<String>)>,
    resume: Option<usize>,
    updates: Option<usize>,
    connections: Option<BTreeSet<String>>,
    /// A value chosen among words, by name: the index of its word.
    words: BTreeMap<&'static str, usize>,
    /// A value that is some of a list, by name.
    subsets: BTreeMap<&'static str, Vec<String>>,
}

#[derive(Clone)]
struct Fields {
    days: Entity<InputState>,
    remind: Entity<InputState>,
    folder: Entity<InputState>,
    limit: Entity<InputState>,
    language: Entity<InputState>,
    title_rule: Entity<InputState>,
    texts: BTreeMap<&'static str, Entity<TextareaState>>,
}

impl Fields {
    /// The fields of one line, and the value each holds.
    fn lines(&self) -> [(&Entity<InputState>, &'static str); 6] {
        [
            (&self.title_rule, "new_session_title_rule"),
            (&self.days, "sessions.end_inactive_days"),
            (&self.remind, "sessions.remind_unanswered_minutes"),
            (&self.folder, "workspaces_folder"),
            (&self.limit, "tool_results.limit"),
            (&self.language, "specs.language"),
        ]
    }
}

/// What a field shows of a value: a language's tag without its quotes.
fn field_text(name: &str, value: &str) -> String {
    match name {
        "specs.language" => serde_json::from_str::<String>(value).unwrap_or_default(),
        _ => value.to_owned(),
    }
}

/// The value a field's text is: a language's tag in quotes, and nothing for an empty field.
fn field_value(name: &str, text: &str) -> String {
    match (name, text) {
        (_, "") => String::new(),
        ("specs.language", text) => json!(text).to_string(),
        (_, text) => text.to_owned(),
    }
}

/// The words a list value holds.
fn listed(value: &str) -> Vec<String> {
    serde_json::from_str(value).unwrap_or_default()
}

/// The two ends of a choice between nothing shared and two values.
const RESUME: [&str; 3] = ["", "true", "false"];
const UPDATES: [&str; 4] = ["", "automatically", "install", "never"];

pub struct AllSettings {
    shell: crate::commands::ShellOf,
    shown: Option<Shown>,
    edits: Edits,
    fields: Option<Fields>,
    /// The connections of All machines' list, as they come and go.
    rows: RefCell<Listing<Shareable>>,
    /// A save, or the way back to all machines' value, waits for the daemon.
    waiting: bool,
    _subscriptions: Vec<Subscription>,
}

impl AllSettings {
    pub fn new(shell: crate::commands::ShellOf) -> Self {
        Self {
            shell,
            shown: None,
            edits: Edits::default(),
            fields: None,
            rows: RefCell::new(Listing::default()),
            waiting: false,
            _subscriptions: Vec::new(),
        }
    }

    pub fn shown(&self) -> Option<&Shown> {
        self.shown.as_ref()
    }

    pub fn days_field(&self) -> Option<&Entity<InputState>> {
        self.fields.as_ref().map(|fields| &fields.days)
    }

    pub fn remind_field(&self) -> Option<&Entity<InputState>> {
        self.fields.as_ref().map(|fields| &fields.remind)
    }

    pub fn folder_field(&self) -> Option<&Entity<InputState>> {
        self.fields.as_ref().map(|fields| &fields.folder)
    }

    /// The field of the guidance text `name` (`rules`, `judge.guidance`…).
    pub fn text_field(&self, name: &str) -> Option<&Entity<TextareaState>> {
        self.fields
            .as_ref()
            .and_then(|fields| fields.texts.get(name))
    }

    pub fn limit_field(&self) -> Option<&Entity<InputState>> {
        self.fields.as_ref().map(|fields| &fields.limit)
    }

    pub fn language_field(&self) -> Option<&Entity<InputState>> {
        self.fields.as_ref().map(|fields| &fields.language)
    }

    pub fn title_rule_field(&self) -> Option<&Entity<InputState>> {
        self.fields.as_ref().map(|fields| &fields.title_rule)
    }

    /// The values of the block `part` of a machine's page that the machine holds itself.
    pub fn own_of(&self, part: &str) -> Vec<String> {
        let Some(shown) = &self.shown else {
            return Vec::new();
        };
        let names = names_on_a_machine(part);
        shown
            .own
            .iter()
            .filter(|own| {
                names.contains(&own.as_str())
                    || (part == "connections" && own.starts_with("connections."))
            })
            .cloned()
            .collect()
    }

    /// Why a value of the block `part` is ignored on the machine, each said once.
    fn ignored_of(&self, part: &str) -> Option<SharedString> {
        let shown = self.shown.as_ref()?;
        let said: Vec<String> = names_on_a_machine(part)
            .iter()
            .filter_map(|name| {
                let why = shown.ignored.get(*name)?;
                Some(match part {
                    "review" => format!("{}: {why}.", model_label(name)),
                    _ => format!("All machines' value: {why}."),
                })
            })
            .collect();
        (!said.is_empty()).then(|| said.join("\n").into())
    }

    /// Drops the machine's own values `names`: they follow all machines again.
    pub fn use_all(&mut self, names: Vec<String>, cx: &mut Context<Self>) {
        if self.waiting || names.is_empty() {
            return;
        }
        self.waiting = true;
        perform_later(&self.shell, Command::AllSettingsUseAll { names }, cx);
        cx.notify();
    }

    /// What the daemon holds of `name`, as a field or a choice shows it.
    fn text(&self, name: &str) -> String {
        self.shown
            .as_ref()
            .map_or_else(String::new, |shown| shown.value(name).to_owned())
    }

    /// The values `section` would change, by name: those that differ from all machines'.
    fn changed(&self, section: &str, cx: &gpui_kit::App) -> Vec<(String, String)> {
        let Some(shown) = self.shown.as_ref().filter(|shown| shown.all.is_some()) else {
            return Vec::new();
        };
        let mut changed = Vec::new();
        for name in names_of(section) {
            let was = shown.value(name);
            // A value shown at Flottille's default changes once it says another; emptied, it
            // shares nothing.
            let from_default = |now: String| -> Option<String> {
                match now.is_empty() {
                    true => (!was.is_empty()).then(String::new),
                    false => (now != shown.shown_value(name)).then_some(now),
                }
            };
            let now = match *name {
                "tool_results.limit" | "specs.language" => {
                    self.fields.as_ref().and_then(|fields| {
                        let (field, _) = fields.lines().into_iter().find(|(_, of)| of == name)?;
                        from_default(field_value(name, field.read(cx).value().trim()))
                    })
                }
                name if TEXTS.contains(&name) => self.fields.as_ref().and_then(|fields| {
                    from_default(fields.texts.get(name)?.read(cx).value().to_string())
                }),
                name if !words_of(name).is_empty() => self
                    .edits
                    .words
                    .get(name)
                    .and_then(|at| from_default(words_of(name)[*at].0.to_owned())),
                name if SUBSETS.iter().any(|(of, _, _)| *of == name) => {
                    self.edits.subsets.get(name).and_then(|chosen| {
                        (*chosen != listed(shown.shown_value(name)))
                            .then(|| json!(chosen).to_string())
                    })
                }
                "sessions.end_inactive_days" => self
                    .fields
                    .as_ref()
                    .map(|fields| fields.days.read(cx).value().trim().to_owned()),
                "sessions.remind_unanswered_minutes" => self
                    .fields
                    .as_ref()
                    .map(|fields| fields.remind.read(cx).value().trim().to_owned()),
                "new_session_title_rule" => self
                    .fields
                    .as_ref()
                    .map(|fields| fields.title_rule.read(cx).value().trim().to_owned()),
                "workspaces_folder" => self
                    .fields
                    .as_ref()
                    .map(|fields| fields.folder.read(cx).value().trim().to_owned()),
                "sessions.resume_at_reset" => self.edits.resume.map(|at| RESUME[at].to_owned()),
                "update.check" => self.edits.updates.map(|at| UPDATES[at].to_owned()),
                "connections" => self.edits.connections.as_ref().and_then(|chosen| {
                    (*chosen != shown.shared_connections()).then(|| {
                        let declarations: Vec<&Value> = shown
                            .connections
                            .iter()
                            .filter(|connection| chosen.contains(&connection.name))
                            .map(|connection| &connection.declaration)
                            .collect();
                        match declarations.is_empty() {
                            true => String::new(),
                            false => json!(declarations).to_string(),
                        }
                    })
                }),
                name => self.edits.models.get(name).and_then(|(chosen, effort)| {
                    ((chosen.clone(), effort.clone()) != chosen_of(was))
                        .then(|| value_of(chosen, effort.as_deref()))
                }),
            };
            if let Some(now) = now.filter(|now| now != was) {
                changed.push(((*name).to_owned(), now));
            }
        }
        changed
    }

    /// Saves what `section` changed, for all machines.
    pub fn save(&mut self, section: &'static str, cx: &mut Context<Self>) {
        let values = self.changed(section, cx);
        if self.waiting || values.is_empty() {
            return;
        }
        self.waiting = true;
        perform_later(&self.shell, Command::AllSettingsShare { values }, cx);
        cx.notify();
    }

    /// The daemon's answer to a read, a save or the way back (`written`: `Some(true)` a save).
    pub fn answered(
        &mut self,
        said: Result<Shown, String>,
        written: Option<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if written.is_some() {
            self.waiting = false;
        }
        let partly = said.as_ref().ok().and_then(|shown| shown.unsaved.clone());
        match (written, &said) {
            (Some(true), Ok(_)) if partly.is_some() => toast(
                Toast::failure("Partly saved").detail(partly.clone().unwrap_or_default()),
                cx,
            ),
            (Some(true), Ok(shown)) => toast(
                match shown.hub.as_deref() {
                    Some("later") => Toast::success("Saved on this machine").detail(
                        "The hub is out of reach: the other machines get it once it answers.",
                    ),
                    Some("old-hub") => Toast::failure("Saved on this machine only")
                        .detail(hub_lacks(&shown.kept_here.join(", "))),
                    _ => Toast::success("Saved for all machines")
                        .detail("A machine that chose its own keeps it."),
                },
                cx,
            ),
            (Some(true), Err(why)) => {
                toast(Toast::failure("Not saved").detail(why.clone()), cx);
            }
            (Some(false), Ok(_)) => toast(Toast::success("Using all machines' value"), cx),
            (Some(false), Err(why)) => toast(
                Toast::failure("All machines' value is not used").detail(why.clone()),
                cx,
            ),
            (None, _) => {}
        }
        // Saved in part: the values read again, what was typed and not saved kept, as a read.
        let written = if partly.is_some() { None } else { written };
        if let Ok(mut shown) = said {
            // A save's answer names no connection: those read before stay listed.
            if written.is_some()
                && let Some(before) = &self.shown
            {
                for connection in &before.connections {
                    if shown
                        .connections
                        .iter()
                        .all(|known| known.name != connection.name)
                    {
                        shown.connections.push(connection.clone());
                    }
                }
                shown.connections.sort_by(|a, b| a.name.cmp(&b.name));
            }
            if written == Some(true) {
                self.edits = Edits::default();
            }
            if let Some(fields) = &self.fields {
                for (field, name) in fields.lines() {
                    let was = self.field_shows(name);
                    let typed = field.read(cx).value().to_string();
                    // Typing in progress is kept when a read comes back.
                    if written == Some(true) || typed == was {
                        let now = field_shows(&shown, name);
                        field.update(cx, |field, cx| field.set_value(now, window, cx));
                    }
                }
                for (name, field) in &fields.texts {
                    let was = self.field_shows(name);
                    let typed = field.read(cx).value().to_string();
                    if written == Some(true) || typed == was {
                        let now = field_shows(&shown, name);
                        field.update(cx, |field, cx| field.set_value(now, window, cx));
                    }
                }
            }
            self.shown = Some(shown);
        }
        cx.notify();
    }

    /// What the field of `name` shows of the values read.
    fn field_shows(&self, name: &str) -> String {
        self.shown
            .as_ref()
            .map_or_else(String::new, |shown| field_shows(shown, name))
    }

    /// Whether the fields are made: they are before the page is drawn.
    pub fn has_fields(&self) -> bool {
        self.fields.is_some()
    }

    /// Makes the fields, once, before the page draws them: drawing writes nothing (#2019).
    pub fn make_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.fields.is_some() {
            return;
        }
        let days = line_field("30, or off", window, cx);
        let remind = line_field("3, or off", window, cx);
        let folder = line_field("~/work/<project>-ws", window, cx);
        let limit = line_field("8000, or off", window, cx);
        let language = line_field("en, fr-FR", window, cx);
        let title_rule = line_field("Start with the ticket's key, then what is done", window, cx);
        let texts: BTreeMap<&'static str, Entity<TextareaState>> = TEXTS
            .iter()
            .map(|name| {
                let field = cx.new(|cx| {
                    let mut field = TextareaState::new(window, cx).auto_grow(6, 18);
                    follow_theme(&mut field, cx);
                    field
                });
                (*name, field)
            })
            .collect();
        let fields = Fields {
            days,
            remind,
            folder,
            limit,
            language,
            title_rule,
            texts,
        };
        for (field, name) in fields.lines() {
            let text = self.field_shows(name);
            field.update(cx, |field, cx| field.set_value(text, window, cx));
            self._subscriptions
                .push(cx.subscribe(field, |_, _, event, cx| {
                    if matches!(event, InputEvent::Change) {
                        cx.notify();
                    }
                }));
        }
        for (name, field) in &fields.texts {
            let text = self.field_shows(name);
            field.update(cx, |field, cx| field.set_value(text, window, cx));
            // Its edge follows the focus.
            self._subscriptions
                .push(cx.subscribe(field, |_, _, event, cx| {
                    if matches!(
                        event,
                        InputEvent::Change | InputEvent::Focus | InputEvent::Blur
                    ) {
                        cx.notify();
                    }
                }));
        }
        self.fields = Some(fields);
    }

    /// The line under a value no machine shared: what it shows is Flottille's default. It unfolds
    /// and folds away with its gap.
    fn default_line(&self, name: &str, cx: &gpui_kit::App) -> AnyElement {
        let p = palette(cx);
        let id = name.replace('.', "-");
        let shown = self
            .shown
            .as_ref()
            .is_some_and(|shown| shown.is_default(name));
        presence(
            ElementId::Name(format!("all-{id}-default-block").into()),
            shown,
            div().pt(space::XS).child(
                div()
                    .id(ElementId::Name(format!("all-{id}-default").into()))
                    .reads(DEFAULT_SAID)
                    .text_size(px(12.5))
                    .text_color(p.mute)
                    .child(DEFAULT_SAID)
                    .test_support(),
            ),
        )
        .into_any_element()
    }

    /// The guidance text `name` in its field, with the line that says it is the default. Its edge
    /// moves to the focus colour over `HOVER` as the field takes the focus, and back. The kit has
    /// no text area of its own (a candidate for it).
    fn text_block(
        this: &Entity<Self>,
        name: &'static str,
        fields: &Fields,
        window: &mut Window,
        cx: &mut gpui_kit::App,
    ) -> AnyElement {
        let p = palette(cx);
        let id = name.replace('.', "-");
        let field = fields.texts.get(name).cloned();
        let focused = field
            .as_ref()
            .is_some_and(|field| field.focus_handle(cx).contains_focused(window, cx));
        let focus = fade(
            ElementId::Name(format!("all-{id}-focus").into()),
            focused,
            HOVER,
            window,
            cx,
        );
        div()
            .flex()
            .flex_col()
            .child(Field::new(
                ElementId::Name(format!("all-{id}").into()),
                text_label(name),
                div()
                    .id(ElementId::Name(format!("all-{id}-box").into()))
                    .min_h(px(96.))
                    .px(space::MD)
                    .py(space::SM)
                    .rounded(px(8.))
                    .bg(p.field)
                    .border_1()
                    .border_color(mix(p.line2, p.focus_line, focus))
                    .text_size(px(12.5))
                    .children(field)
                    .test_support(),
            ))
            .child(this.read(cx).default_line(name, cx))
            .into_any_element()
    }

    /// A value chosen among words, as a segmented control.
    fn words(
        &self,
        name: &'static str,
        label: &'static str,
        this: &Entity<Self>,
        cx: &App,
    ) -> AnyElement {
        let words = words_of(name);
        let chosen = self.edits.words.get(name).copied().unwrap_or_else(|| {
            let value = self
                .shown
                .as_ref()
                .map_or("", |shown| shown.shown_value(name));
            words.iter().position(|(v, _)| *v == value).unwrap_or(0)
        });
        let keys: Vec<(&'static str, &'static str)> = words
            .iter()
            .map(|(value, said)| (value.trim_matches('"'), *said))
            .collect();
        let this = this.downgrade();
        let id = name.replace('.', "-");
        div()
            .flex()
            .flex_col()
            .child(
                Segmented::new(
                    ElementId::Name(format!("all-{id}").into()),
                    label,
                    keys,
                    chosen,
                )
                .on_choose(move |index, _, cx| {
                    this.update(cx, |this, cx| {
                        this.edits.words.insert(name, index);
                        cx.notify();
                    })
                    .ok();
                }),
            )
            .child(self.default_line(name, cx))
            .into_any_element()
    }

    /// A value that is some of a list: a switch for each of its options.
    fn subset(
        &self,
        name: &'static str,
        offered: &[crate::extensions::Listed],
        this: &Entity<Self>,
        cx: &App,
    ) -> AnyElement {
        let (_, extension, key) = SUBSETS
            .iter()
            .find(|(of, _, _)| *of == name)
            .copied()
            .expect("a list value");
        let setting = offered
            .iter()
            .find(|listed| listed.name == extension)
            .and_then(|listed| listed.settings.iter().find(|setting| setting.key == key));
        let (label, options) = setting.map_or((String::new(), Vec::new()), |setting| {
            (setting.label.clone(), setting.options.clone())
        });
        let chosen = self.edits.subsets.get(name).cloned().unwrap_or_else(|| {
            listed(
                self.shown
                    .as_ref()
                    .map_or("", |shown| shown.shown_value(name)),
            )
        });
        let id = name.replace('.', "-");
        let switches = options.iter().map(|option| {
            let on = chosen.contains(option);
            let this = this.downgrade();
            let (chosen, option, options) = (chosen.clone(), option.clone(), options.clone());
            Switch::new(
                ElementId::Name(format!("all-{id}-{option}").into()),
                on,
                capitalized(&option),
            )
            .disabled(self.waiting)
            .on_click(move |_, _, cx| {
                // In the options' order, whatever order they were chosen in.
                let list: Vec<String> = options
                    .iter()
                    .filter(|word| (**word == option) != chosen.contains(word))
                    .cloned()
                    .collect();
                this.update(cx, |this, cx| {
                    this.edits.subsets.insert(name, list);
                    cx.notify();
                })
                .ok();
            })
        });
        let p = palette(cx);
        div()
            .flex()
            .flex_col()
            .gap(space::SM)
            .child(
                div()
                    .id(ElementId::Name(format!("all-{id}-label").into()))
                    .text_size(px(12.5))
                    .text_color(p.text)
                    .child(label)
                    .test_support(),
            )
            .children(switches)
            .child(self.default_line(name, cx))
            .into_any_element()
    }

    /// The model `name`, as every model of Settings is chosen: each machine's own, none where
    /// that is a choice, or a model of this machine's providers.
    fn model(
        &self,
        name: &'static str,
        models: Vec<ModelEntry>,
        this: &Entity<Self>,
    ) -> ModelChoice {
        let (chosen, effort) = self
            .edits
            .models
            .get(name)
            .cloned()
            .unwrap_or_else(|| chosen_of(&self.text(name)));
        let this = this.downgrade();
        let mut choice = ModelChoice::new(format!("all-{name}"), model_label(name), chosen).choice(
            OWN,
            "Each machine's own",
            "Nothing is shared: each machine keeps what it has.",
        );
        choice = match name {
            "judge" => choice.choice(NONE, "No judge", "Auto asks like Ask."),
            "compactor" => choice.choice(NONE, "No compaction model", "The agents' own."),
            _ => choice,
        };
        choice
            .models(models)
            .effort(effort.map(Into::into))
            .disabled(self.shown.is_none() || self.waiting)
            .on_choose(move |chosen, effort, _, cx| {
                this.update(cx, |this, cx| {
                    let effort = effort.map(|effort| effort.to_string());
                    this.edits.models.insert(name, (chosen, effort));
                    cx.notify();
                })
                .ok();
            })
    }

    /// The section `section` of All machines, its models offered from `models` (without
    /// `efforts` for the judge, which takes none).
    pub fn section(
        this: &Entity<Self>,
        section: &'static str,
        models: Vec<ModelEntry>,
        offered: &[crate::extensions::Listed],
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        // Drawn from what it holds, read: a view written while the page draws has every view
        // that read it drawn again (#2019). Its fields are made before.
        let fields = this
            .read(cx)
            .fields
            .clone()
            .expect("the fields are made before All machines is drawn");
        let mut texts: BTreeMap<&str, AnyElement> = names_of(section)
            .iter()
            .filter(|name| TEXTS.contains(name))
            .map(|name| (*name, Self::text_block(this, name, &fields, window, cx)))
            .collect();
        let mut text = |name: &str| texts.remove(name).expect("a guidance text of the section");
        let s = this.read(cx);
        let p = palette(cx);
        let card = || {
            div()
                .p(space::LG)
                .flex()
                .flex_col()
                .gap(space::MD)
                .rounded(px(12.))
                .bg(p.card)
                .border_1()
                .border_color(p.line)
        };
        let (title, sentence, body): (&str, &str, AnyElement) = match section {
            "all-new-sessions" => (
                "New sessions",
                "What a session starts on, and how it is titled, on every machine that \
                 chose nothing.",
                card()
                    .child(s.model("new_session", models, this))
                    .child(
                        Field::new(
                            "all-title-rule",
                            "Title rule",
                            boxed("all-title-rule-box", Input::new(&fields.title_rule), cx),
                        )
                        .optional()
                        .hint(
                            "One line, in your words; a project's own rule wins. Empty: \
                             each machine's own.",
                        ),
                    )
                    .into_any_element(),
            ),
            "all-models" => {
                let without_efforts: Vec<ModelEntry> = models
                    .iter()
                    .map(|model| model.clone().efforts(Vec::<SharedString>::new()))
                    .collect();
                let mut body = card();
                for name in names_of(section) {
                    let offered = match *name {
                        "judge" => without_efforts.clone(),
                        _ => models.clone(),
                    };
                    body = body.child(s.model(name, offered, this));
                }
                (
                    "Models",
                    "A machine that lacks a model ignores it there, and says so.",
                    body.into_any_element(),
                )
            }
            "all-sessions" => {
                let chosen = s.edits.resume.unwrap_or_else(|| {
                    let value = s.text("sessions.resume_at_reset");
                    RESUME.iter().position(|v| *v == value).unwrap_or(0)
                });
                let this = this.downgrade();
                let resume = Segmented::new(
                    "all-resume",
                    "Resume when the quota resets",
                    [("own", "Each machine's own"), ("on", "On"), ("off", "Off")],
                    chosen,
                )
                .on_choose(move |index, _, cx| {
                    this.update(cx, |this, cx| {
                        this.edits.resume = Some(index);
                        cx.notify();
                    })
                    .ok();
                });
                (
                    "Sessions",
                    "",
                    card()
                        .child(
                            Field::new(
                                "all-days",
                                "End inactive sessions after (days)",
                                boxed_short("all-days-box", Input::new(&fields.days), cx),
                            )
                            .optional()
                            .hint("1 to 90, or off. Empty: each machine's own."),
                        )
                        .child(resume)
                        .child(
                            Field::new(
                                "all-remind",
                                "Remind agents of what is unanswered after (minutes)",
                                boxed_short("all-remind-box", Input::new(&fields.remind), cx),
                            )
                            .optional()
                            .hint("1 to 30, or off. Empty: each machine's own."),
                        )
                        .into_any_element(),
                )
            }
            "all-workspaces" => (
                "Workspaces folder",
                "",
                card()
                    .child(
                        Field::new(
                            "all-folder",
                            "Where workspaces go",
                            boxed("all-folder-box", Input::new(&fields.folder), cx),
                        )
                        .optional()
                        .hint(
                            "A folder under your home holding <project>. Empty: each \
                             machine's own.",
                        ),
                    )
                    .into_any_element(),
            ),
            "all-updates" => {
                let chosen = s.edits.updates.unwrap_or_else(|| {
                    let value = s.text("update.check");
                    UPDATES.iter().position(|v| *v == value).unwrap_or(0)
                });
                let this = this.downgrade();
                // Four choices of a form saved as one, their words long: a select (rule 4), never a
                // segmented choice, which acts at once.
                let check = Field::new(
                    "all-update-check-field",
                    "Updates",
                    Select::new(
                        "all-update-check",
                        [
                            ("own", "Each machine's own"),
                            ("automatically", "Check only"),
                            ("install", "Install when idle"),
                            ("never", "Never"),
                        ]
                        .map(|(key, title)| SelectOption::new(key, title)),
                        chosen,
                    )
                    .on_choose(move |index, _, cx| {
                        this.update(cx, |this, cx| {
                            this.edits.updates = Some(index);
                            cx.notify();
                        })
                        .ok();
                    }),
                );
                (
                    "Updates",
                    CHANNEL_STAYS,
                    card().child(check).into_any_element(),
                )
            }
            "all-rules" => (
                "Rules",
                "How every agent works, on each machine that wrote none of its own.",
                card().child(text("rules")).into_any_element(),
            ),
            "all-guidance" => (
                "Guidance",
                "What the Auto judge and the compaction model follow, on each machine that \
                 wrote none of its own.",
                card()
                    .child(text("judge.guidance"))
                    .child(text("compaction.guidance"))
                    .into_any_element(),
            ),
            "all-review" => {
                let mut body = card().child(s.subset("review.passes", offered, this, cx));
                for name in [
                    "review.guidance",
                    "review.guidance.spec",
                    "review.guidance.bugs",
                    "review.guidance.standards",
                    "review.guidance.security",
                ] {
                    body = body.child(text(name));
                }
                (
                    "Review",
                    "What a review checks, and the guidance of its checks.",
                    body.into_any_element(),
                )
            }
            "all-tool-results" => (
                "Long tool results",
                "",
                card()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                Field::new(
                                    "all-tool-results-limit",
                                    "Cut a result longer than (characters)",
                                    boxed_short(
                                        "all-tool-results-limit-box",
                                        Input::new(&fields.limit),
                                        cx,
                                    ),
                                )
                                .hint("4000 or more, or off. Empty: each machine's own."),
                            )
                            .child(s.default_line("tool_results.limit", cx)),
                    )
                    .child(s.words(
                        "tool_results.unchanged",
                        "Say a page read already is unchanged",
                        this,
                        cx,
                    ))
                    .child(s.words(
                        "tool_results.outline",
                        "Offer the outline of a file",
                        this,
                        cx,
                    ))
                    .child(s.words("tool_results.filters", "Filter command output", this, cx))
                    .into_any_element(),
            ),
            "all-appearance" => (
                "Appearance",
                THEMES_STAY,
                card()
                    .child(s.words("appearance.shade", "Shade", this, cx))
                    .into_any_element(),
            ),
            "all-specs" => (
                "Specs",
                "",
                card()
                    .child(s.words("specs.mode", "From a ticket", this, cx))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                Field::new(
                                    "all-specs-language",
                                    "Written in",
                                    boxed_short(
                                        "all-specs-language-box",
                                        Input::new(&fields.language),
                                        cx,
                                    ),
                                )
                                .hint("A language tag. Empty: each machine's own."),
                            )
                            .child(s.default_line("specs.language", cx)),
                    )
                    .into_any_element(),
            ),
            "all-subscriptions" => {
                let mut body = card();
                for name in names_of(section) {
                    body = body.child(s.subset(name, offered, this, cx));
                }
                (
                    "Automatic subscriptions",
                    "What a session is subscribed to by itself.",
                    body.into_any_element(),
                )
            }
            _ => (
                "Connections",
                "Reached over https:// and naming no vault entry. Each machine signs in for \
                 itself: no sign-in is shared.",
                s.connection_switches(card(), this, cx),
            ),
        };
        let save = div()
            .flex()
            .justify_end()
            // Not drawn at rest: it unfolds once something differs from what is saved.
            .child(presence(
                ElementId::Name(format!("{section}-save-block").into()),
                !s.changed(section, cx).is_empty(),
                div().pt(space::MD).child(
                    Button::primary(SharedString::from(format!("{section}-save")), "Save")
                        .disabled(s.waiting)
                        .on_click({
                            let this = this.downgrade();
                            move |_, _, cx| {
                                this.update(cx, |this, cx| this.save(section, cx)).ok();
                            }
                        }),
                ),
            ));
        let mut drawn = Section::new(SharedString::from(section.to_owned()), title.to_owned());
        if !sentence.is_empty() {
            drawn = drawn.sentence(sentence.to_owned());
        }
        drawn
            .child(div().flex().flex_col().child(body).child(save))
            .into_any_element()
    }

    /// A switch for each connection that may be shared, in a list: one that comes unfolds, one
    /// that goes folds away.
    fn connection_switches(
        &self,
        card: gpui_kit::Div,
        this: &Entity<Self>,
        cx: &App,
    ) -> AnyElement {
        let Some(shown) = self.shown.clone() else {
            return card.into_any_element();
        };
        let now = cx.background_executor().now();
        let reduce = cx.reduce_motion();
        let listed = shown.connections.iter();
        self.rows.borrow_mut().sync(
            listed.map(|connection| (connection.name.clone(), connection.clone())),
            now,
            reduce,
        );
        let chosen = self
            .edits
            .connections
            .clone()
            .unwrap_or_else(|| shown.shared_connections());
        let mut card = card;
        let drawn: Vec<_> = self
            .rows
            .borrow()
            .rows()
            .map(|row| (row.placement, row.value.clone()))
            .collect();
        for (placement, connection) in drawn {
            let name = connection.name.clone();
            let on = chosen.contains(&name);
            let this = this.downgrade();
            let chosen = chosen.clone();
            let switch = Switch::new(
                SharedString::from(format!("all-connection-{name}")),
                on,
                format!("Share {name} with every machine"),
            )
            .hint(connection.url.clone())
            .disabled(self.waiting)
            .on_click(move |_, _, cx| {
                let mut chosen = chosen.clone();
                match on {
                    true => chosen.remove(&name),
                    false => chosen.insert(name.clone()),
                };
                this.update(cx, |this, cx| {
                    this.edits.connections = Some(chosen);
                    cx.notify();
                })
                .ok();
            });
            let id = ElementId::Name(format!("all-connection-{}-row", connection.name).into());
            card = card.child(Item::new(id, placement, switch).gap(space::MD));
        }
        let none = EmptyLine::new("all-connections-none", Icon::Lucide("plug"), NO_CONNECTION);
        let kept = (!shown.naming_an_entry.is_empty())
            .then(|| SharedString::from(names_an_entry(&shown.naming_an_entry.join(", "))));
        let mute = palette(cx).mute;
        // Said where the user shares them: it unfolds with the first one and folds away with
        // the last.
        let kept = presence_of("all-connections-kept-block", kept, move |said| {
            div()
                .id("all-connections-kept")
                .reads(said.clone())
                .pt(space::SM)
                .text_size(px(12.5))
                .text_color(mute)
                .child(said)
                .test_support()
                .into_any_element()
        });
        div()
            .flex()
            .flex_col()
            .child(presence(
                "all-connections-list-block",
                !self.rows.borrow().is_empty(),
                card,
            ))
            .child(presence(
                "all-connections-none-block",
                shown.connections.is_empty() && shown.naming_an_entry.is_empty(),
                none,
            ))
            .child(kept)
            .into_any_element()
    }
}

/// What all machines have to do with the section `part` of a machine's page: said on the section
/// itself, its mark at the right of its heading and its lines under it (#1689).
#[derive(Clone)]
pub struct Scope {
    shared: Entity<AllSettings>,
    part: &'static str,
    hub: bool,
    of: Option<String>,
    /// The section is the machine's alone: it says so, and nothing else.
    only: bool,
}

impl Scope {
    /// The scope of the section `part`, which is the machine's alone, while the machine has a hub
    /// or not.
    pub fn machine_only(shared: &Entity<AllSettings>, part: &'static str, hub: bool) -> Self {
        Self {
            shared: shared.clone(),
            part,
            hub,
            of: None,
            only: true,
        }
    }

    /// The scope of the section `part` of the page of `of` (this machine's when None), while the
    /// machine has a hub or not; None for a section all machines have nothing to do with.
    pub fn of_part(
        shared: &Entity<AllSettings>,
        part: &'static str,
        hub: bool,
        of: Option<&str>,
    ) -> Option<Self> {
        (stays(part).is_some() || !names_on_a_machine(part).is_empty()).then(|| Self {
            shared: shared.clone(),
            part,
            hub,
            of: of.map(str::to_owned),
            only: false,
        })
    }
}

impl Scope {
    fn same(&self, other: &Self) -> bool {
        self.shared == other.shared
            && self.part == other.part
            && self.hub == other.hub
            && self.of == other.of
            && self.only == other.only
    }
}

/// The scope a view that draws its own section is given by the page that shows it: it draws
/// again when the scope changes and when what all machines hold does.
#[derive(Default)]
pub struct ScopeSlot {
    scope: Option<Scope>,
    _observed: Option<Subscription>,
}

impl ScopeSlot {
    pub fn get(&self) -> Option<&Scope> {
        self.scope.as_ref()
    }

    /// Whether it holds `scope` already.
    pub fn holds(&self, scope: &Option<Scope>) -> bool {
        match (&self.scope, scope) {
            (Some(was), Some(is)) => was.same(is),
            (None, None) => true,
            _ => false,
        }
    }

    /// Sets the scope of the view `cx` is of; nothing happens when it is the same.
    pub fn set<V: 'static>(&mut self, scope: Option<Scope>, cx: &mut Context<V>) {
        if self.holds(&scope) {
            return;
        }
        self._observed = scope
            .as_ref()
            .map(|scope| cx.observe(&scope.shared, |_, _, cx| cx.notify()));
        self.scope = scope;
        cx.notify();
    }
}

/// `section` with its scope while the machine has a hub: the mark of where its values come from,
/// with the way back, at the right of its heading, as a field's is at the right of its label;
/// under the heading, what stays the machine's and why a value of all machines is ignored there.
/// A section of the machine alone has only its mark, which says so. Each fades or unfolds in, and
/// out.
pub fn scoped(section: Section, scope: Option<&Scope>, cx: &gpui_kit::App) -> Section {
    let Some(Scope {
        shared,
        part,
        hub,
        of,
        only,
    }) = scope.cloned()
    else {
        return section;
    };
    if only {
        let line = crate::settings::MACHINE_ONLY_LINE;
        return section.trailing(OnlyMark::new(format!("settings-only-{part}"), line, hub));
    }
    let p = palette(cx);
    let read = shared.read(cx);
    let own = match hub {
        true => read.own_of(part),
        false => Vec::new(),
    };
    let ignored = read.ignored_of(part).filter(|_| hub);
    let line = move |id: String, said: SharedString| {
        div().pt(space::SM).child(
            div()
                .id(ElementId::Name(id.into()))
                .reads(said.clone())
                .text_size(px(12.5))
                .text_color(p.mute)
                .child(said)
                .test_support(),
        )
    };
    let stays = stays(part).map(|said| {
        presence(
            ElementId::Name(format!("settings-stays-{part}-block").into()),
            hub,
            line(format!("settings-stays-{part}"), said.into()),
        )
    });
    let to = shared.downgrade();
    // A section holds several settings: it says This machine while any one is the machine's own.
    let mark = SharedMark::new(format!("shared-{part}"))
        .shown(hub)
        .own(!own.is_empty())
        .machine(of)
        .on_reset(move |_, cx| {
            let own = own.clone();
            to.update(cx, |shared, cx| shared.use_all(own, cx)).ok();
        });
    let ignored = presence_of(
        ElementId::Name(format!("shared-{part}-ignored-block").into()),
        ignored,
        move |said: SharedString| line(format!("shared-{part}-ignored"), said).into_any_element(),
    );
    section
        .trailing(mark)
        .under(div().flex().flex_col().children(stays).child(ignored))
}

/// `section`, the block `part` of a machine's page, with what all machines have to do with it
/// while the machine has a hub: what stays the machine's, why a value of all machines is ignored
/// there, and, above it, the mark of where its values come from with the way back, which names
/// `of` (the other machine whose page this is) where the machine changed them. Each unfolds and
/// folds away.
pub fn around(
    shared: &Entity<AllSettings>,
    part: &'static str,
    hub: bool,
    of: Option<&str>,
    section: AnyElement,
    cx: &gpui_kit::App,
) -> AnyElement {
    if stays(part).is_none() && names_on_a_machine(part).is_empty() {
        return section;
    }
    let p = palette(cx);
    let read = shared.read(cx);
    let own = match hub {
        true => read.own_of(part),
        false => Vec::new(),
    };
    let ignored = read.ignored_of(part).filter(|_| hub);
    let line = |id: String, said: SharedString| {
        div().pb(space::SM).child(
            div()
                .id(ElementId::Name(id.into()))
                .reads(said.clone())
                .text_size(px(12.5))
                .text_color(p.mute)
                .child(said)
                .test_support(),
        )
    };
    let stays = stays(part).map(|said| {
        presence(
            ElementId::Name(format!("settings-stays-{part}-block").into()),
            hub,
            line(format!("settings-stays-{part}"), said.into()),
        )
    });
    let mine = !own.is_empty();
    let to = shared.downgrade();
    // The block's own line above it, which unfolds with the hub: where its values come from. A
    // block holds several settings, so it says This machine while any one is the machine's own.
    let mark = presence(
        ElementId::Name(format!("shared-{part}-block").into()),
        hub,
        div().pb(space::SM).child(
            SharedMark::new(format!("shared-{part}"))
                .own(mine)
                .machine(of.map(str::to_owned))
                .on_reset(move |_, cx| {
                    let own = own.clone();
                    to.update(cx, |shared, cx| shared.use_all(own, cx)).ok();
                }),
        ),
    );
    let muted = p.mute;
    div()
        .flex()
        .flex_col()
        .child(mark)
        .children(stays)
        .child(presence_of(
            ElementId::Name(format!("shared-{part}-ignored-block").into()),
            ignored,
            move |said: SharedString| {
                div()
                    .pb(space::SM)
                    .child(
                        div()
                            .id(ElementId::Name(format!("shared-{part}-ignored").into()))
                            .reads(said.clone())
                            .text_size(px(12.5))
                            .text_color(muted)
                            .child(said)
                            .test_support(),
                    )
                    .into_any_element()
            },
        ))
        .child(section)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_s_value_says_its_choice_and_is_said_back() {
        for value in [
            "",
            "none",
            r#"{"effort":"high","model":"large","provider":"claude"}"#,
        ] {
            let (chosen, effort) = chosen_of(value);
            let said = value_of(&chosen, effort.as_deref());
            assert_eq!(chosen_of(&said), (chosen, effort), "{value}");
        }
    }

    #[test]
    fn only_a_connection_naming_nothing_over_https_may_be_shared() {
        let listed = |extra: Value| {
            let mut listed = json!({"name": "notes", "about": "Notes.",
                "url": "https://notes.invalid/mcp", "url_fault": null, "state": "ready"});
            for (key, value) in extra.as_object().unwrap() {
                listed[key] = value.clone();
            }
            shareable(&listed)
        };
        let plain = listed(json!({})).unwrap();
        assert_eq!(
            plain.declaration,
            json!({"name": "notes", "about": "Notes.", "url": "https://notes.invalid/mcp"})
        );
        assert!(listed(json!({"secrets": [{"entry": "token"}]})).is_none());
        assert!(listed(json!({"url": "http://127.0.0.1/mcp"})).is_none());
        assert!(listed(json!({"url_fault": "url: no"})).is_none());
    }
}

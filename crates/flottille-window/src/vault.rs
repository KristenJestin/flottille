//! The vault in Settings (`docs/vault.md`): the user's secrets, kept by the keyring, that agents
//! use through Flottille's tools and never see. The page lists the entries' metadata; a secret is
//! typed in a masked field, sent to the daemon (`vault.set`) and cleared from the field at once,
//! and never shown again: editing an entry keeps its secret unless a new one is typed. The window
//! writes nothing itself, and shows the list the daemon gives next.

use std::collections::{HashMap, HashSet};

use gpui_design_system::{
    Button, Confirm, Dropdown, EmptyLine, Field, Group, Grouped, Icon, Item, ListCard, ListRow,
    Listing, Menu, MenuItem, Modal, Section, Select, SelectOption, Toast, icon, palette, presence,
    presence_of, space, toast,
};
use gpui_kit::base::input::{Input, InputEvent, InputState};
use gpui_kit::{
    App, AppContext as _, Context, ElementId, Entity, FocusHandle, Focusable as _,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Subscription, TestSupportExt as _, Window, div, px,
};
use serde_json::Value;

use crate::actions::{Command, VaultWrite};
use crate::commands::{
    boxed, boxed_short, line_field, menu_of, perform_later, problem_line, spaced,
};
use crate::modals::Modals;

/// What the section says the vault is for.
pub const SENTENCE: &str = "Secrets agents use through Flottille's tools, without seeing them \
                            in Ask and Auto. In Full, a command they run can read them. Your \
                            keyring keeps them.";

/// How an entry is used, said once under the sentence (rule 14).
pub const USAGE: &str = "An agent names an entry; Flottille puts the secret where it goes. A \
                         connection picks its own here.";

/// What the dialog says of the secret, under its field.
pub const SECRET_HINT: &str = "Kept by your keyring and never shown again, here or anywhere.";

/// What it says of the secret of an entry that exists.
pub const KEEP_SECRET_HINT: &str = "Leave empty to keep the current secret";

/// What the form says of an entry of every project, opened from one project's Vault tab.
pub const EVERY_PROJECT_NOTE: &str = "This entry is every project's: changing it changes it \
                                      for all of them.";

/// What the form says of an entry a connection's server is given: why it is every project's.
pub fn connection_note(connection: &str) -> String {
    format!(
        "For the connection {connection}: its server is given this entry when it starts and \
         serves every project's agents, so the entry is every project's."
    )
}

/// What the dialog says once a use is added to an entry: more of Flottille reads its secret.
pub const WIDENS: &str = "A use added widens who reads this secret: its feature can use it too.";

/// What the dialog says once a URL is added to an entry: its secret may go there too.
pub const URL_WIDENS: &str = "A URL added widens where this secret can be sent: a login or a \
                              connection may give it there too.";

/// What the project select calls no project.
pub const EVERY_PROJECT: &str = "Every project";

/// An entry as the daemon lists it: its metadata, never its secret.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VaultEntry {
    pub name: String,
    pub description: Option<String>,
    /// Its first URL, the one a list shows.
    pub url: Option<String>,
    /// Its other URLs, in order.
    pub more_urls: Vec<String>,
    pub username: Option<String>,
    pub project: Option<String>,
    /// The uses that read it (`docs/vault.md`, "Bound to its uses"); any feature that names it
    /// when empty.
    pub bound: Vec<String>,
    /// Its connection's server is given it, which serves every project's agents: the daemon
    /// would refuse it a project.
    pub every_project_only: bool,
    /// The machine of the user's it was shared from: a copy of that machine's entry.
    pub shared_from: Option<String>,
    /// The user's group it is listed under.
    pub group: Option<String>,
}

/// Where an entry is listed: the project whose agents see it (every project's when `None`), then
/// the user's group in lowercase (none when `None`): the daemon orders and filters groups whatever
/// their case, so "Dev SSO" and "dev sso" are one.
type Place = (Option<String>, Option<String>);

/// The place of `entry`.
fn place_of(entry: &VaultEntry) -> Place {
    (
        entry.project.clone(),
        entry.group.as_ref().map(|group| group.to_lowercase()),
    )
}

/// A row as the list draws it: its item's id, where it is in its motion, its entry.
type DrawnRow = (ElementId, gpui_design_system::Placement, VaultEntry);

/// A group of a project's fold, its count and its rows.
type PlaceRows = (Option<String>, usize, Vec<DrawnRow>);

/// The order of the places, as the daemon orders its list (`vault::listed_order`): every
/// project's first, then each project by name; within one, its groups alphabetically, the entries
/// with none last.
fn place_order(place: &Place) -> (Option<String>, bool, Option<String>) {
    (place.0.clone(), place.1.is_none(), place.1.clone())
}

/// How the id of a project's fold names it: `vault-fold-<name>`, or `vault-fold-*` for every
/// project's, which no project's name can be (`project::valid_name`).
fn project_key(project: &Option<String>) -> String {
    match project {
        None => "*".to_owned(),
        Some(project) => project.clone(),
    }
}

impl VaultEntry {
    pub fn of(value: &Value) -> Self {
        let text = |key: &str| value[key].as_str().map(str::to_owned);
        Self {
            name: text("name").unwrap_or_default(),
            description: text("description"),
            url: text("url"),
            more_urls: value["urls"]
                .as_array()
                .into_iter()
                .flatten()
                .skip(1)
                .filter_map(|url| url.as_str().map(str::to_owned))
                .collect(),
            username: text("username"),
            project: text("project"),
            bound: match value["uses"].as_array() {
                Some(uses) => uses
                    .iter()
                    .filter_map(|bound| bound.as_str().map(str::to_owned))
                    .collect(),
                None => text("for").into_iter().collect(),
            },
            every_project_only: value["every_project_only"] == true,
            shared_from: text("shared_from"),
            group: text("group"),
        }
    }
}

/// A key of one of Flottille's features as the daemon lists it (`docs/vault.md`, "Feature
/// keys"): its feature, its account and its state, never its secret.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FeatureKeyRow {
    pub feature: String,
    /// The feature as a sentence names it: `The tracker of the project app`.
    pub said: String,
    pub account: Option<String>,
    /// `set`, `missing` or `refused`.
    pub state: String,
    /// The project whose Settings hold its setting, at its tracker; none for a setting of
    /// Settings' own (the web search's, on the page `at` of Features).
    pub project: Option<String>,
    pub at: Option<String>,
    /// The vault entry the upgrade moved into it, or made it from, until the window said so.
    pub moved_from: Option<String>,
    pub made_from: Option<String>,
    /// The vault entries the upgrade left in the vault, neither moved nor copied.
    pub left: Vec<String>,
}

impl FeatureKeyRow {
    pub fn of(value: &Value) -> Self {
        let text = |key: &str| value[key].as_str().map(str::to_owned);
        Self {
            feature: text("feature").unwrap_or_default(),
            said: text("said").unwrap_or_default(),
            account: text("account"),
            state: text("state").unwrap_or_default(),
            project: value["setting"]["project"].as_str().map(str::to_owned),
            at: value["setting"]["at"].as_str().map(str::to_owned),
            moved_from: text("moved_from"),
            made_from: text("made_from"),
            left: value["left"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|name| name.as_str().map(str::to_owned))
                .collect(),
        }
    }

    /// Its state as the row and the setting say it.
    pub fn state_said(&self) -> &'static str {
        match self.state.as_str() {
            "set" => "Set",
            "refused" if self.feature == "web:brave" => "Refused by Brave",
            "refused" => "Refused by the service",
            _ => "Missing",
        }
    }

    /// What the window says once after the upgrade made it from a vault entry.
    pub fn upgrade_said(&self) -> Option<String> {
        let feature = self.said.to_lowercase();
        let made = match (&self.moved_from, &self.made_from) {
            (Some(entry), _) => Some(format!(
                "The vault entry {entry} is now the key of {feature}, in its settings."
            )),
            (None, Some(entry)) => Some(format!(
                "The key of {feature} was made from the vault entry {entry}, which stays lent: \
                 they are two secrets from now on."
            )),
            (None, None) => None,
        };
        let left = match self.left.as_slice() {
            [] => None,
            [one] => Some(format!(
                "The vault entry {one} was also bound to it: it stays in the vault, bound to \
                 nothing."
            )),
            more => Some(format!(
                "The vault entries {} were also bound to it: they stay in the vault, bound to \
                 nothing.",
                more.join(", ")
            )),
        };
        match (made, left) {
            (Some(made), Some(left)) => Some(format!("{made} {left}")),
            (made, left) => made.or(left),
        }
    }
}

/// What the "Feature keys" section says of what it holds.
pub const FEATURE_KEYS_SENTENCE: &str = "Keys Flottille's own features use, set in each feature's \
                                         settings. Agents never see them.";

/// What the dialog is doing.
#[derive(Clone, Debug, PartialEq)]
enum Form {
    Closed,
    /// A new entry, or the one named edited.
    Editing(Option<String>),
}

struct Fields {
    name: Entity<InputState>,
    secret: Entity<InputState>,
    description: Entity<InputState>,
    url: Entity<InputState>,
    username: Entity<InputState>,
    group: Entity<InputState>,
}

/// What a write was, for the toast its answer says.
#[derive(Clone, Debug, PartialEq)]
enum Writing {
    Added(String),
    Saved(String),
    Removed(String),
}

/// The id of the entry's dialog, the one the window's host holds.
pub const MODAL: &str = "vault-modal";

/// The id of the dialog that shares an entry with another machine.
pub const SHARE_MODAL: &str = "vault-share-modal";

/// What the sharing dialog says of what happens.
pub const SHARE_SENTENCE: &str = "Its secret goes from this machine's keyring into the keyring of \
                                  the machine you choose, signed by this device. It is a copy: \
                                  share it again to replace it.";

/// What the sharing dialog says when no other machine is online.
pub const NO_MACHINE: &str = "No other machine of yours is online.";

pub struct VaultSection {
    shell: crate::commands::ShellOf,
    /// The window's host of dialogs: the entry's form opens through it, over any page.
    modals: Entity<Modals>,
    listed: Option<Vec<VaultEntry>>,
    /// The rows as drawn, under their project and group: a removed entry folds away before it is
    /// gone, one whose group changes folds away under the one and unfolds under the other.
    rows: Grouped<Place, VaultEntry>,
    /// The folds the user closed, by the id of their header.
    folded: HashSet<String>,
    /// Whether the dialog's menu of the groups that exist is open.
    groups_open: bool,
    menus: HashMap<String, Entity<Menu>>,
    /// Why the list cannot be read.
    problem: Option<SharedString>,
    form: Form,
    /// Made when the dialog first opens, which is when a window is at hand.
    fields: Option<Fields>,
    /// The project the entry is for, chosen in the dialog; every project's when `None`.
    project: Option<String>,
    /// The uses the entry is bound to, as the dialog will save them: the entry's own, or those a
    /// feature or an agent's request opens it with.
    bound: Vec<String>,
    /// The uses the entry had when the dialog opened on it: a use added widens who reads it.
    bound_before: Vec<String>,
    /// The use rows as drawn: one removed folds away, one added unfolds.
    use_rows: Listing<String>,
    /// The fields of the URLs after the first, each with its key, in order.
    more_urls: Vec<(u64, Entity<InputState>)>,
    /// The key the next URL field gets.
    next_url: u64,
    url_rows: Listing<u64>,
    /// The URLs the entry had when the dialog opened on it: one added widens where it goes.
    urls_before: Vec<String>,
    /// Why an agent asked for the new entry, when the dialog was opened from its request.
    why: Option<String>,
    /// The host the request's URL sends the secret to, as the daemon read it, and that URL: the
    /// host is said while the URL is the one asked.
    host: Option<(String, String)>,
    /// The connection whose server is given the entry: it is every project's, the form offers no
    /// project and says why.
    connection: Option<String>,
    saving: bool,
    /// The secret of a save the daemon has not answered yet, out of the field: back in it if the
    /// save is refused, so the user does not type it again. Never stored or shown elsewhere.
    sent_secret: Option<String>,
    writing: Option<Writing>,
    form_error: Option<SharedString>,
    confirming: Option<String>,
    /// The agent's request to write a connection the dialog was opened from, its missing entry:
    /// its dialog stays open under this one, and reads the request again once the entry is saved.
    request_back: Option<u64>,
    /// The entry opened from a project's Vault tab is every project's: the form says so.
    every_project: bool,
    /// The entry the confirmation names, kept while it fades away.
    asked: String,
    /// The entry the sharing dialog is open for.
    sharing: Option<String>,
    /// The entry it named, kept while it fades away.
    shared_name: String,
    /// The machines it offers: the user's others that are online, `None` until they are read.
    machines: Option<Result<Vec<String>, String>>,
    machine_rows: Listing<String>,
    /// A share the daemon has not answered yet.
    share_busy: bool,
    _subscriptions: Vec<Subscription>,
    /// What all machines have to do with its section, given by the Settings page that shows it.
    pub(crate) scope: crate::all_settings::ScopeSlot,
    /// The keys of Flottille's features that are set, read-only here; `None` until listed.
    keys: Option<Vec<FeatureKeyRow>>,
    /// The rows of "Feature keys" as drawn: one that comes unfolds, one that goes folds away.
    key_rows: Listing<FeatureKeyRow>,
    /// Whether "Feature keys" is unfolded: folded at first.
    keys_open: bool,
    /// The features whose upgrade was said, so that it is said once.
    told: Vec<String>,
}

/// One `label: value` line of the form's facts, said to the screen reader as one.
fn line(
    id: &'static str,
    label: &'static str,
    value: SharedString,
    mute: gpui_kit::Hsla,
) -> gpui_kit::AnyElement {
    div()
        .id(id)
        .flex()
        .gap(space::SM)
        .aria_label(SharedString::from(format!("{label}: {value}")))
        .child(div().text_color(mute).child(label))
        .child(div().min_w_0().child(value))
        .test_support()
        .into_any_element()
}

/// An entry's row, as Settings' Vault and a project's Vault tab draw it: its name, its project
/// (or every project's) when `tagged` (Settings' list says it in the fold the row is in), and one
/// line of what it is for, never a value.
pub fn entry_row(id: ElementId, entry: &VaultEntry, tagged: bool, cx: &App) -> ListRow {
    let p = palette(cx);
    // The first URL, and how many more.
    let url = entry.url.clone().map(|url| match entry.more_urls.len() {
        0 => url,
        more => format!("{url} +{more}"),
    });
    let line = [entry.description.clone(), url, entry.username.clone()]
        .into_iter()
        .flatten()
        .next();
    let used = Some(flottille_core::vault::uses_said(&entry.bound)).filter(|used| !used.is_empty());
    let line = match (used, line) {
        (Some(used), Some(line)) => format!("For {used} alone · {line}"),
        (Some(used), None) => format!("For {used} alone"),
        (None, line) => line.unwrap_or_else(|| "No description".to_owned()),
    };
    let mute = p.mute;
    // Where a copy came from unfolds under the row's line once the daemon says it.
    let shared = presence_of(
        SharedString::from(format!("vault-shared-block-{}", entry.name)),
        entry
            .shared_from
            .as_ref()
            .map(|machine| SharedString::from(format!("Shared from {machine}"))),
        {
            let name = entry.name.clone();
            move |said| {
                div()
                    .id(SharedString::from(format!("vault-shared-{name}")))
                    .aria_label(said.clone())
                    .text_size(px(12.5))
                    .text_color(mute)
                    .child(said)
                    .test_support()
                    .into_any_element()
            }
        },
    );
    let row = ListRow::new(id, SharedString::from(entry.name.clone()))
        .mono()
        .leading(icon(Icon::Key).size(px(14.)).text_color(p.faint));
    let row = match tagged {
        true => row.tag(SharedString::from(
            entry
                .project
                .clone()
                .unwrap_or_else(|| EVERY_PROJECT.to_owned()),
        )),
        false => row,
    };
    row.line(SharedString::from(line)).below(shared)
}

impl VaultSection {
    pub fn new(shell: crate::commands::ShellOf, modals: Entity<Modals>) -> Self {
        Self {
            scope: Default::default(),
            shell,
            modals,
            listed: None,
            rows: Grouped::new("vault-rows"),
            folded: HashSet::new(),
            groups_open: false,
            menus: HashMap::new(),
            problem: None,
            form: Form::Closed,
            fields: None,
            project: None,
            bound: Vec::new(),
            bound_before: Vec::new(),
            use_rows: Listing::default().at_rest(),
            more_urls: Vec::new(),
            next_url: 0,
            url_rows: Listing::default().at_rest(),
            urls_before: Vec::new(),
            why: None,
            host: None,
            connection: None,
            saving: false,
            sent_secret: None,
            writing: None,
            form_error: None,
            confirming: None,
            request_back: None,
            every_project: false,
            asked: String::new(),
            sharing: None,
            shared_name: String::new(),
            machines: None,
            machine_rows: Listing::default(),
            share_busy: false,
            _subscriptions: Vec::new(),
            keys: None,
            key_rows: Listing::default(),
            keys_open: false,
            told: Vec::new(),
        }
    }

    /// The keys of the features as last listed; `None` until the daemon has said.
    pub fn keys(&self) -> Option<&[FeatureKeyRow]> {
        self.keys.as_deref()
    }

    /// Whether "Feature keys" is unfolded.
    pub fn keys_open(&self) -> bool {
        self.keys_open
    }

    pub fn toggle_keys(&mut self, open: bool, cx: &mut Context<Self>) {
        self.keys_open = open;
        cx.notify();
    }

    /// The daemon's list of the features' keys. What the upgrade made of an entry is said once,
    /// in a toast, then told to the daemon, which forgets it.
    pub fn keys_listed(
        &mut self,
        listed: Result<Vec<FeatureKeyRow>, String>,
        cx: &mut Context<Self>,
    ) {
        let Ok(keys) = listed else {
            return;
        };
        let mut told = Vec::new();
        for key in keys.iter().filter(|key| !self.told.contains(&key.feature)) {
            if let Some(said) = key.upgrade_said() {
                toast(
                    Toast::success("Moved to its feature's settings").detail(said),
                    cx,
                );
                told.push(key.feature.clone());
            }
        }
        if !told.is_empty() {
            self.told.extend(told.iter().cloned());
            perform_later(&self.shell, Command::FeatureKeysTold(told), cx);
        }
        // Only the keys that are set are kept anywhere: a missing one is said by its setting.
        let set: Vec<FeatureKeyRow> = keys
            .into_iter()
            .filter(|key| key.state != "missing")
            .collect();
        if self.keys.as_ref() != Some(&set) {
            self.keys = Some(set);
        }
        cx.notify();
    }

    /// The entries as last listed; `None` until the daemon has said.
    pub fn entries(&self) -> Option<&[VaultEntry]> {
        self.listed.as_deref()
    }

    /// The project the dialog sets the entry to; every project's when none.
    pub fn project(&self) -> Option<&str> {
        self.project.as_deref()
    }

    pub fn is_open(&self) -> bool {
        self.form != Form::Closed
    }

    pub fn is_confirming(&self) -> bool {
        self.confirming.is_some()
    }

    /// The dialog's title, `None` while it is closed.
    pub fn form_title(&self) -> Option<String> {
        match &self.form {
            Form::Closed => None,
            Form::Editing(Some(name)) => Some(format!("Edit {name}")),
            Form::Editing(None) => Some("New entry".to_owned()),
        }
    }

    pub fn form_error(&self) -> Option<&str> {
        self.form_error.as_deref()
    }

    pub fn name_field(&self) -> Option<&Entity<InputState>> {
        self.fields.as_ref().map(|f| &f.name)
    }

    pub fn secret_field(&self) -> Option<&Entity<InputState>> {
        self.fields.as_ref().map(|f| &f.secret)
    }

    pub fn description_field(&self) -> Option<&Entity<InputState>> {
        self.fields.as_ref().map(|f| &f.description)
    }

    pub fn url_field(&self) -> Option<&Entity<InputState>> {
        self.fields.as_ref().map(|f| &f.url)
    }

    /// The fields of the URLs after the first, in order.
    pub fn more_url_fields(&self) -> Vec<Entity<InputState>> {
        self.more_urls
            .iter()
            .map(|(_, field)| field.clone())
            .collect()
    }

    /// "New URL": one more field, empty, focused.
    pub fn add_url(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let field = self.url_field_made("", window, cx);
        window.focus(&field.read(cx).focus_handle(cx), cx);
        cx.notify();
    }

    /// A field of one more URL, holding `url`, at the end.
    fn url_field_made(
        &mut self,
        url: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        let field = line_field("https://staging.example.com", window, cx);
        let text = url.to_owned();
        field.update(cx, |f, cx| f.set_value(text, window, cx));
        // Typing clears what a refusal said.
        self._subscriptions
            .push(cx.subscribe(&field, |this, _, event, cx| {
                if matches!(event, InputEvent::Change) && this.form_error.take().is_some() {
                    cx.notify();
                }
            }));
        self.more_urls.push((self.next_url, field.clone()));
        self.next_url += 1;
        field
    }

    pub fn username_field(&self) -> Option<&Entity<InputState>> {
        self.fields.as_ref().map(|f| &f.username)
    }

    pub fn group_field(&self) -> Option<&Entity<InputState>> {
        self.fields.as_ref().map(|f| &f.group)
    }

    /// The groups the entries are listed under, each once whatever its case (its first spelling
    /// met), alphabetically: what the dialog's Group field offers.
    pub fn groups(&self) -> Vec<String> {
        let mut groups: Vec<String> = Vec::new();
        for group in self
            .listed
            .iter()
            .flatten()
            .filter_map(|e| e.group.as_ref())
        {
            if !groups
                .iter()
                .any(|kept| kept.to_lowercase() == group.to_lowercase())
            {
                groups.push(group.clone());
            }
        }
        groups.sort_by_key(|group| group.to_lowercase());
        groups
    }

    /// Asks the daemon for the list.
    pub fn read(&self, cx: &mut Context<Self>) {
        perform_later(&self.shell, Command::Vault, cx);
        perform_later(&self.shell, Command::FeatureKeys, cx);
    }

    /// The daemon's list.
    pub fn listed(&mut self, listed: Result<Vec<VaultEntry>, String>, cx: &mut Context<Self>) {
        match listed {
            Ok(list) => {
                self.problem = None;
                if self.listed.as_ref() != Some(&list) {
                    self.listed = Some(list);
                }
            }
            Err(why) => self.problem = Some(why.into()),
        }
        cx.notify();
    }

    fn fields(&mut self, window: &mut Window, cx: &mut Context<Self>) -> &Fields {
        if self.fields.is_none() {
            let name = line_field("jira", window, cx);
            let secret = cx.new(|cx| {
                let mut field = InputState::new(window, cx).masked(true);
                gpui_design_system::follow_theme(&mut field, cx);
                field
            });
            let description = line_field("Logs time on Jira", window, cx);
            let url = line_field("https://tracker.example.com", window, cx);
            let username = line_field("me@example.com", window, cx);
            let group = line_field("Preview accounts", window, cx);
            // Typing clears what a refusal said.
            for input in [&name, &secret, &description, &url, &username, &group] {
                self._subscriptions
                    .push(cx.subscribe(input, |this, _, event, cx| {
                        if matches!(event, InputEvent::Change) && this.form_error.take().is_some() {
                            cx.notify();
                        }
                    }));
            }
            // The host asked is said while the URL is the one asked.
            self._subscriptions
                .push(cx.subscribe(&url, |this, _, event, cx| {
                    if matches!(event, InputEvent::Change) && this.host.is_some() {
                        cx.notify();
                    }
                }));
            self.fields = Some(Fields {
                name,
                secret,
                description,
                url,
                username,
                group,
            });
        }
        self.fields.as_ref().expect("made above")
    }

    /// "New entry": the dialog, empty.
    pub fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.fill(None, false, window, cx);
    }

    /// "New entry", the dialog on `prefill` (its name, metadata, project and use) with the secret
    /// to type: what a project's Tracker or Vault tab, or an agent's request, already knows of it.
    /// `why` is an agent's reason, said under what it is for. It opens over the page shown. A
    /// name the vault already holds is the entry's own form, its secret left empty to keep it:
    /// the entry was made since the place that opens this was drawn.
    pub fn add_prefilled(
        &mut self,
        prefill: &VaultEntry,
        why: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.fill(Some(prefill), false, window, cx);
        self.bound = prefill.bound.clone();
        self.why = why;
    }

    /// A row of a project's Vault tab: the entry in the same dialog, over the tab. An entry of
    /// every project says so on the form.
    pub fn replace_of_project(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.replace(name, window, cx);
        if self.is_open() {
            self.every_project = self.project.is_none();
        }
    }

    /// "New entry" from an agent's request (`vault_ask.rs`): `entry` prefilled, `why` under what it
    /// is for, and `host`, where the daemon reads its URL sends the secret; for a `connection`,
    /// every project's, and the form says why. The user may change every field before Add,
    /// remove the binding, or close it.
    pub fn add_asked(
        &mut self,
        entry: &VaultEntry,
        why: String,
        host: Option<String>,
        connection: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.add_prefilled(entry, Some(why), window, cx);
        self.host = host.zip(entry.url.clone());
        self.connection = connection;
    }

    /// "Edit" from an agent's proposed edit (`vault_ask.rs`): the entry's own form of an edit, on
    /// `entry` as the proposal leaves it, its secret left empty to keep it, `why` under what it
    /// is for and the `host` its URL sends the secret to. The user changes what they want and
    /// saves, or closes it and nothing changes.
    pub fn edit_proposed(
        &mut self,
        entry: &VaultEntry,
        why: String,
        host: Option<String>,
        rename: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.fill(Some(entry), true, window, cx);
        self.bound = entry.bound.clone();
        self.why = Some(why);
        self.host = host.zip(entry.url.clone());
        // The name it proposes, in the Name field: Save renames the entry.
        if let (Some(rename), Some(fields)) = (rename, &self.fields) {
            fields
                .name
                .update(cx, |f, cx| f.set_value(rename, window, cx));
        }
    }

    /// "New entry…" on an agent's request to write a connection that names `entry`, not made yet:
    /// its name and, as its address, the `host` the request sends it to; the secret is typed here.
    pub fn add_for_request(
        &mut self,
        number: u64,
        entry: &str,
        host: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prefill = VaultEntry {
            name: entry.to_owned(),
            url: host.clone(),
            ..VaultEntry::default()
        };
        self.add_prefilled(&prefill, None, window, cx);
        self.host = host.zip(prefill.url);
        self.request_back = Some(number);
    }

    /// The request whose dialog reads it again, once the entry made for it is saved, and its
    /// machine: this vault's (`None`: this one).
    pub fn take_request_return(&mut self) -> Option<(u64, Option<String>)> {
        match self.form {
            Form::Closed => self
                .request_back
                .take()
                .map(|number| (number, self.shell.machine().map(str::to_owned))),
            Form::Editing(_) => None,
        }
    }

    /// "Edit": the dialog on the entry's metadata, its secret left empty to keep it.
    pub fn replace(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let entry = self
            .listed
            .iter()
            .flatten()
            .find(|entry| entry.name == name)
            .cloned();
        if let Some(entry) = entry {
            self.fill(Some(&entry), true, window, cx);
        }
    }

    /// Opens the dialog on `entry`: the entry's own form (Edit, its secret left empty to keep it)
    /// when it `exists`, or when the vault lists an entry of that name; a new entry otherwise.
    /// Here alone is decided whether a form edits, so that no place opens one that asks again
    /// for the secret of an entry that has one.
    fn fill(
        &mut self,
        entry: Option<&VaultEntry>,
        exists: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editing = entry
            .filter(|entry| {
                exists
                    || (!entry.name.is_empty()
                        && self
                            .listed
                            .iter()
                            .flatten()
                            .any(|listed| listed.name == entry.name))
            })
            .map(|entry| entry.name.clone());
        self.request_back = None;
        self.every_project = false;
        // An entry's form shows its uses, to change; a new one starts with none.
        self.bound = entry.map(|entry| entry.bound.clone()).unwrap_or_default();
        // What it has now, as the vault lists it: a proposal opens the form on more.
        let listed = self
            .listed
            .iter()
            .flatten()
            .find(|listed| Some(&listed.name) == editing.as_ref());
        self.bound_before = listed
            .map(|listed| listed.bound.clone())
            .unwrap_or_default();
        self.urls_before = listed
            .map(|listed| {
                listed
                    .url
                    .iter()
                    .chain(&listed.more_urls)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        let listed_group = listed.and_then(|listed| listed.group.clone());
        self.more_urls.clear();
        self.url_rows = Listing::default().at_rest();
        for url in entry
            .map(|entry| entry.more_urls.clone())
            .unwrap_or_default()
        {
            self.url_field_made(&url, window, cx);
        }
        self.use_rows = Listing::default().at_rest();
        self.why = None;
        self.host = None;
        self.connection = None;
        self.sent_secret = None;
        self.groups_open = false;
        // A form opened on an entry that exists from what a request says of it keeps the entry's
        // group: a request proposes none for it.
        let group = entry
            .and_then(|entry| entry.group.clone())
            .or(listed_group)
            .unwrap_or_default();
        let fields = self.fields(window, cx);
        let (name, secret, description, url, username, group_field) = (
            fields.name.clone(),
            fields.secret.clone(),
            fields.description.clone(),
            fields.url.clone(),
            fields.username.clone(),
            fields.group.clone(),
        );
        let text =
            |f: fn(&VaultEntry) -> Option<&String>| entry.and_then(f).cloned().unwrap_or_default();
        for (field, value) in [
            (&name, entry.map(|e| e.name.clone()).unwrap_or_default()),
            (&secret, String::new()),
            (&description, text(|e| e.description.as_ref())),
            (&url, text(|e| e.url.as_ref())),
            (&username, text(|e| e.username.as_ref())),
            (&group_field, group),
        ] {
            field.update(cx, |f, cx| f.set_value(value, window, cx));
        }
        // An entry its connection's server is given is every project's: no project to offer.
        self.connection = entry
            .filter(|entry| entry.every_project_only)
            .and_then(|entry| {
                entry
                    .bound
                    .iter()
                    .find_map(|bound| bound.strip_prefix("connection:"))
            })
            .map(str::to_owned);
        self.project = entry
            .filter(|entry| !entry.every_project_only)
            .and_then(|entry| entry.project.clone());
        self.form = Form::Editing(editing);
        self.form_error = None;
        self.saving = false;
        let focus = if entry.is_some_and(|entry| !entry.name.is_empty()) {
            secret
        } else {
            name
        }
        .read(cx)
        .focus_handle(cx);
        window.focus(&focus, cx);
        // Over whatever page is shown, above the dialogs already open.
        self.modals.update(cx, |modals, cx| modals.open(MODAL, cx));
        cx.notify();
    }

    /// Where the focus goes when this dialog is the one on top: its first field.
    pub fn focus_handle(&self, cx: &App) -> Option<FocusHandle> {
        self.fields
            .as_ref()
            .map(|fields| fields.name.read(cx).focus_handle(cx))
    }

    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.form = Form::Closed;
        self.form_error = None;
        self.sent_secret = None;
        self.clear_secret(window, cx);
        // Closed unsaved, the request's dialog under it has nothing to read again.
        self.request_back = None;
        cx.notify();
    }

    /// The secret leaves the field as soon as it is sent, or the dialog closed.
    fn clear_secret(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(fields) = &self.fields {
            fields
                .secret
                .update(cx, |f, cx| f.set_value("", window, cx));
        }
    }

    fn write(&mut self, write: VaultWrite, writing: Writing, cx: &mut Context<Self>) {
        self.saving = true;
        self.writing = Some(writing);
        self.form_error = None;
        self.problem = None;
        perform_later(&self.shell, Command::VaultWrite(write), cx);
        cx.notify();
    }

    /// Saves the dialog: a new entry, or the one edited.
    pub fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Form::Editing(original) = self.form.clone() else {
            return;
        };
        if self.saving {
            return;
        }
        let Some(fields) = &self.fields else {
            return;
        };
        let value = |field: &Entity<InputState>| field.read(cx).value().trim().to_owned();
        let name = original.clone().unwrap_or_else(|| value(&fields.name));
        // An entry that exists keeps its name unless the Name field says another.
        let rename = original
            .as_ref()
            .map(|_| value(&fields.name))
            .filter(|new| !new.is_empty() && *new != name);
        // The secret as typed: spaces may be part of it.
        let secret = fields.secret.read(cx).value().to_string();
        if name.is_empty() || (original.is_none() && secret.is_empty()) {
            self.form_error = Some("An entry needs a name and a secret.".into());
            cx.notify();
            return;
        }
        let write = VaultWrite::Set {
            name: name.clone(),
            // An empty one on an entry that exists is the one it has, kept.
            secret: Some(secret).filter(|secret| !secret.is_empty()),
            description: value(&fields.description),
            urls: std::iter::once(&fields.url)
                .chain(self.more_urls.iter().map(|(_, field)| field))
                .map(value)
                .filter(|url| !url.is_empty())
                .collect(),
            username: value(&fields.username),
            project: self.project.clone(),
            bound: self.bound.clone(),
            group: value(&fields.group),
            rename: rename.clone(),
        };
        let writing = match original {
            Some(_) => Writing::Saved(rename.unwrap_or(name)),
            None => Writing::Added(name),
        };
        self.clear_secret(window, cx);
        if let VaultWrite::Set { secret, .. } = &write {
            self.sent_secret = secret.clone();
        }
        self.write(write, writing, cx);
    }

    /// Asks to remove, in a confirmation; called again from it, removes.
    pub fn remove(&mut self, name: &str, cx: &mut Context<Self>) {
        if self.confirming.as_deref() != Some(name) {
            self.confirming = Some(name.to_owned());
            self.asked = name.to_owned();
            cx.notify();
            return;
        }
        self.confirming = None;
        self.write(
            VaultWrite::Remove {
                name: name.to_owned(),
                confirmed: true,
            },
            Writing::Removed(name.to_owned()),
            cx,
        );
    }

    /// The daemon's answer to a write: a toast says it, and the list is read again; a refusal of
    /// the dialog's stays in it, every field as typed, the secret back in its field.
    pub fn written(
        &mut self,
        refused: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.saving = false;
        let writing = self.writing.take();
        let sent = self.sent_secret.take();
        match refused {
            None => {
                self.form = Form::Closed;
                self.form_error = None;
                let said = match writing {
                    Some(Writing::Added(name)) => Toast::success(format!("Entry {name} added"))
                        .detail("Its secret is in your keyring."),
                    Some(Writing::Saved(name)) => Toast::success(format!("Entry {name} saved")),
                    Some(Writing::Removed(name)) => Toast::success(format!("Entry {name} removed"))
                        .detail("Its secret is gone from your keyring."),
                    None => Toast::success("Vault saved"),
                };
                toast(said, cx);
                self.read(cx);
            }
            Some(why) if self.form == Form::Closed => {
                toast(Toast::failure("The entry was not removed").detail(why), cx)
            }
            Some(why) => {
                if let (Some(secret), Some(fields)) = (sent, &self.fields) {
                    fields
                        .secret
                        .update(cx, |f, cx| f.set_value(secret, window, cx));
                }
                self.form_error = Some(why.into());
            }
        }
        cx.notify();
    }

    pub fn is_sharing(&self) -> bool {
        self.sharing.is_some()
    }

    /// The machines the sharing dialog offers, once read.
    pub fn machines(&self) -> Option<&Result<Vec<String>, String>> {
        self.machines.as_ref()
    }

    /// Opens the dialog that shares the entry `name` with another machine, and reads which are
    /// online.
    pub fn share_with(&mut self, name: &str, cx: &mut Context<Self>) {
        self.sharing = Some(name.to_owned());
        self.shared_name = name.to_owned();
        self.machines = None;
        self.share_busy = false;
        perform_later(&self.shell, Command::ShareMachines, cx);
        self.modals
            .update(cx, |modals, cx| modals.open(SHARE_MODAL, cx));
        cx.notify();
    }

    /// The machines online, as the daemon read them.
    pub fn share_machines(&mut self, listed: Result<Vec<String>, String>, cx: &mut Context<Self>) {
        if self.sharing.is_some() {
            self.machines = Some(listed);
            cx.notify();
        }
    }

    fn share_to(&mut self, machine: &str, cx: &mut Context<Self>) {
        let Some(name) = self.sharing.clone() else {
            return;
        };
        if self.share_busy {
            return;
        }
        self.share_busy = true;
        perform_later(
            &self.shell,
            Command::VaultShare {
                name,
                machine: machine.to_owned(),
            },
            cx,
        );
        cx.notify();
    }

    fn close_share(&mut self, cx: &mut Context<Self>) {
        self.sharing = None;
        self.share_busy = false;
        cx.notify();
    }

    /// The daemon's answer to a share: the dialog closes and a toast says it.
    pub fn shared(
        &mut self,
        name: String,
        machine: String,
        refused: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.share_busy = false;
        self.sharing = None;
        let said = match refused {
            None => Toast::success(format!("Entry {name} shared with {machine}"))
                .detail(format!("Its secret is in the keyring of {machine}.")),
            Some(why) => Toast::failure(format!("Entry {name} was not shared")).detail(why),
        };
        toast(said, cx);
        cx.notify();
    }

    /// The dialog that shares an entry: the user's other machines that are online, one row each;
    /// choosing one shares the entry with it.
    pub fn share_dialog(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> Modal {
        let this = cx.entity().downgrade();
        let modal = crate::dialogs::modal(
            SHARE_MODAL,
            format!("Share the entry {} with…", self.shared_name),
            self.sharing.is_some(),
            cx,
        )
        .on_close(move |_, cx| {
            this.update(cx, |this, cx| this.close_share(cx)).ok();
        })
        .sentence(SHARE_SENTENCE);
        let names = match &self.machines {
            Some(Ok(names)) => names.clone(),
            _ => Vec::new(),
        };
        let now = cx.background_executor().now();
        let reduce = cx.reduce_motion();
        self.machine_rows.sync(
            names.into_iter().map(|name| (name.clone(), name)),
            now,
            reduce,
        );
        let drawn: Vec<_> = self
            .machine_rows
            .rows()
            .map(|row| (row.key.to_owned(), row.placement, row.value.clone()))
            .collect();
        let faint = palette(cx).faint;
        let mut list = ListCard::new("vault-share-machines");
        for (key, placement, machine) in drawn {
            let to = machine.clone();
            let row = ListRow::new(
                ElementId::Name(format!("share-to-{machine}").into()),
                SharedString::from(machine.clone()),
            )
            .leading(icon(Icon::Service).size(px(14.)).text_color(faint))
            .line("Online")
            .on_click(cx.listener(move |this, _, _, cx| this.share_to(&to, cx)));
            list = list.item(
                ElementId::Name(format!("share-item-{key}").into()),
                placement,
                row,
            );
        }
        let none = matches!(&self.machines, Some(Ok(names)) if names.is_empty());
        let problem = match &self.machines {
            Some(Err(why)) => Some(SharedString::from(why.clone())),
            _ => None,
        };
        modal.cancel_label("Close").child(
            div()
                .flex()
                .flex_col()
                .child(presence(
                    "vault-share-list-block",
                    !self.machine_rows.is_empty(),
                    list,
                ))
                .child(
                    presence(
                        "vault-share-none-block",
                        none,
                        EmptyLine::new("vault-share-none", Icon::Service, NO_MACHINE),
                    )
                    .space(space::MD),
                )
                .child(problem_line("vault-share-problem", problem, space::MD, cx)),
        )
    }

    fn menu(&mut self, name: &str, cx: &mut Context<Self>) -> Entity<Menu> {
        let this = cx.entity().downgrade();
        menu_of(&mut self.menus, "vault", name, cx, move |name, menu| {
            let (replace, share, remove) = (this.clone(), this.clone(), this.clone());
            let (to_replace, to_share, to_remove) =
                (name.to_owned(), name.to_owned(), name.to_owned());
            menu.entry(
                format!("replace-vault-{name}"),
                "Edit",
                None,
                move |window, cx| {
                    replace
                        .update(cx, |this, cx| this.replace(&to_replace, window, cx))
                        .ok();
                },
            )
            .entry(
                format!("share-vault-{name}"),
                "Share with…",
                None,
                move |_, cx| {
                    share
                        .update(cx, |this, cx| this.share_with(&to_share, cx))
                        .ok();
                },
            )
            .danger(format!("remove-vault-{name}"), "Remove…", move |_, cx| {
                remove
                    .update(cx, |this, cx| this.remove(&to_remove, cx))
                    .ok();
            })
        })
    }

    fn row(&mut self, entry: &VaultEntry, cx: &mut Context<Self>) -> ListRow {
        let name = entry.name.clone();
        let menu = self.menu(&name, cx);
        let id = ElementId::Name(format!("vault-{name}").into());
        entry_row(id, entry, false, cx)
            .more(menu)
            .on_click(cx.listener(move |this, _, window, cx| {
                if !this.saving {
                    this.replace(&name, window, cx)
                }
            }))
    }

    /// The confirmation of a removal.
    fn confirm(&self, cx: &mut Context<Self>) -> Confirm {
        let name = self.asked.clone();
        let (this, again) = (cx.entity().downgrade(), cx.entity().downgrade());
        // A bound entry says what stops working without it.
        let stops: Vec<String> = self
            .listed
            .iter()
            .flatten()
            .find(|entry| entry.name == name)
            .map(|entry| {
                entry
                    .bound
                    .iter()
                    .filter_map(|bound| flottille_core::vault::use_stops(bound))
                    .collect()
            })
            .unwrap_or_default();
        let stops = Some(stops.join(" and ")).filter(|stops| !stops.is_empty());
        let sentence = match stops {
            Some(stops) => format!(
                "Its secret is deleted from your keyring, and {stops} while it names this entry."
            ),
            None => "Its secret is deleted from your keyring, and the tools that use it can no \
                     longer."
                .to_owned(),
        };
        crate::dialogs::confirm(
            "vault-removal",
            format!("Remove the entry {name}?"),
            self.confirming.is_some(),
            cx,
        )
        .sentence(sentence)
        .action("Remove entry")
        .on_confirm(move |_, cx| {
            let name = name.clone();
            this.update(cx, |this, cx| this.remove(&name, cx)).ok();
        })
        .on_cancel(move |_, cx| {
            again
                .update(cx, |this, cx| {
                    this.confirming = None;
                    cx.notify();
                })
                .ok();
        })
    }

    fn project_select(&self, cx: &mut Context<Self>) -> Select {
        let mut names: Vec<String> = self
            .shell
            .upgrade()
            .map(|shell| {
                let shell = shell.read(cx);
                shell
                    .snapshot()
                    .projects
                    .iter()
                    .filter(|project| !shell.is_hidden(&project.name))
                    .map(|project| project.name.clone())
                    .collect()
            })
            .unwrap_or_default();
        // A project that is gone still names the entry's own.
        if let Some(own) = &self.project
            && !names.contains(own)
        {
            names.push(own.clone());
        }
        let mut choices: Vec<Option<String>> = vec![None];
        // Its connection's server is given the entry: a project would be refused at Add.
        if self.connection.is_none() {
            choices.extend(names.into_iter().map(Some));
        }
        let options = choices.iter().map(|choice| match choice {
            None => {
                SelectOption::new("every", EVERY_PROJECT).line("Every project's agents see it.")
            }
            Some(name) => SelectOption::new(
                SharedString::from(name.clone()),
                SharedString::from(name.clone()),
            )
            .line("Only this project's agents see it."),
        });
        let chosen = choices
            .iter()
            .position(|choice| *choice == self.project)
            .unwrap_or(0);
        let this = cx.entity().downgrade();
        Select::new("vault-project", options, chosen)
            .disabled(self.saving)
            .on_choose(move |index, _, cx| {
                let project = choices[index].clone();
                this.update(cx, |this, cx| {
                    this.project = project;
                    cx.notify();
                })
                .ok();
            })
    }

    /// The groups that exist, offered under the Group field in a menu: a pick fills the field.
    /// Shown while the vault has one.
    fn groups_offered(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let groups = self.groups();
        let typed = self
            .fields
            .as_ref()
            .map(|fields| fields.group.read(cx).value().trim().to_owned())
            .unwrap_or_default();
        let field = self.fields.as_ref().map(|fields| fields.group.clone());
        let this = cx.entity().downgrade();
        let items: Vec<MenuItem> = groups
            .iter()
            .map(|group| {
                let (this, field, group) = (this.clone(), field.clone(), group.clone());
                MenuItem::new(
                    SharedString::from(format!("vault-groups-item-{group}")),
                    SharedString::from(group.clone()),
                )
                .checked(group.to_lowercase() == typed.to_lowercase())
                .on_click(move |window, cx| {
                    if let Some(field) = &field {
                        let group = group.clone();
                        field.update(cx, |f, cx| f.set_value(group, window, cx));
                    }
                    this.update(cx, |this, cx| {
                        this.groups_open = false;
                        cx.notify();
                    })
                    .ok();
                })
            })
            .collect();
        let toggle = cx.entity().downgrade();
        let dropdown = Dropdown::new("vault-groups", "Existing groups")
            .leading(Icon::Lucide("folder"))
            .open(self.groups_open && !groups.is_empty())
            .on_toggle(move |_, cx| {
                toggle
                    .update(cx, |this, cx| {
                        this.groups_open = !this.groups_open;
                        cx.notify();
                    })
                    .ok();
            })
            .items(items);
        presence(
            "vault-groups-block",
            !groups.is_empty(),
            div().flex().child(dropdown),
        )
        .space(space::XS)
    }

    /// The URLs after the first, one row each with its field and its Remove (a row folds away,
    /// one added unfolds), "New URL", and the line a URL added says.
    fn more_urls_block(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let now = cx.background_executor().now();
        let reduce = cx.reduce_motion();
        self.url_rows.sync(
            self.more_urls
                .iter()
                .map(|(key, _)| (key.to_string(), *key)),
            now,
            reduce,
        );
        let saving = self.saving;
        let mut rows = div().id("vault-more-urls").flex().flex_col();
        let drawn: Vec<_> = self
            .url_rows
            .rows()
            .map(|row| (*row.value, row.placement))
            .collect();
        for (key, placement) in drawn {
            // A row folding away keeps no field: it draws its place alone.
            let field = self
                .more_urls
                .iter()
                .find(|(own, _)| *own == key)
                .map(|(_, field)| field.clone());
            let this = cx.entity().downgrade();
            let content = div()
                .id(SharedString::from(format!("vault-url-row-{key}")))
                .flex()
                .items_center()
                .gap(space::SM)
                .children(field.map(|field| {
                    div()
                        .flex_1()
                        .child(boxed(
                            SharedString::from(format!("vault-url-{key}")),
                            Input::new(&field),
                            cx,
                        ))
                        .into_any_element()
                }))
                .child(
                    Button::quiet(
                        SharedString::from(format!("vault-url-remove-{key}")),
                        "Remove",
                    )
                    .disabled(saving)
                    .on_click(move |_, _, cx| {
                        this.update(cx, |this, cx| {
                            this.more_urls.retain(|(own, _)| *own != key);
                            cx.notify();
                        })
                        .ok();
                    }),
                );
            rows = rows.child(
                Item::new(
                    SharedString::from(format!("vault-url-item-{key}")),
                    placement,
                    content,
                )
                .gap(space::XS),
            );
        }
        let typed: Vec<String> = self
            .fields
            .as_ref()
            .map(|fields| fields.url.read(cx).value().trim().to_owned())
            .into_iter()
            .chain(
                self.more_urls
                    .iter()
                    .map(|(_, field)| field.read(cx).value().trim().to_owned()),
            )
            .filter(|url| !url.is_empty())
            .collect();
        let widens = (matches!(self.form, Form::Editing(Some(_)))
            && typed.iter().any(|url| !self.urls_before.contains(url)))
        .then(|| SharedString::from(URL_WIDENS));
        let mute = palette(cx).mute;
        let this = cx.entity().downgrade();
        div()
            .flex()
            .flex_col()
            .child(rows)
            .child(spaced(
                space::XS,
                Button::quiet("vault-url-add", "New URL")
                    .leading(Icon::Plus)
                    .disabled(saving)
                    .on_click(move |_, window, cx| {
                        this.update(cx, |this, cx| this.add_url(window, cx)).ok();
                    }),
            ))
            .child(
                presence_of("vault-url-widens-block", widens, move |said| {
                    div()
                        .id("vault-url-widens")
                        .aria_label(said.clone())
                        .text_size(px(12.5))
                        .text_color(mute)
                        .child(said)
                        .test_support()
                        .into_any_element()
                })
                .space(space::XS),
            )
    }

    /// The uses a select offers to add: each connection the window knows, but those the entry
    /// has. A feature's own key is set in its settings, never lent from here.
    fn uses_offered(&self, cx: &App) -> Vec<String> {
        let mut offered: Vec<String> = Vec::new();
        if let Some(shell) = self.shell.upgrade() {
            let shell = shell.read(cx);
            let connections = shell.connections(cx);
            offered.extend(
                connections
                    .read(cx)
                    .servers()
                    .unwrap_or_default()
                    .iter()
                    .map(|server| flottille_core::vault::connection(&server.name)),
            );
        }
        offered.retain(|bound| !self.bound.contains(bound));
        offered
    }

    /// The entry's uses, one row each with its Remove (a row folds away, one added unfolds), the
    /// select that adds one, the line a use added says, and the way to remove them all.
    fn binding(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let p = palette(cx);
        let now = cx.background_executor().now();
        let reduce = cx.reduce_motion();
        self.use_rows.sync(
            self.bound
                .iter()
                .map(|bound| (bound.clone(), bound.clone())),
            now,
            reduce,
        );
        let saving = self.saving;
        let mut rows = div().id("vault-uses").flex().flex_col();
        for row in self.use_rows.rows() {
            let bound = row.value.clone();
            let said = SharedString::from(
                flottille_core::vault::use_said(&bound).unwrap_or_else(|| bound.clone()),
            );
            let this = cx.entity().downgrade();
            let content = div()
                .id(SharedString::from(format!("vault-use-{bound}")))
                .flex()
                .items_center()
                .justify_between()
                .gap(space::SM)
                .aria_label(SharedString::from(format!("For: {said}")))
                .child(
                    div()
                        .flex()
                        .gap(space::SM)
                        .min_w_0()
                        .child(div().text_color(p.mute).child("For"))
                        .child(div().min_w_0().child(said)),
                )
                .child(
                    Button::quiet(
                        SharedString::from(format!("vault-use-remove-{bound}")),
                        "Remove",
                    )
                    .disabled(saving)
                    .on_click(move |_, _, cx| {
                        let bound = bound.clone();
                        this.update(cx, |this, cx| {
                            this.bound.retain(|own| *own != bound);
                            cx.notify();
                        })
                        .ok();
                    }),
                )
                .test_support();
            rows = rows.child(
                Item::new(
                    SharedString::from(format!("vault-use-item-{}", row.key)),
                    row.placement,
                    content,
                )
                .gap(space::XS),
            );
        }
        let offered = self.uses_offered(cx);
        let mut options = vec![SelectOption::new("none", "Add a use")];
        options.extend(offered.iter().map(|bound| {
            SelectOption::new(
                SharedString::from(bound.clone()),
                SharedString::from(
                    flottille_core::vault::use_said(bound).unwrap_or_else(|| bound.clone()),
                ),
            )
        }));
        let this = cx.entity().downgrade();
        let add = Select::new("vault-use-add", options, 0)
            .disabled(saving || offered.is_empty())
            .on_choose(move |index, _, cx| {
                let Some(bound) = index.checked_sub(1).and_then(|at| offered.get(at)).cloned()
                else {
                    return;
                };
                this.update(cx, |this, cx| {
                    this.bound.push(bound);
                    cx.notify();
                })
                .ok();
            });
        let widens = self
            .bound
            .iter()
            .any(|bound| !self.bound_before.contains(bound))
            .then_some(())
            .filter(|_| matches!(self.form, Form::Editing(Some(_))))
            .map(|_| SharedString::from(WIDENS));
        let mute = p.mute;
        let this = cx.entity().downgrade();
        let remove_all = presence(
            "vault-binding-remove-block",
            !self.bound.is_empty(),
            Button::quiet("vault-binding-remove", "Remove all uses")
                .disabled(saving)
                .on_click(move |_, _, cx| {
                    this.update(cx, |this, cx| {
                        this.bound.clear();
                        cx.notify();
                    })
                    .ok();
                }),
        );
        spaced(
            space::LG,
            Field::new(
                "vault-uses-field",
                "Uses",
                div()
                    .flex()
                    .flex_col()
                    .child(rows)
                    .child(spaced(
                        space::XS,
                        div()
                            .flex()
                            .items_center()
                            .gap(space::SM)
                            .child(div().flex_1().child(add))
                            .child(remove_all),
                    ))
                    .child(
                        presence_of("vault-widens-block", widens, move |said| {
                            div()
                                .id("vault-widens")
                                .aria_label(said.clone())
                                .text_size(px(12.5))
                                .text_color(mute)
                                .child(said)
                                .test_support()
                                .into_any_element()
                        })
                        .space(space::XS),
                    ),
            )
            .optional(),
        )
    }

    /// Where the secret goes, as the daemon read the URL asked (what a connection's login would
    /// use), under the URL's field whether the entry is bound or not: the URL's text can read
    /// like another host. It folds away once the URL is no longer the one asked.
    fn goes_to(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let mute = palette(cx).mute;
        let url = self
            .fields
            .as_ref()
            .map(|fields| fields.url.read(cx).value().trim().to_owned());
        let host = self
            .host
            .clone()
            .filter(|(_, asked)| url.as_deref() == Some(asked.trim()))
            .map(|(host, _)| SharedString::from(host));
        presence_of("vault-goes-to-block", host, move |host| {
            line("vault-goes-to", "Goes to", host, mute)
        })
        .space(space::XS)
    }

    /// The entry's dialog, open or closing: the window's host draws it over the page shown.
    pub fn dialog(&mut self, window: &Window, cx: &mut Context<Self>) -> Modal {
        let p = palette(cx);
        let this = cx.entity().downgrade();
        let open = self.form != Form::Closed;
        let title = self.form_title().unwrap_or_else(|| "New entry".to_owned());
        let modal = crate::dialogs::modal(MODAL, title, open, cx).on_close(move |window, cx| {
            this.update(cx, |this, cx| this.close(window, cx)).ok();
        });
        let Form::Editing(original) = self.form.clone() else {
            return modal;
        };
        let select = self.project_select(cx);
        let binding = self.binding(cx);
        let more_urls = self.more_urls_block(cx);
        let goes_to = self.goes_to(cx);
        let groups = self.groups_offered(cx);
        let error = problem_line("vault-error", self.form_error.clone(), space::LG, cx);
        let fields = self.fields.as_ref().expect("made when the form opens");
        let description = Field::new(
            "vault-description-field",
            "What it is for",
            boxed("vault-description", Input::new(&fields.description), cx),
        )
        .optional();
        let description = match &self.why {
            Some(why) => description.hint(SharedString::from(format!("Why the agent asks: {why}"))),
            None => description,
        };
        // An entry that exists is renamed here: its secret moves with it, and what names it follows.
        let name = boxed_short("vault-name", Input::new(&fields.name), cx);
        let name_hint = match &original {
            Some(_) => {
                "How agents ask for it. A new name keeps its secret, and every connection \
                        that names it follows."
            }
            None => "How agents ask for it.",
        };
        let body = div()
            .id("vault-form")
            .max_h(window.viewport_size().height - px(240.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .child(Field::new("vault-name-field", "Name", name).hint(name_hint))
            .child(spaced(
                space::LG,
                Field::new(
                    "vault-secret-field",
                    "Secret",
                    boxed("vault-secret", Input::new(&fields.secret), cx),
                )
                .hint(if original.is_some() {
                    KEEP_SECRET_HINT
                } else {
                    SECRET_HINT
                }),
            ))
            .child(spaced(space::LG, description))
            .child(spaced(
                space::LG,
                div()
                    .flex()
                    .flex_col()
                    .child(
                        Field::new(
                            "vault-url-field",
                            "URL",
                            boxed("vault-url", Input::new(&fields.url), cx),
                        )
                        .optional(),
                    )
                    .child(goes_to)
                    .child(more_urls),
            ))
            // The username and the group side by side: the form keeps its height.
            .child(spaced(
                space::LG,
                div()
                    .flex()
                    .gap(space::LG)
                    .child(
                        div().flex_1().min_w_0().child(
                            Field::new(
                                "vault-username-field",
                                "Username",
                                boxed_short("vault-username", Input::new(&fields.username), cx),
                            )
                            .optional(),
                        ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                Field::new(
                                    "vault-group-field",
                                    "Group",
                                    boxed_short("vault-group", Input::new(&fields.group), cx),
                                )
                                .optional(),
                            )
                            .child(groups),
                    ),
            ))
            .child(spaced(
                space::LG,
                // The note goes once a project is chosen: it said what the entry was when the form
                // opened, not what it is about to become.
                div()
                    .flex()
                    .flex_col()
                    .child(Field::new(
                        "vault-project-field",
                        "Seen by agents of",
                        select,
                    ))
                    .child(
                        presence_of(
                            "vault-connection-note-block",
                            self.connection
                                .as_deref()
                                .map(|connection| SharedString::from(connection_note(connection))),
                            move |note| {
                                div()
                                    .id("vault-connection-note")
                                    .aria_label(note.clone())
                                    .text_size(px(12.5))
                                    .text_color(p.mute)
                                    .child(note)
                                    .test_support()
                                    .into_any_element()
                            },
                        )
                        .space(space::XS),
                    )
                    .child(
                        presence_of(
                            "vault-every-project-note-block",
                            (self.every_project && self.project.is_none())
                                .then(|| SharedString::from(EVERY_PROJECT_NOTE)),
                            move |note| {
                                div()
                                    .id("vault-every-project-note")
                                    .aria_label(note.clone())
                                    .text_size(px(12.5))
                                    .text_color(p.mute)
                                    .child(note)
                                    .test_support()
                                    .into_any_element()
                            },
                        )
                        .space(space::XS),
                    ),
            ))
            .child(binding)
            .test_support();
        modal
            .sentence(
                "Agents see its name, what it is for, its URL and its username; never its secret.",
            )
            .child(div().flex().flex_col().child(body).child(error))
            .action(
                Button::primary(
                    "save-vault-entry",
                    if original.is_some() { "Save" } else { "Add" },
                )
                .disabled(self.saving)
                .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
            )
    }
}

impl VaultSection {
    /// "Feature keys", folded at the vault's bottom: each key set, its feature, its account, its
    /// state and the link to its setting; nothing here shows, edits or removes it.
    fn feature_keys(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let p = palette(cx);
        let keys = self.keys.clone().unwrap_or_default();
        let now = cx.background_executor().now();
        let reduce = cx.reduce_motion();
        self.key_rows.sync(
            keys.iter().map(|key| (key.feature.clone(), key.clone())),
            now,
            reduce,
        );
        let drawn: Vec<_> = self
            .key_rows
            .rows()
            .map(|row| (row.key.to_owned(), row.placement, row.value.clone()))
            .collect();
        let mut list = ListCard::new("vault-keys-list");
        for (feature, placement, key) in drawn {
            let link = (key.project.is_some() || key.at.is_some()).then(|| {
                let shell = self.shell.clone();
                let (project, at) = (key.project.clone(), key.at.clone().unwrap_or_default());
                Button::quiet(
                    SharedString::from(format!("vault-key-open-{feature}")),
                    "Open its setting",
                )
                .on_click(move |_, window, cx| {
                    shell
                        .update(cx, |shell, cx| match &project {
                            Some(project) => shell.open_project_settings_at(
                                project,
                                crate::project_settings::Reveal::Tracker,
                                window,
                                cx,
                            ),
                            None => shell.open_settings_at(
                                crate::settings::Reveal::Feature(at.clone()),
                                window,
                                cx,
                            ),
                        })
                        .ok();
                })
            });
            let line = match &key.account {
                Some(account) => format!("{} · {account}", key.state_said()),
                None => key.state_said().to_owned(),
            };
            let mut row = ListRow::new(
                SharedString::from(format!("vault-key-{feature}")),
                SharedString::from(key.said.clone()),
            )
            .leading(icon(Icon::Key).size(px(14.)).text_color(p.faint))
            .line(SharedString::from(line));
            if let Some(link) = link {
                row = row.below(div().flex().child(link));
            }
            list = list.item(
                ElementId::Name(format!("vault-key-item-{feature}").into()),
                placement,
                row,
            );
        }
        let count = keys.len();
        let this = cx.entity().downgrade();
        div().child(
            presence(
                "vault-keys-block",
                count > 0,
                gpui_design_system::Disclosure::new("vault-keys", "Feature keys", self.keys_open)
                    .summary(SharedString::from(match count {
                        1 => "1 key".to_owned(),
                        n => format!("{n} keys"),
                    }))
                    .on_toggle(move |open, _, cx| {
                        this.update(cx, |this, cx| this.toggle_keys(open, cx)).ok();
                    })
                    .body(
                        div()
                            .flex()
                            .flex_col()
                            .gap(space::SM)
                            .child(
                                div()
                                    .id("vault-keys-sentence")
                                    .aria_label(FEATURE_KEYS_SENTENCE)
                                    .text_size(px(12.5))
                                    .text_color(p.mute)
                                    .child(FEATURE_KEYS_SENTENCE)
                                    .test_support(),
                            )
                            .child(list),
                    ),
            )
            .space(space::LG),
        )
    }
}

impl VaultSection {
    /// The entries, one fold per project they are seen by (every project's first), each holding
    /// its groups' folds in alphabetical order, then its entries with no group.
    fn folds(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        // Where each entry is now: its row there is `vault-item-<name>`, as it was in one list; the
        // copy that folds away from the place it left has the id of its place.
        let now: HashMap<&str, Place> = self
            .listed
            .iter()
            .flatten()
            .map(|e| (e.name.as_str(), place_of(e)))
            .collect();
        // Each place's rows as drawn, read before the rows are built (`row` takes `self`).
        let places: Vec<(Place, usize, Vec<DrawnRow>)> = self
            .rows
            .groups()
            .map(|g| {
                let rows = g
                    .rows()
                    .map(|row| {
                        let id = match now.get(row.key) {
                            Some(place) if place != g.group => row.id(),
                            _ => ElementId::Name(format!("vault-item-{}", row.key).into()),
                        };
                        (id, row.placement, row.value.clone())
                    })
                    .collect();
                (g.group.clone(), g.len(), rows)
            })
            .collect();
        let mut projects: Vec<(Option<String>, Vec<PlaceRows>)> = Vec::new();
        for ((project, group), count, rows) in places {
            match projects.last_mut() {
                Some((last, groups)) if *last == project => groups.push((group, count, rows)),
                _ => projects.push((project, vec![(group, count, rows)])),
            }
        }
        let mut column = div().id("vault-list").flex().flex_col();
        for (project, groups) in projects {
            let key = project_key(&project);
            let id = format!("vault-fold-{key}");
            let count = groups.iter().map(|(_, count, _)| count).sum();
            let mut children: Vec<gpui_kit::AnyElement> = Vec::new();
            for (group, group_count, rows) in groups {
                // Titled by the first spelling met: the rows come in the daemon's order.
                let title = rows
                    .iter()
                    .find_map(|(_, _, entry)| entry.group.clone())
                    .or_else(|| group.clone());
                let mut list = ListCard::new(SharedString::from(match &group {
                    Some(group) => format!("vault-list-{key}-{group}"),
                    None => format!("vault-list-{key}"),
                }));
                for (row_id, placement, entry) in rows {
                    let row = self.row(&entry, cx);
                    list = list.item(row_id, placement, row);
                }
                children.push(match (group, title) {
                    (Some(group), Some(title)) => {
                        let group_id = format!("vault-fold-{key}-group-{group}");
                        self.fold(group_id, title, group_count, cx)
                            .child(list)
                            .into_any_element()
                    }
                    _ => list.into_any_element(),
                });
            }
            let title = project.unwrap_or_else(|| EVERY_PROJECT.to_owned());
            column = column.child(self.fold(id, title, count, cx).children(children));
        }
        column
    }

    /// A fold of the list, the kit's `Group`: a click on its header folds or unfolds its rows.
    fn fold(&self, id: String, title: String, count: usize, cx: &mut Context<Self>) -> Group {
        let this = cx.entity().downgrade();
        let open = !self.folded.contains(&id);
        let key = id.clone();
        Group::new(ElementId::Name(id.into()), title, count)
            .open(open)
            .on_toggle(move |open, _, cx| {
                let key = key.clone();
                this.update(cx, |this, cx| {
                    if open {
                        this.folded.remove(&key);
                    } else {
                        this.folded.insert(key);
                    }
                    cx.notify();
                })
                .ok();
            })
    }
}

impl Render for VaultSection {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        if let Some(listed) = self.listed.clone() {
            let now = cx.background_executor().now();
            let reduce = cx.reduce_motion();
            // The places shown before stay while their last rows fold away.
            let mut places: Vec<Place> = self
                .rows
                .groups()
                .filter(|g| g.rows().next().is_some())
                .map(|g| g.group.clone())
                .collect();
            for entry in &listed {
                let place = place_of(entry);
                if !places.contains(&place) {
                    places.push(place);
                }
            }
            places.sort_by_key(place_order);
            self.rows.sync(
                places,
                listed
                    .into_iter()
                    .map(|e| (e.name.clone(), place_of(&e), e)),
                now,
                reduce,
            );
        }
        let list = self.folds(cx);
        let count: usize = self.rows.groups().map(|g| g.len()).sum();
        let empty = self.listed.as_ref().is_some_and(Vec::is_empty);
        let section = crate::all_settings::scoped(
            Section::new("vault", "Vault"),
            self.scope.get(),
            cx,
        )
        .count(count.to_string())
        .sentence(SENTENCE)
        .action(
            Button::secondary("add-vault-entry", "New entry")
                .leading(Icon::Plus)
                .on_click(cx.listener(|this, _, window, cx| this.add(window, cx))),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .child(crate::extensions::usage_line("vault-usage", USAGE, cx))
                .child(presence("vault-list-block", count > 0, list).space(space::MD))
                .child(
                    presence(
                        "no-vault-block",
                        empty,
                        EmptyLine::new(
                            "no-vault",
                            Icon::Key,
                            "No entry yet. Add a secret an agent needs, such as a test account's \
                                 login. In Ask and Auto agents use it through Flottille's tools \
                                 without seeing it. In Full, a command they run can read it.",
                        ),
                    )
                    .space(space::MD),
                )
                .child(problem_line(
                    "vault-problem",
                    self.problem.clone(),
                    space::MD,
                    cx,
                ))
                .child(self.feature_keys(cx)),
        );
        div()
            .text_color(p.text)
            .child(section)
            .child(self.confirm(cx))
    }
}

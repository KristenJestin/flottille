//! The vault in Settings (`docs/vault.md`): the user's secrets, kept by the keyring, that agents
//! use through Flottille's tools and never see. The page lists the entries' metadata; a secret is
//! typed in a masked field, sent to the daemon (`vault.set`) and cleared from the field at once,
//! and never shown again: editing an entry keeps its secret unless a new one is typed. The window
//! writes nothing itself, and shows the list the daemon gives next.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use gpui_design_system::{
    Button, Confirm, Dropdown, EmptyLine, Field, Group, Grouped, Icon, Item, ListCard, ListRow,
    Listing, Menu, MenuItem, Modal, Section, Select, SelectOption, Toast, icon, palette, presence,
    presence_of, space, toast,
};
use gpui_design_system::{fade, look, motion::PANEL};
use gpui_kit::base::input::{Input, InputEvent, InputState};
use gpui_kit::{
    App, AppContext as _, Context, ElementId, Entity, FocusHandle, Focusable as _,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Subscription, TestSupportExt as _, WeakEntity, Window, div,
    px,
};
use serde_json::Value;

use crate::a11y::Told as _;
use crate::actions::{Command, VaultWrite};
use crate::choice_picture;
use crate::commands::{
    boxed, boxed_short, line_field, menu_of, perform_later, problem_line, spaced,
};
use crate::design::Scale as _;
use crate::extensions::connections::Server;
use crate::modals::Modals;
use crate::opening::{For, Opened, Unread, said_opening};
use crate::sentences::say;
use crate::settings::frame::as_page;

pub(crate) mod page;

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

/// What sorts the places: the project, whether the group goes after the others, the group.
type PlaceOrder = (Option<String>, bool, Option<String>);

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
fn place_order(place: &Place) -> PlaceOrder {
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
pub enum Writing {
    Added(String),
    /// Its name before, and the one it is saved under.
    Saved {
        was: String,
        name: String,
    },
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
    /// Whether the menu of the uses to add is open.
    uses_open: bool,
    menus: HashMap<String, Entity<Menu>>,
    /// Why the list cannot be read.
    problem: Option<SharedString>,
    form: Opened<Option<String>>,
    /// The entries saved and not read again, on which Edit waits.
    unread: Unread,
    /// Edit was asked from a project's Vault tab while it waits.
    next_of_project: bool,
    /// Made when the dialog first opens, which is when a window is at hand.
    fields: Option<Fields>,
    /// The project the entry is for, chosen in the dialog; every project's when `None`.
    project: Option<String>,
    /// The uses the entry is bound to, as the dialog will save them: the entry's own, or those a
    /// feature or an agent's request opens it with.
    bound: Vec<String>,
    /// The uses the entry had when the dialog opened on it: a use added widens who reads it.
    bound_before: Vec<String>,
    /// The use rows as drawn: one removed folds away, one added unfolds. Brought up to date as
    /// the dialog draws, the section read, never updated (#2019), as the other rows drawn.
    use_rows: RefCell<Listing<String>>,
    /// The fields of the URLs after the first, each with its key, in order.
    more_urls: Vec<(u64, Entity<InputState>)>,
    /// The key of the first URL's row, whose field is `fields.url`: removed or moved, another
    /// URL's field takes its place.
    first_url: u64,
    /// The key the next URL field gets.
    next_url: u64,
    /// Every URL's row as drawn, the first's included: one removed folds away, one added
    /// unfolds, one made first slides.
    /// Each with whether it is the first: a row that leaves keeps the lines it had.
    url_rows: RefCell<Listing<(u64, Entity<InputState>, bool)>>,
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
    /// The secret of a save the daemon has not answered yet, out of the field: back in it if the
    /// save is refused, so the user does not type it again. It is of the form open now, and gone
    /// with it: the answer that comes once it is closed finds none. Never stored or shown
    /// elsewhere.
    sent_secret: Option<String>,
    form_error: Option<SharedString>,
    confirming: Option<String>,
    /// The agent's request to write a connection the dialog was opened from, its missing entry:
    /// its dialog stays open under this one, and reads the request again once the entry is saved.
    request_back: Option<u64>,
    /// The entry opened from a project's Vault tab is every project's: the form says so.
    every_project: bool,
    /// The entry the confirmation names, kept while it fades away.
    asked: String,
    /// The dialog that shares an entry.
    sharing: Opened,
    /// The entry it names, kept while it fades away.
    shared_name: String,
    /// The machines it offers: the user's others that are online, `None` until they are read.
    machines: Option<Result<Vec<String>, String>>,
    machine_rows: RefCell<Listing<String>>,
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
    id: impl Into<SharedString>,
    label: &'static str,
    value: SharedString,
    mute: gpui_kit::Hsla,
) -> gpui_kit::AnyElement {
    div()
        .id(id.into())
        .flex()
        .gap(space::SM)
        .reads(SharedString::from(format!("{label}: {value}")))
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
                    .reads(said.clone())
                    .text_detail()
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
        let unread = Unread::of(&shell, "vault");
        Self {
            scope: Default::default(),
            shell,
            modals,
            listed: None,
            rows: Grouped::new("vault-rows"),
            folded: HashSet::new(),
            groups_open: false,
            uses_open: false,
            menus: HashMap::new(),
            problem: None,
            form: Opened::default(),
            unread,
            next_of_project: false,
            fields: None,
            project: None,
            bound: Vec::new(),
            bound_before: Vec::new(),
            use_rows: RefCell::new(Listing::default().at_rest()),
            more_urls: Vec::new(),
            first_url: 0,
            next_url: 1,
            url_rows: RefCell::new(Listing::default().at_rest()),
            urls_before: Vec::new(),
            why: None,
            host: None,
            connection: None,
            sent_secret: None,
            form_error: None,
            confirming: None,
            request_back: None,
            every_project: false,
            asked: String::new(),
            sharing: Opened::default(),
            shared_name: String::new(),
            machines: None,
            machine_rows: RefCell::default(),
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
        self.form.is_open()
    }

    pub fn is_confirming(&self) -> bool {
        self.confirming.is_some()
    }

    /// The dialog's title, `None` while it is closed.
    pub fn form_title(&self) -> Option<String> {
        self.form.on().map(|editing| match editing {
            Some(name) => format!("Edit {name}"),
            None => "New entry".to_owned(),
        })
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
        // Typing clears what a refusal said; the host asked is said while the first URL is the
        // one asked, and this field may become the first.
        self._subscriptions
            .push(cx.subscribe(&field, |this, _, event, cx| {
                if matches!(event, InputEvent::Change)
                    && (this.form_error.take().is_some() || this.host.is_some())
                {
                    cx.notify();
                }
            }));
        self.more_urls.push((self.next_url, field.clone()));
        self.next_url += 1;
        field
    }

    /// Removes the URL of the row `key`: the first one removed, the next takes its place.
    fn remove_url(&mut self, key: u64, cx: &mut Context<Self>) {
        if key == self.first_url {
            if self.more_urls.is_empty() {
                return;
            }
            let (next, field) = self.more_urls.remove(0);
            if let Some(fields) = &mut self.fields {
                fields.url = field;
            }
            self.first_url = next;
        } else {
            self.more_urls.retain(|(own, _)| *own != key);
        }
        cx.notify();
    }

    /// "Make first": the URL of the row `key` becomes the one lists show, the first before it
    /// coming second.
    fn make_url_first(&mut self, key: u64, cx: &mut Context<Self>) {
        let Some(at) = self.more_urls.iter().position(|(own, _)| *own == key) else {
            return;
        };
        let Some(fields) = &mut self.fields else {
            return;
        };
        let (_, field) = self.more_urls.remove(at);
        let first = std::mem::replace(&mut fields.url, field);
        self.more_urls.insert(0, (self.first_url, first));
        self.first_url = key;
        cx.notify();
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
    pub fn listed(
        &mut self,
        read: u64,
        listed: Result<Vec<VaultEntry>, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.unread.is_old(read) {
            return;
        }
        let known = listed.is_ok();
        match listed {
            Ok(list) => {
                self.problem = None;
                if self.listed.as_ref() != Some(&list) {
                    self.listed = Some(list);
                }
            }
            Err(why) => self.problem = Some(why.into()),
        }
        if known && let Some(names) = self.unread.read(read, cx) {
            let entry = names.iter().find(|name| {
                let mut listed = self.listed.iter().flatten();
                listed.any(|entry| entry.name == **name)
            });
            if let Some(name) = entry {
                self.edit(name, self.next_of_project, window, cx);
            }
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
        self.edit(name, true, window, cx);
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
        if self.form.is_open() {
            return None;
        }
        self.request_back
            .take()
            .map(|number| (number, self.shell.machine().map(str::to_owned)))
    }

    /// "Edit": the dialog on the entry's metadata, its secret left empty to keep it.
    pub fn replace(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.edit(name, false, window, cx);
    }

    /// Whether Edit on the entry `name` waits, which its row says.
    pub fn is_opening(&self, name: &str, cx: &App) -> bool {
        self.unread.is_awaited(name, cx)
    }

    /// "Edit" from Settings, or from a project's tab (`of_project`). An entry whose save is not
    /// read again yet opens once it is: filled with what it was, it would be saved back so, a use
    /// just removed given back.
    fn edit(&mut self, name: &str, of_project: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.unread.waits(name, cx) {
            self.next_of_project = of_project;
            self.read(cx);
            return;
        }
        let entry = self
            .listed
            .iter()
            .flatten()
            .find(|entry| entry.name == name)
            .cloned();
        if let Some(entry) = entry {
            self.fill(Some(&entry), true, window, cx);
            self.every_project = of_project && self.project.is_none();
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
        self.first_url = 0;
        self.next_url = 1;
        self.url_rows = RefCell::new(Listing::default().at_rest());
        for url in entry
            .map(|entry| entry.more_urls.clone())
            .unwrap_or_default()
        {
            self.url_field_made(&url, window, cx);
        }
        self.use_rows = RefCell::new(Listing::default().at_rest());
        self.why = None;
        self.host = None;
        self.connection = None;
        self.sent_secret = None;
        self.groups_open = false;
        self.uses_open = false;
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
        secret.update(cx, |f, cx| f.set_disabled(false, cx));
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
        self.form.open(editing);
        self.unread.forget(cx);
        self.form_error = None;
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
        self.form.close();
        self.form_error = None;
        self.sent_secret = None;
        self.clear_secret(false, window, cx);
        // Closed unsaved, the request's dialog under it has nothing to read again.
        self.request_back = None;
        cx.notify();
    }

    /// The secret leaves the field as soon as it is sent, or the dialog closed. `sent`: nothing is
    /// typed in its place while the save waits, as no answer would send it.
    fn clear_secret(&mut self, sent: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.set_secret("", window, cx);
        if let Some(fields) = &self.fields {
            fields.secret.update(cx, |f, cx| f.set_disabled(sent, cx));
        }
    }

    fn set_secret(&mut self, secret: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(fields) = &self.fields {
            fields.secret.update(cx, |f, cx| {
                f.set_disabled(false, cx);
                f.set_value(secret.to_owned(), window, cx);
            });
        }
    }

    fn write(&mut self, write: VaultWrite, asked: For<Writing>, cx: &mut Context<Self>) {
        self.form_error = None;
        self.problem = None;
        perform_later(&self.shell, Command::VaultWrite { write, asked }, cx);
        cx.notify();
    }

    /// Saves the dialog: a new entry, or the one edited.
    pub fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(original) = self.form.on().cloned() else {
            return;
        };
        if self.form.is_waiting() {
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
            self.form_error = Some(match as_page(cx) {
                true => say!("settings.subjects.vault.form.needs").into(),
                false => "An entry needs a name and a secret.".into(),
            });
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
            Some(was) => {
                let name = rename.unwrap_or(name);
                Writing::Saved { was, name }
            }
            None => Writing::Added(name),
        };
        self.clear_secret(true, window, cx);
        if let VaultWrite::Set { secret, .. } = &write {
            self.sent_secret = secret.clone();
        }
        let asked = self.form.ask(writing);
        if let Writing::Saved { was, name } = &asked.what {
            self.unread.saving(was, name, &asked, cx);
        }
        self.write(write, asked, cx);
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
            For::no_form(Writing::Removed(name.to_owned())),
            cx,
        );
    }

    /// The daemon's answer to a write: the list, read again, shows it; a refusal of
    /// the dialog it was asked from stays in it, every field as typed, the secret back in its
    /// field. Another dialog opened since is left as it is.
    pub fn written(
        &mut self,
        asked: For<Writing>,
        refused: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let its = self.form.answered(&asked, refused.is_none());
        if its {
            // Put back below if it is refused.
            self.clear_secret(false, window, cx);
        }
        let sent = self.sent_secret.take_if(|_| its);
        self.read(cx);
        match refused {
            None => {}
            Some(why) if !its => {
                let said = match asked.what {
                    Writing::Added(name) => format!("The entry {name} was not added"),
                    Writing::Saved { was, .. } => format!("The entry {was} was not saved"),
                    Writing::Removed(name) => format!("The entry {name} was not removed"),
                };
                toast(Toast::failure(said).detail(why), cx)
            }
            Some(why) => {
                if let Some(secret) = sent {
                    self.set_secret(&secret, window, cx);
                }
                self.form_error = Some(why.into());
            }
        }
        cx.notify();
    }

    pub fn is_sharing(&self) -> bool {
        self.sharing.is_open()
    }

    /// The machines the sharing dialog offers, once read.
    pub fn machines(&self) -> Option<&Result<Vec<String>, String>> {
        self.machines.as_ref()
    }

    /// Opens the dialog that shares the entry `name` with another machine, and reads which are
    /// online.
    pub fn share_with(&mut self, name: &str, cx: &mut Context<Self>) {
        self.sharing.open(());
        self.shared_name = name.to_owned();
        self.machines = None;
        perform_later(&self.shell, Command::ShareMachines, cx);
        self.modals
            .update(cx, |modals, cx| modals.open(SHARE_MODAL, cx));
        cx.notify();
    }

    /// The machines online, as the daemon read them.
    pub fn share_machines(&mut self, listed: Result<Vec<String>, String>, cx: &mut Context<Self>) {
        if self.sharing.is_open() {
            self.machines = Some(listed);
            cx.notify();
        }
    }

    fn share_to(&mut self, machine: &str, cx: &mut Context<Self>) {
        if !self.sharing.is_open() || self.sharing.is_waiting() {
            return;
        }
        let command = Command::VaultShare {
            name: self.shared_name.clone(),
            machine: machine.to_owned(),
            asked: self.sharing.ask(()),
        };
        perform_later(&self.shell, command, cx);
        cx.notify();
    }

    fn close_share(&mut self, cx: &mut Context<Self>) {
        self.sharing.close();
        cx.notify();
    }

    /// The daemon's answer to a share: the dialog it was asked from closes, shared or not, and a
    /// toast says it.
    pub fn shared(
        &mut self,
        asked: For,
        name: String,
        machine: String,
        refused: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.sharing.answered(&asked, true);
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
    pub fn share_dialog(this: &Entity<Self>, window: &mut Window, cx: &mut App) -> Modal {
        let s = this.read(cx);
        let (title, open) = (
            format!("Share the entry {} with…", s.shared_name),
            s.sharing.is_open(),
        );
        let closed = this.downgrade();
        let modal = crate::dialogs::modal_of(SHARE_MODAL, title, open, this, cx)
            .on_close(move |_, cx| {
                closed.update(cx, |this, cx| this.close_share(cx)).ok();
            })
            .sentence(SHARE_SENTENCE);
        let s = this.read(cx);
        let names = match &s.machines {
            Some(Ok(names)) => names.clone(),
            _ => Vec::new(),
        };
        let now = cx.background_executor().now();
        let reduce = cx.reduce_motion();
        s.machine_rows.borrow_mut().sync(
            names.into_iter().map(|name| (name.clone(), name)),
            now,
            reduce,
        );
        let drawn: Vec<_> = s
            .machine_rows
            .borrow()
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
            .leading(
                icon(crate::glyphs::MACHINES)
                    .size(px(14.))
                    .text_color(faint),
            )
            .line("Online")
            .on_click(window.listener_for(this, move |this, _, _, cx| this.share_to(&to, cx)));
            list = list.item(
                ElementId::Name(format!("share-item-{key}").into()),
                placement,
                row,
            );
        }
        let none = matches!(&s.machines, Some(Ok(names)) if names.is_empty());
        let problem = match &s.machines {
            Some(Err(why)) => Some(SharedString::from(why.clone())),
            _ => None,
        };
        modal.cancel_label("Close").child(
            div()
                .flex()
                .flex_col()
                .child(presence(
                    "vault-share-list-block",
                    !s.machine_rows.borrow().is_empty(),
                    list,
                ))
                .child(
                    presence(
                        "vault-share-none-block",
                        none,
                        EmptyLine::new("vault-share-none", crate::glyphs::MACHINES, NO_MACHINE),
                    )
                    .space(space::MD),
                )
                .child(problem_line("vault-share-problem", problem, space::MD, cx)),
        )
    }

    fn menu(&mut self, name: &str, cx: &mut Context<Self>) -> Entity<Menu> {
        let this = cx.entity().downgrade();
        let (edit, share_with, remove_it) = match as_page(cx) {
            true => (
                say!("common.change"),
                say!("settings.subjects.vault.copy"),
                say!("settings.subjects.vault.remove"),
            ),
            false => ("Edit", "Share with…", "Remove…"),
        };
        menu_of(&mut self.menus, "vault", name, cx, move |name, menu| {
            let (replace, share, remove) = (this.clone(), this.clone(), this.clone());
            let (to_replace, to_share, to_remove) =
                (name.to_owned(), name.to_owned(), name.to_owned());
            menu.entry(
                format!("replace-vault-{name}"),
                edit,
                None,
                move |window, cx| {
                    replace
                        .update(cx, |this, cx| this.replace(&to_replace, window, cx))
                        .ok();
                },
            )
            .entry(
                format!("share-vault-{name}"),
                share_with,
                None,
                move |_, cx| {
                    share
                        .update(cx, |this, cx| this.share_with(&to_share, cx))
                        .ok();
                },
            )
            .danger(format!("remove-vault-{name}"), remove_it, move |_, cx| {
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
        let waits = self.unread.is_awaited(&name, cx);
        said_opening(entry_row(id, entry, false, cx), waits)
            .more(menu)
            .on_click(cx.listener(move |this, _, window, cx| this.replace(&name, window, cx)))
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
        let paged = as_page(cx);
        let sentence = match stops {
            Some(stops) if paged => say!("settings.subjects.vault.removes_used", stops = stops),
            None if paged => say!("settings.subjects.vault.removes").to_owned(),
            Some(stops) => format!(
                "Its secret is deleted from your keyring, and {stops} while it names this entry."
            ),
            None => "Its secret is deleted from your keyring, and the tools that use it can no \
                     longer."
                .to_owned(),
        };
        crate::dialogs::confirm(
            "vault-removal",
            match paged {
                true => say!("settings.subjects.vault.removal", name = name),
                false => format!("Remove the entry {name}?"),
            },
            self.confirming.is_some(),
            cx,
        )
        .sentence(sentence)
        .action(match paged {
            true => say!("settings.subjects.vault.removal_action"),
            false => "Remove entry",
        })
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

    fn project_select(&self, this: WeakEntity<Self>, cx: &App) -> Select {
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
            .line("Only this project's agents see it.")
            .picture(choice_picture::project(name)),
        });
        let chosen = choices
            .iter()
            .position(|choice| *choice == self.project)
            .unwrap_or(0);
        Select::new("vault-project", options, chosen)
            .disabled(self.form.is_waiting())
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
    fn groups_offered(&self, this: WeakEntity<Self>, cx: &App) -> impl IntoElement + use<> {
        let groups = self.groups();
        let typed = self
            .fields
            .as_ref()
            .map(|fields| fields.group.read(cx).value().trim().to_owned())
            .unwrap_or_default();
        let field = self.fields.as_ref().map(|fields| fields.group.clone());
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
        let toggle = this.clone();
        let dropdown = Dropdown::new("vault-groups", "Existing groups")
            .leading(Icon::Folder)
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

    /// The URL's field: every URL an input of one width, one under the other with the field's
    /// gap, the first marked as the one lists show and followed by where its secret goes; with
    /// two or more, each its Remove and the others their "Make first" (a row folds away, one
    /// added unfolds, one made first slides); "New URL" under them at the field's left, and the
    /// line a URL added says.
    fn urls_block(
        section: &Entity<Self>,
        label: SharedString,
        window: &mut Window,
        cx: &mut App,
    ) -> gpui_kit::AnyElement {
        let now = cx.background_executor().now();
        let reduce = cx.reduce_motion();
        // Read first: the fades below write the window's state, not the section's.
        let s = section.read(cx);
        let Some(first) = s.fields.as_ref().map(|fields| fields.url.clone()) else {
            return div().into_any_element();
        };
        let all: Vec<(u64, Entity<InputState>)> = std::iter::once((s.first_url, first))
            .chain(s.more_urls.iter().cloned())
            .collect();
        s.url_rows.borrow_mut().sync(
            all.iter()
                .enumerate()
                .map(|(at, (key, field))| (key.to_string(), (*key, field.clone(), at == 0))),
            now,
            reduce,
        );
        let saving = s.form.is_waiting();
        let many = all.len() > 1;
        let drawn: Vec<_> = s
            .url_rows
            .borrow()
            .rows()
            .map(|row| {
                let ((key, field, was_first), placement) = (row.value.clone(), row.placement);
                let at = all.iter().position(|(own, _)| *own == key);
                // Every row draws the first's lines, said only while it is first.
                let marked = match at {
                    Some(_) => at == Some(0),
                    None => was_first,
                };
                let goes_to = s
                    .goes_to(key, marked, at == Some(0), &field, cx)
                    .into_any_element();
                (key, field, at, marked, goes_to, placement)
            })
            .collect();
        let typed: Vec<String> = all
            .iter()
            .map(|(_, field)| field.read(cx).value().trim().to_owned())
            .filter(|url| !url.is_empty())
            .collect();
        let widens = (matches!(s.form.on(), Some(Some(_)))
            && typed.iter().any(|url| !s.urls_before.contains(url)))
        .then(|| SharedString::from(URL_WIDENS));
        let button = look().sizes.icon_button;
        // The buttons' room comes and goes in every row at once: the inputs keep one width.
        let room = fade("vault-url-buttons", many, PANEL, window, cx);
        let mute = palette(cx).mute;
        let mut rows = div().id("vault-urls").flex().flex_col().gap(space::SM);
        for (key, field, at, marked, goes_to, placement) in drawn {
            // A row folding away keeps its field as it was, and no button.
            let is_first = at == Some(0);
            let id = match is_first {
                true => SharedString::from("vault-url"),
                false => SharedString::from(format!("vault-url-{key}")),
            };
            let lifted = fade(
                SharedString::from(format!("vault-url-make-first-fade-{key}")),
                many && !is_first && at.is_some(),
                PANEL,
                window,
                cx,
            );
            let this = section.downgrade();
            let make_first = (lifted > 0.).then(|| {
                Button::icon(
                    SharedString::from(format!("vault-url-make-first-{key}")),
                    Icon::ChevronUp,
                    "Make first",
                )
                .disabled(saving)
                .on_click(move |_, _, cx| {
                    this.update(cx, |this, cx| this.make_url_first(key, cx))
                        .ok();
                })
            });
            let this = section.downgrade();
            let remove = (room > 0. && at.is_some()).then(|| {
                Button::icon(
                    SharedString::from(format!("vault-url-remove-{key}")),
                    Icon::Close,
                    "Remove",
                )
                .disabled(saving)
                .on_click(move |_, _, cx| {
                    this.update(cx, |this, cx| this.remove_url(key, cx)).ok();
                })
            });
            let slot = |id: String, shown: f32, button_el: Option<Button>| {
                div()
                    .id(SharedString::from(id))
                    .flex_none()
                    .w(button * room)
                    .ml(space::SM * room)
                    .overflow_hidden()
                    .opacity(shown)
                    .children(button_el)
            };
            let line = div()
                .flex()
                .items_center()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(boxed(id.clone(), Input::new(&field), cx)),
                )
                .child(slot(
                    format!("vault-url-make-first-slot-{key}"),
                    room.min(lifted),
                    make_first,
                ))
                .child(slot(format!("vault-url-remove-slot-{key}"), room, remove));
            let mut content = div()
                .id(SharedString::from(format!("vault-url-row-{key}")))
                .flex()
                .flex_col()
                .child(line);
            // The first's lines fold out of the row that stops being first, which keeps its
            // height while it folds or slides. A row folding away keeps them as they were, and
            // folds them with it.
            let said =
                (marked && (many || at.is_none())).then(|| SharedString::from("Shown first"));
            let first_id = match is_first {
                true => SharedString::from("vault-url-first"),
                false => SharedString::from(format!("vault-url-first-{key}")),
            };
            content = content.child(goes_to).child(
                presence_of(
                    SharedString::from(format!("vault-url-first-block-{key}")),
                    said,
                    move |said| {
                        div()
                            .id(first_id.clone())
                            .reads(said.clone())
                            .text_detail()
                            .text_color(mute)
                            .child(said)
                            .test_support()
                            .into_any_element()
                    },
                )
                .space(space::XS),
            );
            rows = rows.child(
                Item::new(
                    SharedString::from(format!("vault-url-item-{key}")),
                    placement,
                    content,
                )
                .gap(space::SM),
            );
        }
        let this = section.downgrade();
        Field::new(
            "vault-url-field",
            label,
            div()
                .flex()
                .flex_col()
                .child(rows)
                .child(spaced(
                    space::SM,
                    div().flex().child(
                        Button::quiet("vault-url-add", "New URL")
                            .leading(Icon::Plus)
                            .disabled(saving)
                            .on_click(move |_, window, cx| {
                                this.update(cx, |this, cx| this.add_url(window, cx)).ok();
                            }),
                    ),
                ))
                .child(
                    presence_of("vault-url-widens-block", widens, move |said| {
                        div()
                            .id("vault-url-widens")
                            .reads(said.clone())
                            .text_detail()
                            .text_color(mute)
                            .child(said)
                            .test_support()
                            .into_any_element()
                    })
                    .space(space::XS),
                ),
        )
        .optional()
        .into_any_element()
    }

    /// The connections the window knows, as `connection.list` said them.
    fn servers(&self, cx: &App) -> Vec<Server> {
        self.shell
            .upgrade()
            .map(|shell| {
                shell
                    .read(cx)
                    .connections(cx)
                    .read(cx)
                    .servers()
                    .unwrap_or_default()
                    .to_vec()
            })
            .unwrap_or_default()
    }

    /// The entry's name as the dialog will save it.
    fn entry_name(&self, cx: &App) -> String {
        match self.form.on() {
            Some(Some(name)) => name.clone(),
            _ => self
                .fields
                .as_ref()
                .map(|fields| fields.name.read(cx).value().trim().to_owned())
                .unwrap_or_default(),
        }
    }

    /// The entry's uses, one row each of the kit's list (its kind's icon, its name, what it does
    /// with the entry, and its Remove: a row folds away, one added unfolds), "Not used yet" when
    /// there is none, the menu that adds one under them, and the line a use added says.
    /// Removing the last row unbinds the entry.
    fn binding(
        &self,
        this: WeakEntity<Self>,
        label: SharedString,
        cx: &App,
    ) -> impl IntoElement + use<> {
        let p = palette(cx);
        let now = cx.background_executor().now();
        let reduce = cx.reduce_motion();
        self.use_rows.borrow_mut().sync(
            self.bound
                .iter()
                .map(|bound| (bound.clone(), bound.clone())),
            now,
            reduce,
        );
        let saving = self.form.is_waiting();
        let servers = self.servers(cx);
        let entry = self.entry_name(cx);
        let mut card = ListCard::new("vault-uses");
        for row in self.use_rows.borrow().rows() {
            let bound = row.value.clone();
            let this = this.clone();
            let mut list_row = ListRow::new(
                SharedString::from(format!("vault-use-{bound}")),
                SharedString::from(use_title(&bound)),
            )
            .leading(icon(use_icon(&bound)).size(px(14.)).text_color(p.faint))
            .trailing(
                Button::icon(
                    SharedString::from(format!("vault-use-remove-{bound}")),
                    Icon::Close,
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
            );
            if let Some(line) = use_line(row.value, &servers, &entry) {
                list_row = list_row.line(line);
            }
            card = card.item(
                SharedString::from(format!("vault-use-item-{}", row.key)),
                row.placement,
                list_row,
            );
        }
        let offered: Vec<String> = servers
            .iter()
            .map(|server| flottille_core::vault::connection(&server.name))
            .filter(|bound| !self.bound.contains(bound))
            .collect();
        let mut items: Vec<MenuItem> = offered
            .iter()
            .map(|bound| {
                let this = this.clone();
                let chosen = bound.clone();
                let item = MenuItem::new(
                    SharedString::from(format!("vault-use-add-{bound}")),
                    SharedString::from(use_title(bound)),
                );
                let item = match choice_picture::brand(bound) {
                    Some(logo) => item.picture(logo),
                    None => item.leading(use_icon(bound)),
                };
                item.detail("Connection").on_click(move |_, cx| {
                    let chosen = chosen.clone();
                    this.update(cx, |this, cx| {
                        this.uses_open = false;
                        this.bound.push(chosen);
                        cx.notify();
                    })
                    .ok();
                })
            })
            .collect();
        if items.is_empty() {
            items.push(
                MenuItem::new("vault-use-add-none", "No other connection")
                    .leading(crate::glyphs::PLUG)
                    .disabled(match servers.is_empty() {
                        true => "No connection is declared",
                        false => "Every connection uses it already",
                    }),
            );
        }
        let toggle = this.clone();
        let add = Dropdown::new("vault-use-add", "Add a use")
            .leading(Icon::Plus)
            .open(self.uses_open && !saving)
            .on_toggle(move |_, cx| {
                toggle
                    .update(cx, |this, cx| {
                        this.uses_open = !this.uses_open;
                        cx.notify();
                    })
                    .ok();
            })
            .entries(items);
        let widens = self
            .bound
            .iter()
            .any(|bound| !self.bound_before.contains(bound))
            .then_some(())
            .filter(|_| matches!(self.form.on(), Some(Some(_))))
            .map(|_| SharedString::from(WIDENS));
        let none = self.bound.is_empty().then(|| SharedString::from(NOT_USED));
        let mute = p.mute;
        let quiet = move |id: &'static str| {
            move |said: SharedString| {
                div()
                    .id(id)
                    .reads(said.clone())
                    .text_detail()
                    .text_color(mute)
                    .child(said)
                    .test_support()
                    .into_any_element()
            }
        };
        spaced(
            space::LG,
            Field::new(
                "vault-uses-field",
                label,
                div()
                    .flex()
                    .flex_col()
                    .child(presence("vault-uses-block", !self.bound.is_empty(), card))
                    .child(presence_of(
                        "vault-uses-none-block",
                        none,
                        quiet("vault-uses-none"),
                    ))
                    .child(spaced(space::SM, div().flex().child(add)))
                    .child(
                        presence_of("vault-widens-block", widens, quiet("vault-widens"))
                            .space(space::XS),
                    ),
            )
            .optional(),
        )
    }

    /// Where the secret goes, as the daemon read the URL asked (what a connection's login would
    /// use), under the URL's field whether the entry is bound or not: the URL's text can read
    /// like another host. It folds away once the URL is no longer the one asked.
    ///
    /// Drawn under every URL's row, said only under the first's `field` (`said`: a row folding
    /// away keeps it, the one that is `first` now is named `vault-goes-to`): the line folds out
    /// of a row that stops being first.
    fn goes_to(
        &self,
        key: u64,
        said: bool,
        first: bool,
        field: &Entity<InputState>,
        cx: &App,
    ) -> impl IntoElement + use<> {
        let mute = palette(cx).mute;
        let url = field.read(cx).value().trim().to_owned();
        let host = self
            .host
            .clone()
            .filter(|(_, asked)| said && url == asked.trim())
            .map(|(host, _)| SharedString::from(host));
        let id = match first {
            true => SharedString::from("vault-goes-to"),
            false => SharedString::from(format!("vault-goes-to-{key}")),
        };
        presence_of(
            SharedString::from(format!("vault-goes-to-block-{key}")),
            host,
            move |host| line(id.clone(), "Goes to", host, mute),
        )
        .space(space::XS)
    }

    /// The entry's dialog, open or closing: the window's host draws it over the page shown.
    pub fn dialog(this: &Entity<Self>, window: &mut Window, cx: &mut App) -> Modal {
        let p = palette(cx);
        let s = this.read(cx);
        let open = s.form.is_open();
        let title = match as_page(cx) {
            true => s.key_title(),
            false => s
                .form_title()
                .unwrap_or_else(|| "New entry".to_owned())
                .into(),
        };
        let closed = this.downgrade();
        let modal =
            crate::dialogs::modal_of(MODAL, title, open, this, cx).on_close(move |window, cx| {
                closed.update(cx, |this, cx| this.close(window, cx)).ok();
            });
        if !open {
            return modal;
        }
        if as_page(cx) {
            return Self::key_form(this, modal, window, cx);
        }
        let urls = Self::urls_block(this, "URL".into(), window, cx);
        let s = this.read(cx);
        let Some(original) = s.form.on().cloned() else {
            return modal;
        };
        let select = s.project_select(this.downgrade(), cx);
        let binding = s.binding(this.downgrade(), "Uses".into(), cx);
        let groups = s.groups_offered(this.downgrade(), cx);
        let error =
            problem_line("vault-error", s.form_error.clone(), space::LG, cx).into_any_element();
        let saving = s.form.is_waiting();
        let fields = s.fields.as_ref().expect("made when the form opens");
        let description = Field::new(
            "vault-description-field",
            "What it is for",
            boxed("vault-description", Input::new(&fields.description), cx),
        )
        .optional();
        let description = match &s.why {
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
            .child(spaced(space::LG, urls))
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
                            s.connection
                                .as_deref()
                                .map(|connection| SharedString::from(connection_note(connection))),
                            move |note| {
                                div()
                                    .id("vault-connection-note")
                                    .reads(note.clone())
                                    .text_detail()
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
                            (s.every_project && s.project.is_none())
                                .then(|| SharedString::from(EVERY_PROJECT_NOTE)),
                            move |note| {
                                div()
                                    .id("vault-every-project-note")
                                    .reads(note.clone())
                                    .text_detail()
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
        let body = crate::dialogs::following("vault-form", body, window, cx);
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
                .disabled(saving)
                .on_click(window.listener_for(this, |this, _, window, cx| this.save(window, cx))),
            )
    }
}

impl VaultSection {
    /// The rows of the features' keys: each key set, its feature, its account, its state and the
    /// link to its setting; nothing here shows, edits or removes it.
    fn key_list(&mut self, cx: &mut Context<Self>) -> ListCard {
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
                    match as_page(cx) {
                        true => say!("settings.subjects.vault.see"),
                        false => "Open its setting",
                    },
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
            let row = ListRow::new(
                SharedString::from(format!("vault-key-{feature}")),
                SharedString::from(key.said.clone()),
            )
            .line(SharedString::from(line));
            let row = match as_page(cx) {
                true => row.trailing(div().children(link)),
                false => row
                    .leading(icon(Icon::Key).size(px(14.)).text_color(p.faint))
                    .below(div().flex().children(link)),
            };
            list = list.item(
                ElementId::Name(format!("vault-key-item-{feature}").into()),
                placement,
                row,
            );
        }
        list
    }

    /// "Feature keys", folded at the vault's bottom.
    fn feature_keys(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let p = palette(cx);
        let list = self.key_list(cx);
        let count = self.keys.as_ref().map_or(0, Vec::len);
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
                                    .reads(FEATURE_KEYS_SENTENCE)
                                    .text_detail()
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
    /// The rows as they are now, each under the place `place` gives it, in the `order` of the
    /// places.
    fn sync_rows(
        &mut self,
        place: fn(&VaultEntry) -> Place,
        order: fn(&Place) -> PlaceOrder,
        cx: &mut Context<Self>,
    ) {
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
                let its = place(entry);
                if !places.contains(&its) {
                    places.push(its);
                }
            }
            places.sort_by_key(order);
            self.rows.sync(
                places,
                listed.into_iter().map(|e| (e.name.clone(), place(&e), e)),
                now,
                reduce,
            );
        }
    }

    /// Each place's rows as drawn, read before the rows are built (`row` takes `self`), a place
    /// being where `place` says an entry is listed.
    fn drawn(&self, place: fn(&VaultEntry) -> Place) -> Vec<(Place, usize, Vec<DrawnRow>)> {
        // Where each entry is now: its row there is `vault-item-<name>`, as it was in one list; the
        // copy that folds away from the place it left has the id of its place.
        let now: HashMap<&str, Place> = self
            .listed
            .iter()
            .flatten()
            .map(|e| (e.name.as_str(), place(e)))
            .collect();
        self.rows
            .groups()
            .map(|g| {
                let rows = g
                    .rows()
                    .map(|row| {
                        let id = match now.get(row.key) {
                            Some(now) if now != g.group => row.id(),
                            _ => ElementId::Name(format!("vault-item-{}", row.key).into()),
                        };
                        (id, row.placement, row.value.clone())
                    })
                    .collect();
                (g.group.clone(), g.len(), rows)
            })
            .collect()
    }

    /// The entries, one fold per project they are seen by (every project's first), each holding
    /// its groups' folds in alphabetical order, then its entries with no group.
    fn folds(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let places = self.drawn(place_of);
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
        if as_page(cx) {
            return self.page(cx);
        }
        self.sync_rows(place_of, place_order, cx);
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
            .into_any_element()
    }
}

/// What the field of an entry's uses says when it has none.
pub const NOT_USED: &str = "Not used yet";

/// A use's name as the user knows it: a connection's name in words (`agent_browser` is
/// `Agent browser`), what [`flottille_core::vault::use_said`] says of another use.
fn use_title(bound: &str) -> String {
    match bound.strip_prefix("connection:") {
        Some(name) if !name.is_empty() => {
            let words = name.replace(['_', '-'], " ");
            let mut chars = words.chars();
            chars
                .next()
                .map(|first| first.to_uppercase().chain(chars).collect())
                .unwrap_or_default()
        }
        _ => flottille_core::vault::use_said(bound).unwrap_or_else(|| bound.to_owned()),
    }
}

fn use_icon(bound: &str) -> Icon {
    match bound.starts_with("connection:") {
        true => crate::glyphs::PLUG,
        false => crate::glyphs::LOCK,
    }
}

/// What the use does with the entry `entry`, as its connection's declaration says: a connection
/// the window does not know says nothing.
fn use_line(bound: &str, servers: &[Server], entry: &str) -> Option<String> {
    let name = bound.strip_prefix("connection:")?;
    let server = servers.iter().find(|server| server.name == name)?;
    let to = server
        .url
        .as_deref()
        .and_then(url_host)
        .map(|host| format!(" to {host}"))
        .unwrap_or_default();
    if entry == format!("{name}.oauth") {
        return Some("Holds the tokens it signs in with".to_owned());
    }
    if let Some((variable, _)) = server.env.iter().find(|(_, own)| *own == entry) {
        return Some(format!("Gives it to its server as {variable}"));
    }
    if let Some((header, _)) = server.headers.iter().find(|(_, own)| *own == entry) {
        return Some(format!("Sends it in the header {header}{to}"));
    }
    if let Some(secret) = server.secrets.iter().find(|secret| secret.entry == entry) {
        let how = match secret.place.as_str() {
            "header" if secret.prefix.trim().eq_ignore_ascii_case("bearer") => {
                "as a bearer token".to_owned()
            }
            "header" => format!("in the header {}", secret.name),
            "query" => format!("in the query parameter {}", secret.name),
            "cookie" => format!("in the cookie {}", secret.name),
            _ => "as basic authentication".to_owned(),
        };
        return Some(format!("Sends it {how}{to}"));
    }
    // Named nowhere in its declaration: its adapter's login reads it.
    Some("Signs in with it".to_owned())
}

/// The host of `url`, without its scheme, port, path or user.
fn url_host(url: &str) -> Option<&str> {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#']).next()?;
    let host = authority.rsplit('@').next()?;
    let host = match host.strip_prefix('[') {
        Some(v6) => v6.split(']').next()?,
        None => host.split(':').next()?,
    };
    (!host.is_empty()).then_some(host)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn server(declared: serde_json::Value) -> Vec<Server> {
        vec![Server::of(&declared)]
    }

    #[test]
    fn a_bearer_token_is_said_with_the_host_it_goes_to() {
        let servers = server(
            json!({"name": "notes", "url": "https://api.example.test/mcp",
            "secrets": [{"in": "header", "name": "Authorization", "prefix": "Bearer ",
                "entry": "notes-key"}]}),
        );
        assert_eq!(
            use_line("connection:notes", &servers, "notes-key").as_deref(),
            Some("Sends it as a bearer token to api.example.test")
        );
    }

    #[test]
    fn a_header_is_said_by_its_name() {
        let servers = server(
            json!({"name": "notes", "url": "https://api.example.test/mcp",
            "headers": {"X-Api-Key": {"vault": "notes-key"}}}),
        );
        assert_eq!(
            use_line("connection:notes", &servers, "notes-key").as_deref(),
            Some("Sends it in the header X-Api-Key to api.example.test")
        );
    }

    #[test]
    fn a_variable_is_said_by_its_name() {
        let servers = server(json!({"name": "notes", "command": ["notes-server"],
            "env": {"NOTES_KEY": {"vault": "notes-key"}}}));
        assert_eq!(
            use_line("connection:notes", &servers, "notes-key").as_deref(),
            Some("Gives it to its server as NOTES_KEY")
        );
    }

    #[test]
    fn the_oauth_entry_holds_the_sign_in_tokens() {
        let servers = server(json!({"name": "notes", "url": "https://api.example.test/mcp"}));
        assert_eq!(
            use_line("connection:notes", &servers, "notes.oauth").as_deref(),
            Some("Holds the tokens it signs in with")
        );
    }

    #[test]
    fn an_entry_named_nowhere_signs_in() {
        let servers = server(json!({"name": "agent_browser", "command": ["browser"]}));
        assert_eq!(
            use_line("connection:agent_browser", &servers, "shop").as_deref(),
            Some("Signs in with it")
        );
        assert_eq!(use_line("connection:unknown", &servers, "shop"), None);
    }

    #[test]
    fn the_host_of_a_url_has_no_sign_in_port_or_path() {
        assert_eq!(
            url_host("https://me:pw@api.example.test:8443/v1/items?all#top"),
            Some("api.example.test")
        );
        assert_eq!(
            url_host("me@api.example.test:8443/v1"),
            Some("api.example.test")
        );
        assert_eq!(url_host("https://[::1]:8080/"), Some("::1"));
        assert_eq!(url_host("https:///nothing"), None);
    }
}

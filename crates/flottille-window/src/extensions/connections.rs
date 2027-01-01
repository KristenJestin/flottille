//! Connections in the window (`docs/extensions.md`, "Connections"): under the page of its row of
//! Settings › Features, while it is on, the user's MCP servers in the list pattern (rule 7), the
//! form dialog that declares one or edits it, and the review of what a server announces against
//! what was accepted, in a large dialog. Everything is a `connection.*` method of the daemon,
//! read again when a `connection.*` event says one changed; a result is a toast. A server's
//! secrets are vault entries: the window names them and never holds a value.

mod does;
mod form;
mod services;
mod words;

pub(crate) use services::{rule, titled};

use std::cell::{Ref, RefCell, RefMut};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use gpui_design_system::motion::{Motion, PANEL};
use gpui_design_system::{
    Button, Confirm, DiffLine, EmptyLine, Field, Grouped, Icon, ListCard, ListRow, Listing, Menu,
    Modal, Select, SelectOption, Switch, Tag, Toast, Tone, Type as _, changing, fuzzy, icon,
    palette, presence, presence_of, space, toast,
};
use gpui_kit::base::input::{Input, InputEvent, InputState};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, FocusHandle, Focusable as _,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString, Styled, Subscription,
    TestSupportExt as _, Window, div, px,
};
use serde_json::{Map, Value, json};

use crate::a11y::Told as _;
use crate::actions::Command;
use crate::commands::{boxed, boxed_short, line_field, perform_later, problem_line};
use crate::design::Scale as _;
use crate::glyphs;
use crate::modals::Modals;
use crate::opening::{For, Opened, Unread, said_opening};
use crate::providers::next_read;
use crate::sentences::say;
use crate::vault::{VaultEntry, VaultSection};

/// Its name in `extension.list`.
pub const NAME: &str = "connections";
/// What the row of a connection says that all machines declare and this machine does not.
const FROM_ALL: &str = "From all machines";

/// The ids of the section's two dialogs, the ones the window's host holds: the server's form, and
/// the review of a connection.
pub const FORM_MODAL: &str = "connection-modal";
pub const REVIEW_MODAL: &str = "connection-review";
/// The dialog that shares a connection with another machine of the user's.
pub const SHARE_MODAL: &str = "connection-share-modal";

/// What the sharing dialog says under its title.
pub const SHARE_SENTENCE: &str = "Its declaration goes to the machine you choose, which signs in \
                                  for itself: the tokens of a sign-in here stay here.";

/// What the sharing dialog says when no runner of the user's is online.
pub const NO_RUNNER: &str = "No other machine of yours that runs agents is online.";

/// How the copy of a connection shared from this window is on the machine it went to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Elsewhere {
    SignedOut,
    SigningIn,
    SignedIn,
}

impl Elsewhere {
    fn said(self, machine: &str) -> String {
        match self {
            Elsewhere::SignedOut => format!("On {machine}: not signed in yet"),
            Elsewhere::SigningIn => {
                format!("On {machine}: signing in, finish it in your browser")
            }
            Elsewhere::SignedIn => format!("On {machine}: signed in"),
        }
    }
}

/// What the list of servers is for.
pub const SENTENCE: &str = "Each server is one tool of every agent once you have reviewed what \
                            it gives them.";

/// What the variables' field says: where their values come from.
pub const VARIABLES_HINT: &str = "Each one's value is a vault entry every project sees, put \
                                  where it goes when the server starts. In Ask and Auto, agents do \
                                  not see it; in Full, a command they run can read it.";

/// What the secrets' field says: where their values come from and go.
pub const SECRETS_HINT: &str = "Each one's value is a vault entry every project sees, put in a \
                                header (after its prefix, such as \"Bearer \"), a query parameter, \
                                a cookie or basic authentication of every request. In Ask and \
                                Auto, agents do not see it; in Full, a command they run can read it.";

/// What the limits' field says.
pub const LIMITS_HINT: &str = "An argument of that name may take only these values, in every \
                               action that has it.";

/// The radio's label of what happens when an agent calls an action.
pub const WHEN_CALLED: &str = "When an agent calls it";

/// The header most services take a key in, and what is before it there.
const KEY_HEADER: &str = "Authorization";
const KEY_PREFIX: &str = "Bearer ";

/// Where a secret goes in a URL's requests: the words of `secrets = [{in, ..}]`, with the labels
/// the form's select says them in.
const PLACES: [(&str, &str); 4] = [
    ("header", "Header"),
    ("query", "Query parameter"),
    ("cookie", "Cookie"),
    ("basic", "Basic authentication"),
];

/// A line of a connection's `secrets`: the vault entry, never its value.
#[derive(Clone, Debug, PartialEq)]
pub struct ServerSecret {
    /// `header`, `query`, `cookie` or `basic`.
    pub place: String,
    /// The header's, the query parameter's or the cookie's name; empty for basic.
    pub name: String,
    /// Written before the secret in a header (`Bearer `).
    pub prefix: String,
    pub entry: String,
}

impl ServerSecret {
    /// The line a card says it in: where it goes, its prefix, and the entry it is read from.
    pub fn said(&self) -> String {
        let place = match self.place.as_str() {
            "header" => format!("the header {}", self.name),
            "query" => format!("the query parameter {}", self.name),
            "cookie" => format!("the cookie {}", self.name),
            _ => "basic authentication".to_owned(),
        };
        let prefix = match self.prefix.is_empty() {
            true => String::new(),
            false => format!(" after {:?}", self.prefix),
        };
        format!("{place}{prefix} from the vault entry {}", self.entry)
    }
}

/// A connection, as `connection.list` says it.
#[derive(Clone, Debug, PartialEq)]
pub struct Server {
    pub name: String,
    pub about: String,
    pub enabled: bool,
    pub command: Option<Vec<String>>,
    pub url: Option<String>,
    /// Each variable (or header, for a URL) and the vault entry it names.
    pub env: BTreeMap<String, String>,
    pub headers: BTreeMap<String, String>,
    /// The other secrets of its requests, each with where it goes: a header with a prefix, a
    /// query parameter, a cookie, basic authentication.
    pub secrets: Vec<ServerSecret>,
    pub only: BTreeMap<String, Vec<String>>,
    /// The projects whose agents do not get it.
    pub except: Vec<String>,
    /// The OAuth client id registered with the authorization server of its URL.
    pub client_id: Option<String>,
    /// How long each of its browsers is kept with no call, in minutes, when it is set.
    pub idle_minutes: Option<u64>,
    /// `off`, `awaiting review`, `cut off` or `ready`.
    pub state: String,
    /// What changed when it was cut off.
    pub cut_off: Option<String>,
    /// When that was seen, in milliseconds.
    pub cut_off_at: Option<u64>,
    /// Why its server did not start.
    pub failing: Option<String>,
    /// Why its URL is not reached: the URL it was served is a cleaned one, never saved back.
    pub url_fault: Option<String>,
    /// Why it must sign in again.
    pub signed_out: Option<String>,
    /// The version accepted, once it was.
    pub version: Option<String>,
    /// Each action accepted and its setting (`judged`, `passes`, `asked` or `off`).
    pub actions: Vec<(String, String)>,
    /// All machines declare it and this machine does not: nothing here removes it.
    pub from_all: bool,
    /// What its last start found of the system browser it drives: its version far from the one
    /// Playwright is built for (#1763).
    pub browser_warning: Option<String>,
}

impl Server {
    pub fn of(value: &Value) -> Self {
        let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        let entries = |value: &Value| {
            value
                .as_object()
                .into_iter()
                .flatten()
                .map(|(name, entry)| (name.clone(), text(&entry["vault"])))
                .collect()
        };
        Self {
            name: text(&value["name"]),
            about: text(&value["about"]),
            enabled: value["enabled"] != false,
            command: value["command"]
                .as_array()
                .map(|words| words.iter().map(text).collect()),
            url: value["url"].as_str().map(str::to_owned),
            env: entries(&value["env"]),
            headers: entries(&value["headers"]),
            secrets: value["secrets"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|secret| ServerSecret {
                    place: text(&secret["in"]),
                    name: text(&secret["name"]),
                    prefix: text(&secret["prefix"]),
                    entry: text(&secret["entry"]),
                })
                .collect(),
            only: value["only"]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(argument, values)| {
                    let values = values.as_array().into_iter().flatten().map(text).collect();
                    (argument.clone(), values)
                })
                .collect(),
            except: value["except"]
                .as_array()
                .into_iter()
                .flatten()
                .map(text)
                .collect(),
            client_id: value["client_id"].as_str().map(str::to_owned),
            idle_minutes: value["idle_minutes"].as_u64(),
            state: text(&value["state"]),
            cut_off: value["cut_off"].as_str().map(str::to_owned),
            cut_off_at: value["cut_off_at"].as_u64(),
            failing: value["failing"].as_str().map(str::to_owned),
            url_fault: value["url_fault"].as_str().map(str::to_owned),
            signed_out: value["signed_out"].as_str().map(str::to_owned),
            version: value["server"]["version"].as_str().map(str::to_owned),
            from_all: value["from_all"] == true,
            browser_warning: value["browser_warning"].as_str().map(str::to_owned),
            actions: value["actions"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|action| (text(&action["name"]), text(&action["setting"])))
                .collect(),
        }
    }

    /// Ready to be called: what the row of Features counts.
    pub fn is_on(&self) -> bool {
        self.state == "ready"
    }

    /// Its state, said once on its row.
    pub fn line(&self) -> String {
        match self.state.as_str() {
            "ready" => match &self.failing {
                Some(why) => format!("Failing: {why}"),
                None => {
                    let on = self.actions.iter().filter(|(_, s)| s != "off").count();
                    match on {
                        1 => "On · 1 action".to_owned(),
                        n => format!("On · {n} actions"),
                    }
                }
            },
            "awaiting review" if self.version.is_none() => "Waiting for its first review".into(),
            "awaiting review" => "Waiting for a review of your edit".into(),
            "signed out" => "Signed out: sign in again".into(),
            "cut off" => format!(
                "Stopped: {}, review it",
                stopped_by(self.cut_off.as_deref().unwrap_or_default())
            ),
            _ => "Off".into(),
        }
    }
}

/// What cut a connection off, in the words of its row: a new version is said as such.
fn stopped_by(changed: &str) -> String {
    let said: Vec<String> = changed
        .split("; ")
        .filter(|part| !part.is_empty())
        .map(|part| match part.starts_with("the server is now ") {
            true => "new version".to_owned(),
            false => part.to_owned(),
        })
        .collect();
    match said.is_empty() {
        true => "it changed".into(),
        false => said.join(", "),
    }
}

/// A command as one line, each word quoted only when it must be.
pub fn command_line(words: &[String]) -> String {
    words
        .iter()
        .map(|word| {
            let plain = !word.is_empty()
                && word
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_./:=@,+%".contains(c));
            match (plain, word.contains('\'')) {
                (true, _) => word.clone(),
                (false, false) => format!("'{word}'"),
                (false, true) => format!("\"{word}\""),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// One line of a diff between two texts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    Same(String),
    Removed(String),
    Added(String),
}

impl Line {
    fn diff_line(&self) -> DiffLine {
        match self {
            Line::Same(text) => DiffLine::kept(text.clone()),
            Line::Removed(text) => DiffLine::removed(text.clone()),
            Line::Added(text) => DiffLine::added(text.clone()),
        }
    }
}

/// `old` against `new`, line by line: the lines both keep, in order, and around them what one
/// removed and the other added.
pub fn line_diff(old: &str, new: &str) -> Vec<Line> {
    let (a, b): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
    // The longest run of lines both keep, by the usual table.
    let mut kept = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            kept[i][j] = match a[i] == b[j] {
                true => kept[i + 1][j + 1] + 1,
                false => kept[i + 1][j].max(kept[i][j + 1]),
            };
        }
    }
    let (mut i, mut j, mut lines) = (0, 0, Vec::new());
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            lines.push(Line::Same(a[i].to_owned()));
            (i, j) = (i + 1, j + 1);
        } else if j < b.len() && (i == a.len() || kept[i][j + 1] >= kept[i + 1][j]) {
            lines.push(Line::Added(b[j].to_owned()));
            j += 1;
        } else {
            lines.push(Line::Removed(a[i].to_owned()));
            i += 1;
        }
    }
    // What was removed is read before what replaced it.
    let mut ordered: Vec<Line> = Vec::with_capacity(lines.len());
    for line in lines {
        if let Line::Removed(_) = line {
            let at = ordered
                .iter()
                .rposition(|l| !matches!(l, Line::Added(_)))
                .map_or(0, |at| at + 1);
            ordered.insert(at, line);
        } else {
            ordered.push(line);
        }
    }
    ordered
}

/// An action as the review shows it: its description and its arguments, one line each.
fn action_text(action: &Value) -> String {
    let mut lines = vec![
        action["description"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
    ];
    let required: Vec<&str> = action["schema"]["required"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let properties = action["schema"]["properties"].as_object();
    if let Some(properties) = properties.filter(|p| !p.is_empty()) {
        lines.push("Arguments:".into());
        for (name, schema) in properties {
            let kind = schema["type"].as_str().unwrap_or("any");
            let needed = match required.contains(&name.as_str()) {
                true => ", required",
                false => "",
            };
            let about = schema["description"]
                .as_str()
                .map(|d| format!(": {d}"))
                .unwrap_or_default();
            lines.push(format!("  {name} ({kind}{needed}){about}"));
        }
    }
    // The server's claims about itself: shown, never used.
    let claims: Vec<&str> = [
        ("readOnlyHint", "only reads"),
        ("destructiveHint", "may destroy"),
        ("idempotentHint", "does the same when repeated"),
        ("openWorldHint", "reaches outside"),
    ]
    .into_iter()
    .filter(|(hint, _)| action["annotations"][hint] == true)
    .map(|(_, said)| said)
    .collect();
    if !claims.is_empty() {
        lines.push(format!("The server says it {}.", claims.join(", ")));
    }
    lines.join("\n")
}

/// What `connection.review` answered.
#[derive(Clone, Debug, PartialEq)]
pub struct Diff {
    pub first: bool,
    pub declaration_changed: bool,
    pub changes: Vec<String>,
    pub pinned: Option<String>,
    pub now: String,
    pub instructions_pinned: Option<String>,
    pub instructions_now: Option<String>,
    pub actions: Vec<ActionDiff>,
    pub refused: Vec<String>,
    pub limits: Vec<LimitCover>,
    /// What Flottille's adapter for this server is to it: that it applies, or that this version
    /// has none; nothing for a server no adapter knows.
    pub adapter: Option<AdapterSaid>,
}

/// The review's sentence on the server's adapter, and what it changes.
#[derive(Clone, Debug, PartialEq)]
pub struct AdapterSaid {
    pub said: String,
    pub changed: Vec<String>,
}

/// A limit of the declaration, and the actions it covers and does not.
#[derive(Clone, Debug, PartialEq)]
pub struct LimitCover {
    pub argument: String,
    pub values: Vec<String>,
    pub covers: Vec<String>,
    pub not: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ActionDiff {
    pub name: String,
    /// Its name in words, for one that has some of its own among the others.
    words: Option<String>,
    /// `added`, `removed`, `changed` or `unchanged`.
    pub change: String,
    pub pinned: Option<String>,
    pub now: Option<String>,
    pub setting: Option<String>,
    /// Why no setting turns it on, while the adapter that applies keeps it off.
    pub locked: Option<String>,
    /// Whether it is off because the server does not serve what it needs (Flottille's read of the
    /// page's network), not because the adapter locks it.
    pub unserved: bool,
    /// The group the daemon gives it: `reads`, `changes`, or `final` for what cannot be undone.
    pub group: String,
    /// Whether what it does is known: one that is not is with what cannot be undone.
    pub classed: bool,
    /// All that is said of it as it was accepted, and as it is now.
    pub was: Option<does::Said>,
    pub is: Option<does::Said>,
}

impl Diff {
    pub fn of(value: &Value) -> Self {
        let words = |value: &Value| -> Vec<String> {
            value
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| {
                    v.as_str()
                        .map(str::to_owned)
                        .or_else(|| v["name"].as_str().map(str::to_owned))
                })
                .collect()
        };
        let server = |value: &Value| {
            value.as_object().map(|_| {
                format!(
                    "{} {}",
                    value["name"].as_str().unwrap_or_default(),
                    value["version"].as_str().unwrap_or_default()
                )
                .trim()
                .to_owned()
            })
        };
        let text = |value: &Value| value.as_str().map(str::to_owned);
        let names: Vec<&str> = value["actions"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|action| action["name"].as_str())
            .collect();
        Self {
            first: value["first"] == true,
            declaration_changed: value["declaration_changed"] == true,
            changes: words(&value["changes"]),
            pinned: server(&value["server"]["pinned"]),
            now: server(&value["server"]["now"]).unwrap_or_default(),
            instructions_pinned: text(&value["instructions"]["pinned"]),
            instructions_now: text(&value["instructions"]["now"]),
            actions: value["actions"]
                .as_array()
                .into_iter()
                .flatten()
                .zip(words::of_all(&names))
                .map(|(action, words)| ActionDiff {
                    words,
                    name: action["name"].as_str().unwrap_or_default().to_owned(),
                    change: action["change"].as_str().unwrap_or_default().to_owned(),
                    pinned: action["pinned"]
                        .as_object()
                        .map(|_| action_text(&action["pinned"])),
                    now: action["now"]
                        .as_object()
                        .map(|_| action_text(&action["now"])),
                    setting: text(&action["setting"]),
                    locked: text(&action["locked"]),
                    unserved: action["unserved"] == true,
                    // Another machine's older daemon classes none.
                    group: text(&action["group"]).unwrap_or_else(|| "final".into()),
                    classed: action["classed"] == true,
                    was: does::Said::of(&action["pinned"]),
                    is: does::Said::of(&action["now"]),
                })
                .collect(),
            refused: words(&value["refused"]),
            limits: value["limits"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|limit| LimitCover {
                    argument: limit["argument"].as_str().unwrap_or_default().to_owned(),
                    values: words(&limit["values"]),
                    covers: words(&limit["covers"]),
                    not: words(&limit["not"]),
                })
                .collect(),
            adapter: value["adapter"]["said"].as_str().map(|said| AdapterSaid {
                said: said.to_owned(),
                changed: words(&value["adapter"]["changed"]),
            }),
        }
    }
}

/// What a write was, for the toast its answer says.
#[derive(Clone, Debug, PartialEq)]
pub enum Writing {
    Added(String),
    Edited(String),
    Switched(String, bool),
    Removed(String),
}

/// The key of the toast of a sign-in to `name`, for itself or on another machine: what says that it
/// goes on becomes what says how it ended.
fn sign_in_key(name: &str, machine: Option<&str>) -> String {
    format!("sign-in-{name}-{}", machine.unwrap_or_default())
}

/// What says that a sign-in goes on, in the browser, whatever page is shown here meanwhile.
fn signing_in(name: &str, machine: Option<&str>) -> Toast {
    let said = match machine {
        Some(machine) => say!("connections.signing_in_on", name = name, machine = machine),
        None => say!("connections.signing_in", name = name),
    };
    Toast::running(said)
        .detail(say!("connections.signing_in_where"))
        .keyed(sign_in_key(name, machine))
}

/// Whether the window opens `url` to sign in: the daemon gives an `https` address, or an `http`
/// one on this machine, and the system's handler is never handed anything else (a `file:` path, a
/// program's own scheme), whatever the answer says.
pub fn sign_in_address(url: &str) -> Result<(), &'static str> {
    if url.trim().is_empty() {
        return Err("there is no address to open");
    }
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("the address is not one a browser is sent to");
    }
    let lower = url.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("https://") {
        return match rest.starts_with(['/', '?', '#']) {
            true => Err("the address names no host"),
            false => Ok(()),
        };
    }
    if let Some(rest) = lower.strip_prefix("http://") {
        let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
        // A name before an `@` is not the host: `http://127.0.0.1@elsewhere/` goes elsewhere.
        let host = match authority.strip_prefix('[') {
            Some(inside) => inside.split(']').next().unwrap_or_default(),
            None => authority.split(':').next().unwrap_or_default(),
        };
        let loopback = !authority.contains('@')
            && (host == "localhost"
                || host
                    .parse::<std::net::IpAddr>()
                    .is_ok_and(|address| address.is_loopback()));
        return match loopback {
            true => Ok(()),
            false => Err("a plain http address is only opened on this machine"),
        };
    }
    Err("only an https address is opened")
}

/// What to do with the daemon's answer to a request of the section.
#[derive(Clone, Debug, PartialEq)]
pub enum Then {
    /// `connection.list`, the read `asked`.
    Listed {
        asked: u64,
    },
    Written(For<Writing>),
    /// `connection.review` of `name`.
    Reviewed {
        name: String,
    },
    /// `connection.accept` of `name`.
    Accepted {
        name: String,
    },
    /// `connection.login` of `name`: the address to open in the browser.
    SignIn {
        name: String,
    },
    /// `remote.machines`, for the sharing dialog.
    ShareMachines,
    /// `connection.share` of `name` with `machine`.
    Shared {
        name: String,
        machine: String,
        asked: For,
    },
    /// The sign-in of `name` on `machine` begun there: the address to open in the browser.
    SignInOpened {
        name: String,
        machine: String,
    },
    /// How the sign-in of `name` on `machine` ended.
    SignedInOn {
        name: String,
        machine: String,
    },
}

/// How the server is reached.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reach {
    Command,
    Url,
}

/// The fields of the form dialog.
#[derive(Clone)]
pub struct FormFields {
    pub name: Entity<InputState>,
    pub about: Entity<InputState>,
    pub command: Entity<InputState>,
    pub url: Entity<InputState>,
    /// The OAuth client id, for a URL.
    pub client_id: Entity<InputState>,
    /// How long each of its browsers is kept with no call, in minutes, for a program.
    pub idle_minutes: Entity<InputState>,
    /// The choice of its key, and of who may use it.
    key: FocusHandle,
    who: FocusHandle,
}

/// The fields of the form that only someone who knows the server fills.
struct FormMore {
    variables: Field,
    secrets: Field,
    limits: Field,
    client_id: Field,
    idle_minutes: Field,
}

/// A variable of the form (a header, for a URL): its name typed, its entry picked.
struct Variable {
    key: String,
    name: Entity<InputState>,
    entry: Option<String>,
}

/// A secret of a URL's requests in the form: where it goes, its name and prefix typed, its entry
/// picked.
struct SecretLine {
    key: String,
    /// One of `PLACES`' words.
    place: &'static str,
    name: Entity<InputState>,
    /// Typed as it is: `Bearer ` ends with a space.
    prefix: Entity<InputState>,
    entry: Option<String>,
}

/// A limit of the form: an argument and the values it may take, separated by commas.
struct Limit {
    key: String,
    argument: Entity<InputState>,
    values: Entity<InputState>,
}

/// The review open, or the last one while it fades out.
struct Review {
    name: String,
    answer: Option<Result<Diff, String>>,
    /// What each action will be, by its name.
    settings: BTreeMap<String, String>,
    instructions_open: bool,
    accepting: bool,
    error: Option<SharedString>,
    /// The field that filters the actions, made with the first frame of the dialog.
    search: Option<Entity<InputState>>,
    /// The actions whose row is unfolded, whichever group they are in.
    opened: HashSet<String>,
    /// What the text typed found among the actions, made once for each text.
    found: Found,
    /// The rows folded by a click, with when: their body is still drawn while they fold away.
    folding: HashMap<String, Instant>,
    /// What the page of the settings draws of it (`does.rs`).
    does: does::State,
}

/// Which actions a query finds, by their place in the review: matching them is the costly part of
/// a frame, so it is done when the text changes and not on each frame.
#[derive(Default)]
struct Found {
    query: Option<String>,
    hits: Vec<bool>,
    /// How many times an action was matched against a query.
    matched: usize,
}

impl Found {
    /// Matches the actions with `query` unless it is the text they were matched with already.
    fn of(&mut self, diff: &Diff, query: &str) {
        if self.query.as_deref() == Some(query) && self.hits.len() == diff.actions.len() {
            return;
        }
        // No word typed is every action, with nothing to match.
        self.hits = match query.split_whitespace().next() {
            None => vec![true; diff.actions.len()],
            Some(_) => diff
                .actions
                .iter()
                .map(|action| {
                    self.matched += 1;
                    let text = action.now.as_deref().or(action.pinned.as_deref());
                    fuzzy::find(query, &action.name, text.unwrap_or_default()).is_some()
                })
                .collect(),
        };
        self.query = Some(query.to_owned());
    }
}

impl Review {
    /// Whether the query finds the action at `at`.
    fn found(&self, at: usize) -> bool {
        self.found.hits.get(at).copied().unwrap_or(true)
    }

    /// What the action will be: what was chosen, else what the daemon proposes.
    fn setting_of(&self, name: &str) -> &str {
        self.settings.get(name).map_or("judged", String::as_str)
    }
}

/// The entries a line of the form may be given and the options of the select that picks among
/// them: "Pick an entry" first, then each entry with what it is for. An entry the declaration
/// names that is no longer offered still says itself. `chosen` is the option's index.
fn entry_options(
    offered: &[VaultEntry],
    own: Option<&String>,
) -> (Vec<String>, Vec<SelectOption>, usize) {
    let mut entries: Vec<String> = offered.iter().map(|e| e.name.clone()).collect();
    if let Some(own) = own
        && !entries.contains(own)
    {
        entries.push(own.clone());
    }
    let mut options = vec![SelectOption::new("none", "Pick an entry")];
    options.extend(entries.iter().map(|name| {
        let line = offered
            .iter()
            .find(|e| &e.name == name)
            .and_then(|e| e.description.clone())
            .unwrap_or_default();
        SelectOption::new(
            SharedString::from(name.clone()),
            SharedString::from(name.clone()),
        )
        .line(SharedString::from(line))
    }));
    let chosen = own
        .and_then(|own| entries.iter().position(|e| e == own))
        .map_or(0, |at| at + 1);
    (entries, options, chosen)
}

pub struct ConnectionsSection {
    shell: crate::commands::ShellOf,
    /// The window's host of dialogs: the form and the review open through it, over any page.
    modals: Entity<Modals>,
    vault: Entity<VaultSection>,
    listed: Option<Vec<Server>>,
    rows: Listing<Server>,
    /// Each row's menu, and what its entries follow: whether the server was on, whether it is a
    /// URL and an `https://` one, and the machine its copy is on.
    menus: HashMap<String, (MenuMade, Entity<Menu>)>,
    problem: Option<SharedString>,
    asked: u64,
    listed_at: u64,
    form: Opened<Option<String>>,
    /// The servers saved and not read again, on which Edit waits.
    unread: Unread,
    fields: Option<FormFields>,
    reach: Reach,
    variables: Vec<Variable>,
    /// The rows of the form's lists as drawn: brought up to date as the form draws, the section
    /// read, never updated (#2019).
    variable_rows: RefCell<Listing<String>>,
    secrets: Vec<SecretLine>,
    secret_rows: RefCell<Listing<String>>,
    limits: Vec<Limit>,
    limit_rows: RefCell<Listing<String>>,
    /// The projects it was declared to leave out, and those the user chose since that may use it:
    /// every project when they chose none of them.
    except: Vec<String>,
    who: Option<Vec<String>>,
    /// The entries there were as a new key was asked for: the one that comes is its key.
    new_key: Option<BTreeSet<String>>,
    /// The name of the variable of a program's one key, still drawn while its field folds away.
    key_variable: RefCell<Option<Entity<InputState>>>,
    made: u64,
    form_error: Option<SharedString>,
    /// Why the URL of the connection edited is not reached: under its field, left empty, until
    /// the user types one.
    url_fault: Option<SharedString>,
    /// The review open or closing. Shared with its dialog, which draws it from the section read
    /// and brings what it draws up to date in it (its rows, what the search finds), never
    /// updating the section (#2019).
    review: Option<Rc<RefCell<Review>>>,
    review_open: bool,
    /// The review was opened by the user's Accept of an agent's request (#1031): closed without
    /// being accepted, it says the connection still waits.
    review_after_request: bool,
    confirming: Option<String>,
    /// The servers whose sign-in waits for the browser.
    signing: std::collections::HashSet<String>,
    /// The server the confirmation names, kept while it fades away.
    asked_name: String,
    /// The agent's request the form answers, when it was opened from its dialog's Edit.
    request: Option<u64>,
    /// The dialog that shares a connection.
    sharing: Opened,
    /// Its name, kept while the dialog fades away.
    shared_name: String,
    /// The runners online the dialog offers, once read.
    share_machines: Option<Result<Vec<String>, String>>,
    share_rows: RefCell<Listing<String>>,
    /// Whether the vault entries the connection names go with it.
    share_entries: bool,
    /// The connections this window shared, by name: the machine and the copy's state there.
    elsewhere: HashMap<String, (String, Elsewhere)>,
    /// The servers being turned on or off in the page of the settings: what each will be.
    switching: HashMap<String, bool>,
    /// The servers whose reason for not answering is unfolded.
    explained: HashSet<String>,
    /// Whether what only someone who knows the server fills is unfolded in its form.
    form_details: bool,
    /// The page of the settings follows this section, whichever subject it shows.
    pub(crate) followed: Option<Subscription>,
    /// The switch of the page is the registry's.
    registry: Option<Subscription>,
    _subscriptions: Vec<Subscription>,
}

type MenuMade = (bool, bool, bool, bool, Option<String>);

impl ConnectionsSection {
    pub fn new(
        shell: crate::commands::ShellOf,
        vault: Entity<VaultSection>,
        modals: Entity<Modals>,
    ) -> Self {
        let unread = Unread::of(&shell, "connections");
        Self {
            shell,
            modals,
            vault,
            listed: None,
            rows: Listing::default(),
            menus: HashMap::new(),
            problem: None,
            asked: 0,
            listed_at: 0,
            form: Opened::default(),
            unread,
            fields: None,
            reach: Reach::Command,
            variables: Vec::new(),
            variable_rows: RefCell::default(),
            secrets: Vec::new(),
            secret_rows: RefCell::default(),
            limits: Vec::new(),
            limit_rows: RefCell::default(),
            except: Vec::new(),
            who: None,
            new_key: None,
            key_variable: RefCell::default(),
            made: 0,
            form_error: None,
            url_fault: None,
            review: None,
            review_open: false,
            review_after_request: false,
            confirming: None,
            signing: Default::default(),
            asked_name: String::new(),
            request: None,
            sharing: Opened::default(),
            shared_name: String::new(),
            share_machines: None,
            share_rows: RefCell::default(),
            share_entries: false,
            elsewhere: HashMap::new(),
            switching: HashMap::new(),
            explained: HashSet::new(),
            form_details: false,
            followed: None,
            registry: None,
            _subscriptions: Vec::new(),
        }
    }

    pub fn is_sharing(&self) -> bool {
        self.sharing.is_open()
    }

    /// The runners the sharing dialog offers, once read.
    pub fn share_machines(&self) -> Option<&Result<Vec<String>, String>> {
        self.share_machines.as_ref()
    }

    /// Opens the dialog that shares `name` with another machine, and reads which runners are
    /// online.
    pub fn share_with(&mut self, name: &str, cx: &mut Context<Self>) {
        self.sharing.open(());
        self.shared_name = name.to_owned();
        self.share_machines = None;
        self.share_entries = false;
        self.ask("remote.machines", json!({}), Then::ShareMachines, cx);
        self.modals
            .update(cx, |modals, cx| modals.open(SHARE_MODAL, cx));
        cx.notify();
    }

    fn close_share(&mut self, cx: &mut Context<Self>) {
        self.sharing.close();
        cx.notify();
    }

    /// The vault entries the server `name` names, in the order of its declaration.
    fn named_entries(&self, name: &str) -> Vec<String> {
        let mut named: Vec<String> = Vec::new();
        if let Some(server) = self.server(name) {
            let all = server
                .env
                .values()
                .chain(server.headers.values())
                .chain(server.secrets.iter().map(|secret| &secret.entry));
            for entry in all {
                if !named.contains(entry) {
                    named.push(entry.clone());
                }
            }
        }
        named
    }

    fn share_to(&mut self, machine: &str, cx: &mut Context<Self>) {
        if !self.sharing.is_open() || self.sharing.is_waiting() {
            return;
        }
        let name = self.shared_name.clone();
        let entries = match self.share_entries {
            true => self.named_entries(&name),
            false => Vec::new(),
        };
        let command = Command::Signed {
            machine: None,
            method: "connection.share".into(),
            params: json!({"name": name, "machine": machine, "entries": entries}),
            then: super::Then::Connections(Then::Shared {
                name: name.clone(),
                machine: machine.to_owned(),
                asked: self.sharing.ask(()),
            }),
        };
        perform_later(&self.shell, command, cx);
        cx.notify();
    }

    /// Begins the sign-in of `name`'s copy on `machine`: that machine runs it, and its redirect
    /// comes back through a tunnel to this one.
    pub fn sign_in_on(&mut self, name: &str, machine: &str, cx: &mut Context<Self>) {
        self.elsewhere
            .insert(name.to_owned(), (machine.to_owned(), Elsewhere::SigningIn));
        perform_later(
            &self.shell,
            Command::SignInOn {
                name: name.to_owned(),
                machine: machine.to_owned(),
            },
            cx,
        );
        cx.notify();
    }

    /// The dialog that shares a connection: its entries' switch, and the user's runners that are
    /// online, one row each; choosing one shares the connection with it.
    pub fn share_dialog(this: &Entity<Self>, window: &mut Window, cx: &mut App) -> Modal {
        let s = this.read(cx);
        let (title, open) = (
            format!("Share the connection {} with…", s.shared_name),
            s.sharing.is_open(),
        );
        let closed = this.downgrade();
        let modal = crate::dialogs::modal_of(SHARE_MODAL, title, open, this, cx)
            .on_close(move |_, cx| {
                closed.update(cx, |this, cx| this.close_share(cx)).ok();
            })
            .sentence(SHARE_SENTENCE);
        let s = this.read(cx);
        let names = match &s.share_machines {
            Some(Ok(names)) => names.clone(),
            _ => Vec::new(),
        };
        let now = cx.background_executor().now();
        let reduce = cx.reduce_motion();
        s.share_rows.borrow_mut().sync(
            names.into_iter().map(|name| (name.clone(), name)),
            now,
            reduce,
        );
        let drawn: Vec<_> = s
            .share_rows
            .borrow()
            .rows()
            .map(|row| (row.key.to_owned(), row.placement, row.value.clone()))
            .collect();
        let faint = palette(cx).faint;
        let mut list = ListCard::new("connection-share-machines");
        for (key, placement, machine) in drawn {
            let to = machine.clone();
            let row = ListRow::new(
                ElementId::Name(format!("connection-share-to-{machine}").into()),
                SharedString::from(machine.clone()),
            )
            .leading(icon(glyphs::MACHINES).size(px(14.)).text_color(faint))
            .line("Online")
            .on_click(window.listener_for(this, move |this, _, _, cx| this.share_to(&to, cx)));
            list = list.item(
                ElementId::Name(format!("connection-share-item-{key}").into()),
                placement,
                row,
            );
        }
        let entries = s.named_entries(&s.shared_name);
        let switch = Switch::new(
            "connection-share-entries",
            s.share_entries,
            "Share its vault entries too",
        )
        .hint(match entries.len() {
            1 => format!(
                "{}: its secret goes into the keyring of the machine you choose.",
                entries[0]
            ),
            _ => format!(
                "{}: their secrets go into the keyring of the machine you choose.",
                entries.join(", ")
            ),
        })
        .on_click(window.listener_for(this, |this, _, _, cx| {
            this.share_entries = !this.share_entries;
            cx.notify();
        }));
        let none = matches!(&s.share_machines, Some(Ok(names)) if names.is_empty());
        let problem = match &s.share_machines {
            Some(Err(why)) => Some(SharedString::from(why.clone())),
            _ => None,
        };
        modal.cancel_label("Close").child(
            div()
                .flex()
                .flex_col()
                .child(presence(
                    "connection-share-entries-block",
                    !entries.is_empty(),
                    div().pb(space::MD).child(switch),
                ))
                .child(presence(
                    "connection-share-list-block",
                    !s.share_rows.borrow().is_empty(),
                    list,
                ))
                .child(
                    presence(
                        "connection-share-none-block",
                        none,
                        EmptyLine::new("connection-share-none", glyphs::MACHINES, NO_RUNNER),
                    )
                    .space(space::MD),
                )
                .child(problem_line(
                    "connection-share-problem",
                    problem,
                    space::MD,
                    cx,
                )),
        )
    }

    /// The servers as last listed; `None` until the daemon has said.
    /// What the section says of `name`'s copy on another machine.
    pub fn elsewhere_said(&self, name: &str) -> Option<String> {
        self.elsewhere
            .get(name)
            .map(|(machine, state)| state.said(machine))
    }

    pub fn servers(&self) -> Option<&[Server]> {
        self.listed.as_deref()
    }

    pub fn form_fields(&self) -> Option<FormFields> {
        self.fields.clone()
    }

    /// The name field of the variable at `at` of the form.
    pub fn variable_field(&self, at: usize) -> Option<Entity<InputState>> {
        self.variables.get(at).map(|v| v.name.clone())
    }

    /// The name and prefix fields of the secret's line at `at` of the form.
    pub fn secret_fields(&self, at: usize) -> Option<(Entity<InputState>, Entity<InputState>)> {
        self.secrets
            .get(at)
            .map(|line| (line.name.clone(), line.prefix.clone()))
    }

    /// The argument and values fields of the limit at `at` of the form.
    pub fn limit_fields(&self, at: usize) -> Option<(Entity<InputState>, Entity<InputState>)> {
        self.limits
            .get(at)
            .map(|l| (l.argument.clone(), l.values.clone()))
    }

    /// What the form says is wrong, under its fields.
    pub fn form_error(&self) -> Option<String> {
        self.form_error.as_ref().map(ToString::to_string)
    }

    /// The review's search field, once the dialog has drawn it.
    pub fn review_search(&self) -> Option<Entity<InputState>> {
        self.review_ref().and_then(|review| review.search.clone())
    }

    /// The review, read.
    fn review_ref(&self) -> Option<Ref<'_, Review>> {
        self.review.as_ref().map(|review| review.borrow())
    }

    /// The review, to change it.
    fn review_mut(&self) -> Option<RefMut<'_, Review>> {
        self.review.as_ref().map(|review| review.borrow_mut())
    }

    /// How many times an action was matched with what is typed in the review's search: once per
    /// action when the text changes, never on a frame that draws the same text again.
    pub fn review_matches(&self) -> usize {
        self.review_ref().map_or(0, |r| r.found.matched)
    }

    fn ask(&self, method: &str, params: Value, then: Then, cx: &mut Context<Self>) {
        let command = Command::Ask {
            method: method.into(),
            params,
            then: super::Then::Connections(then),
        };
        perform_later(&self.shell, command, cx);
    }

    /// Asks the daemon for the list.
    pub fn read(&mut self, cx: &mut Context<Self>) {
        self.asked = next_read();
        self.ask(
            "connection.list",
            json!({}),
            Then::Listed { asked: self.asked },
            cx,
        );
    }

    /// What the daemon answered to something the section asked.
    pub fn answered(
        &mut self,
        then: Then,
        answer: Result<Value, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match then {
            Then::Listed { asked } => {
                if asked < self.listed_at {
                    return;
                }
                self.listed_at = asked;
                match answer {
                    Ok(listed) => {
                        let list: Vec<Server> = listed["connections"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .map(Server::of)
                            .collect();
                        self.problem = listed["error"]
                            .as_str()
                            .map(|e| SharedString::from(e.to_owned()));
                        if self.listed.as_ref() != Some(&list) {
                            self.listed = Some(list);
                        }
                        if let Some([name, _]) = self.unread.read(asked, cx) {
                            self.edit(&name, window, cx);
                        }
                    }
                    Err(why) => self.problem = Some(why.into()),
                }
            }
            Then::Written(asked) => self.written(asked, answer, cx),
            Then::Reviewed { name } => {
                if let Some(mut review) = self.review_mut().filter(|r| r.name == name) {
                    let answer = answer.map(|diff| Diff::of(&diff));
                    if let Ok(diff) = &answer {
                        review.settings = diff
                            .actions
                            .iter()
                            .filter(|a| a.change != "removed")
                            .map(|a| {
                                let setting = a.setting.clone().unwrap_or_else(|| "judged".into());
                                (a.name.clone(), setting)
                            })
                            .collect();
                        let settings = review.settings.clone();
                        review.does.read(diff, &settings);
                    }
                    review.answer = Some(answer);
                    review.found.query = None;
                }
            }
            Then::ShareMachines => {
                if self.sharing.is_open() {
                    self.share_machines = Some(answer.map(|listed| {
                        listed["machines"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter(|machine| machine["state"] == "online")
                            // A connection is shared with a runner: another would refuse it.
                            .filter(|machine| machine["role"] == "runner")
                            .filter_map(|machine| machine["name"].as_str().map(str::to_owned))
                            .collect()
                    }));
                }
            }
            Then::Shared {
                name,
                machine,
                asked,
            } => {
                self.sharing.answered(&asked, true);
                match answer {
                    Ok(_) => {
                        self.elsewhere
                            .insert(name.clone(), (machine.clone(), Elsewhere::SignedOut));
                        let this = cx.entity().downgrade();
                        let (to_sign, on) = (name.clone(), machine.clone());
                        // Clicked once another machine is in front: still this section's, which
                        // asks its own machine.
                        toast(
                            Toast::success(format!("Connection {name} shared with {machine}"))
                                .detail(format!("It signs in on {machine} for itself."))
                                .action(format!("Sign in on {machine}"), move |_, cx| {
                                    this.update(cx, |this, cx| this.sign_in_on(&to_sign, &on, cx))
                                        .ok();
                                }),
                            cx,
                        );
                    }
                    Err(why) => toast(
                        Toast::failure(format!("Connection {name} was not shared")).detail(why),
                        cx,
                    ),
                }
            }
            Then::SignInOpened { name, machine } => match answer {
                Ok(begun) => {
                    let url = begun["url"].as_str().unwrap_or_default().to_owned();
                    match sign_in_address(&url) {
                        Ok(()) => {
                            let shell = self.shell.clone();
                            cx.defer(move |cx| {
                                shell.update(cx, |shell, _| shell.open_link(&url)).ok();
                            });
                            toast(signing_in(&name, Some(&machine)), cx);
                        }
                        // The tunnel ends with the sign-in, which nobody can finish now.
                        Err(why) => {
                            self.elsewhere
                                .insert(name.clone(), (machine.clone(), Elsewhere::SignedOut));
                            toast(
                                Toast::failure(format!("{name} was not signed in on {machine}"))
                                    .detail(why),
                                cx,
                            );
                        }
                    }
                }
                Err(why) => {
                    self.elsewhere
                        .insert(name.clone(), (machine.clone(), Elsewhere::SignedOut));
                    toast(
                        Toast::failure(format!("{name} was not signed in on {machine}"))
                            .detail(why),
                        cx,
                    );
                }
            },
            Then::SignedInOn { name, machine } => {
                let (state, said) = match answer {
                    Ok(_) => (
                        Elsewhere::SignedIn,
                        Toast::success(format!("Signed in to {name} on {machine}"))
                            .detail(format!("{machine} reaches its server with your account.")),
                    ),
                    Err(why) => (
                        Elsewhere::SignedOut,
                        Toast::failure(format!("{name} was not signed in on {machine}"))
                            .detail(why),
                    ),
                };
                let said = said.keyed(sign_in_key(&name, Some(&machine)));
                self.elsewhere.insert(name, (machine, state));
                toast(said, cx);
            }
            Then::SignIn { name } => match answer {
                Ok(begun) => {
                    let url = begun["url"].as_str().unwrap_or_default().to_owned();
                    match sign_in_address(&url) {
                        Ok(()) => {
                            // The answer comes while the shell is busy giving it: it opens after.
                            let shell = self.shell.clone();
                            cx.defer(move |cx| {
                                shell.update(cx, |shell, _| shell.open_link(&url)).ok();
                            });
                            toast(signing_in(&name, None), cx);
                        }
                        Err(why) => {
                            self.signing.remove(&name);
                            toast(
                                Toast::failure(format!("{name} was not signed in")).detail(why),
                                cx,
                            );
                        }
                    }
                }
                Err(why) => {
                    self.signing.remove(&name);
                    toast(
                        Toast::failure(format!("{name} was not signed in")).detail(why),
                        cx,
                    );
                }
            },
            Then::Accepted { name } => {
                let Some(mut review) = self.review_mut().filter(|r| r.name == name) else {
                    return;
                };
                review.accepting = false;
                match answer {
                    Ok(_) => {
                        drop(review);
                        self.review_open = false;
                        self.review_after_request = false;
                        self.read(cx);
                    }
                    Err(why) => review.error = Some(why.into()),
                }
            }
        }
        let _ = window;
        cx.notify();
    }

    /// The daemon answered a write: the form it was asked from closes, or says why; any other
    /// answer leaves the form as it is.
    fn written(
        &mut self,
        asked: For<Writing>,
        answer: Result<Value, String>,
        cx: &mut Context<Self>,
    ) {
        let its = self.form.answered(&asked, answer.is_ok());
        let writing = asked.what;
        self.read(cx);
        if let Writing::Switched(name, _) = &writing {
            self.switching.remove(name);
        }
        if let Ok(saved) = &answer {
            match &writing {
                // What it may do is seen at once, unless nothing starts it.
                Writing::Added(name) if saved["state"] != "off" => {
                    self.open_review(name, cx);
                    if let Some(mut review) = self.review_mut() {
                        review.does.arrived = true;
                    }
                    return;
                }
                // Saved for a request, from the page of who asks: its line is not in sight.
                Writing::Edited(_) if self.request.is_some() => {}
                _ => {
                    cx.notify();
                    return;
                }
            }
        }
        match answer {
            Ok(saved) => {
                // The daemon says whether this very write gave the tool to agents (it pins what a
                // server announces as it is added, edited or turned on): the list the window
                // holds may already be the new one, so the answer is what is read.
                let given = saved["given"] == true;
                let waits = saved["state"] == "awaiting review";
                let reviewing = |toast: Toast, name: &str, cx: &mut Context<Self>| {
                    let review = cx.weak_entity();
                    let name = name.to_owned();
                    toast.action("Review", move |_, cx| {
                        review
                            .update(cx, |this, cx| this.open_review(&name, cx))
                            .ok();
                    })
                };
                let said = match &writing {
                    Writing::Added(name)
                    | Writing::Edited(name)
                    | Writing::Switched(name, true)
                        if given =>
                    {
                        let detail = match writing {
                            Writing::Added(_) => "Every action is judged.",
                            _ => "Review it to change what each action does.",
                        };
                        reviewing(
                            Toast::success(format!("Server {name} is given to agents"))
                                .detail(detail),
                            name,
                            cx,
                        )
                    }
                    Writing::Added(name) if waits => Toast::success(format!("Server {name} added")),
                    Writing::Edited(name) if waits => {
                        Toast::success(format!("Server {name} saved"))
                    }
                    Writing::Switched(name, true) if waits => {
                        Toast::success(format!("Server {name} turned on"))
                    }
                    // Its row shows it.
                    _ => {
                        cx.notify();
                        return;
                    }
                };
                // What is not given says why: its server did not start, or it announces a change
                // nobody read.
                let said = match (&writing, saved["state"].as_str(), saved["failing"].as_str()) {
                    (_, Some("awaiting review"), Some(why)) => {
                        said.detail(format!("It waits for its review: {why}"))
                    }
                    (Writing::Added(name), Some("awaiting review"), None) => reviewing(
                        said.detail("Review it to give agents its tool."),
                        name,
                        cx,
                    ),
                    (
                        Writing::Edited(name) | Writing::Switched(name, true),
                        Some("awaiting review"),
                        None,
                    ) => reviewing(
                        said.detail("Its server announces a change: review it to give agents its tool again."),
                        name,
                        cx,
                    ),
                    _ => said,
                };
                toast(said, cx);
            }
            Err(why) if its => self.form_error = Some(why.into()),
            Err(why) => match writing {
                Writing::Switched(name, _) => toast(
                    Toast::failure(format!("Server {name} was not switched")).detail(why),
                    cx,
                ),
                Writing::Removed(name) => toast(
                    Toast::failure(format!("Server {name} was not removed")).detail(why),
                    cx,
                ),
                Writing::Added(name) | Writing::Edited(name) => toast(
                    Toast::failure(format!("Server {name} was not saved")).detail(why),
                    cx,
                ),
            },
        }
        cx.notify();
    }

    /// Begins the sign-in of `name`: the daemon answers the address its browser opens.
    pub fn sign_in(&mut self, name: &str, cx: &mut Context<Self>) {
        self.signing.insert(name.to_owned());
        self.ask(
            "connection.login",
            json!({"name": name}),
            Then::SignIn {
                name: name.to_owned(),
            },
            cx,
        );
        cx.notify();
    }

    /// An event of a sign-in: how it ended, or that its tokens were lost or not kept.
    pub fn sign_in_said(
        &mut self,
        said: &str,
        name: &str,
        why: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let why = why.unwrap_or_default();
        let shown = match said {
            "signed_in" => Toast::success(format!("Signed in to {name}"))
                .detail("Its server is reached with your account from now on."),
            "sign_in_failed" => Toast::failure(format!("{name} was not signed in")).detail(why),
            "signed_out" => Toast::failure(format!("{name} is signed out"))
                .detail("Its tool left every agent; sign in again from its menu."),
            _ => Toast::failure(format!("{name}'s sign-in was not saved")).detail(why),
        };
        // The toast that said it goes on says how it ended.
        let shown = match matches!(said, "signed_in" | "sign_in_failed") {
            true => {
                self.signing.remove(name);
                shown.keyed(sign_in_key(name, None))
            }
            false => shown,
        };
        toast(shown, cx);
        self.read(cx);
        // The review that waited for it reads the server again by itself.
        if said == "signed_in" && self.review_open && self.review_ref().is_some_and(|r| {
            r.name == name
                && matches!(&r.answer, Some(Err(why)) if flottille_core::vault::asks_sign_in(why))
        }) {
            self.open_review(name, cx);
        }
        cx.notify();
    }

    fn server(&self, name: &str) -> Option<Server> {
        self.listed
            .iter()
            .flatten()
            .find(|server| server.name == name)
            .cloned()
    }

    // ── The form ─────────────────────────────────────────────────────────────────────────────

    fn fields(&mut self, window: &mut Window, cx: &mut Context<Self>) -> FormFields {
        if self.fields.is_none() {
            let examples = form::examples();
            let [name, about, command, url] = examples;
            let fields = FormFields {
                name: line_field(name, window, cx),
                about: line_field(about, window, cx),
                command: line_field(command, window, cx),
                url: line_field(url, window, cx),
                client_id: line_field("the id the server gave you", window, cx),
                idle_minutes: line_field("10", window, cx),
                key: cx.focus_handle(),
                who: cx.focus_handle(),
            };
            let vault = self.vault.clone();
            self._subscriptions
                .push(cx.observe_in(&vault, window, |this, _, window, cx| {
                    this.key_made(window, cx)
                }));
            for input in [
                &fields.name,
                &fields.about,
                &fields.command,
                &fields.url,
                &fields.client_id,
                &fields.idle_minutes,
            ] {
                self.watch(input, cx);
            }
            // The program typed decides whether the browser idle time is asked.
            self._subscriptions
                .push(cx.subscribe(&fields.command, |_, _, event, cx| {
                    if matches!(event, InputEvent::Change) {
                        cx.notify();
                    }
                }));
            self.fields = Some(fields);
        }
        self.fields.clone().expect("made above")
    }

    /// Typing clears what a refusal said, and may make the form ready.
    fn watch(&mut self, input: &Entity<InputState>, cx: &mut Context<Self>) {
        self._subscriptions
            .push(cx.subscribe(input, |this, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    this.form_error = None;
                    cx.notify();
                }
            }));
    }

    /// "New server": the dialog, empty.
    pub fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.fill(None, window, cx);
    }

    /// "Edit", or a click on its row: the dialog on its declaration.
    /// One whose save is not read again yet opens once it is: filled with what it was, it would be
    /// saved back so.
    pub fn edit(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.unread.waits(name, cx) {
            self.read(cx);
            return;
        }
        if let Some(server) = self.server(name) {
            self.fill(Some(&server), window, cx);
        }
    }

    fn fill(&mut self, server: Option<&Server>, window: &mut Window, cx: &mut Context<Self>) {
        let fields = self.fields(window, cx);
        let line = server
            .and_then(|s| s.command.as_deref())
            .map(command_line)
            .unwrap_or_default();
        for (field, value) in [
            (
                &fields.name,
                server.map(|s| s.name.clone()).unwrap_or_default(),
            ),
            (
                &fields.about,
                server.map(|s| s.about.clone()).unwrap_or_default(),
            ),
            (&fields.command, line),
            (
                &fields.url,
                server
                    .filter(|s| s.url_fault.is_none())
                    .and_then(|s| s.url.clone())
                    .unwrap_or_default(),
            ),
            (
                &fields.client_id,
                server.and_then(|s| s.client_id.clone()).unwrap_or_default(),
            ),
            (
                &fields.idle_minutes,
                server
                    .and_then(|s| s.idle_minutes)
                    .map(|minutes| minutes.to_string())
                    .unwrap_or_default(),
            ),
        ] {
            field.update(cx, |f, cx| f.set_value(value, window, cx));
        }
        self.reach = match server.is_some_and(|s| s.url.is_some()) {
            true => Reach::Url,
            false => Reach::Command,
        };
        self.variables.clear();
        self.secrets.clear();
        self.limits.clear();
        if let Some(server) = server {
            for (name, entry) in server.env.clone() {
                self.new_variable(Some((name, entry)), window, cx);
            }
            // The old header lines are header secrets with no prefix, first: the order they are
            // written back in.
            let headers = server.headers.iter().map(|(name, entry)| ServerSecret {
                place: "header".into(),
                name: name.clone(),
                prefix: String::new(),
                entry: entry.clone(),
            });
            for secret in headers.chain(server.secrets.clone()) {
                self.new_secret(Some(secret), window, cx);
            }
            for (argument, values) in server.only.clone() {
                self.new_limit(Some((argument, values.join(", "))), window, cx);
            }
        }
        // The rows the dialog opens with are there at once, at rest: a plain list plays the
        // entrance of every row on its first sync. Rows added afterwards still unfold.
        self.variable_rows = RefCell::new(Listing::default().at_rest());
        self.secret_rows = RefCell::new(Listing::default().at_rest());
        self.limit_rows = RefCell::new(Listing::default().at_rest());
        self.form.open(server.map(|s| s.name.clone()));
        self.unread.forget(cx);
        self.form_error = None;
        self.url_fault = server
            .and_then(|s| s.url_fault.clone())
            .map(SharedString::from);
        self.request = None;
        self.new_key = None;
        self.except = server.map(|s| s.except.clone()).unwrap_or_default();
        self.who = None;
        // What a server has there is seen; a new one is asked its address first.
        self.form_details = server.is_some_and(|s| {
            let named = s.env.len() + s.headers.len() + s.secrets.len() + s.only.len();
            named > 0 || s.client_id.is_some() || s.idle_minutes.is_some()
        });
        if server.is_none() {
            self.reach = Reach::Url;
        }
        self.vault.update(cx, |vault, cx| vault.read(cx));
        let focus = match server {
            Some(_) => &fields.about,
            None => &fields.name,
        }
        .read(cx)
        .focus_handle(cx);
        window.focus(&focus, cx);
        // Over whatever page is shown, above the dialogs already open.
        self.modals
            .update(cx, |modals, cx| modals.open(FORM_MODAL, cx));
        cx.notify();
    }

    /// Whether the server's form is open.
    pub fn form_is_open(&self) -> bool {
        self.form.is_open()
    }

    /// Whether a connection's review is open.
    pub fn review_is_open(&self) -> bool {
        self.review_open
    }

    /// Where the focus goes when the form is the dialog on top: its first field.
    pub fn form_focus(&self, cx: &App) -> Option<FocusHandle> {
        self.fields
            .as_ref()
            .map(|fields| fields.name.read(cx).focus_handle(cx))
    }

    /// "Edit" on the dialog of an agent's request: the form on the declaration it proposes, a new
    /// server for an add; its Save writes the user's values and answers the request `number`.
    pub fn answer_request(
        &mut self,
        number: u64,
        server: &Server,
        adding: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.fill(Some(server), window, cx);
        if adding {
            self.form.open(None);
        }
        self.request = Some(number);
        cx.notify();
    }

    fn next_key(&mut self) -> String {
        self.made += 1;
        self.made.to_string()
    }

    fn new_variable(
        &mut self,
        given: Option<(String, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = line_field("NOTES_TOKEN", window, cx);
        let (typed, entry) = match given {
            Some((typed, entry)) => (typed, Some(entry)),
            None => (String::new(), None),
        };
        name.update(cx, |f, cx| f.set_value(typed, window, cx));
        self.watch(&name, cx);
        let key = self.next_key();
        self.variables.push(Variable { key, name, entry });
        cx.notify();
    }

    fn new_secret(
        &mut self,
        given: Option<ServerSecret>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = line_field(KEY_HEADER, window, cx);
        let prefix = line_field(KEY_PREFIX, window, cx);
        let given = given.unwrap_or_else(|| ServerSecret {
            place: "header".into(),
            name: String::new(),
            prefix: String::new(),
            entry: String::new(),
        });
        let (typed, before) = (given.name.clone(), given.prefix.clone());
        name.update(cx, |f, cx| f.set_value(typed, window, cx));
        prefix.update(cx, |f, cx| f.set_value(before, window, cx));
        self.watch(&name, cx);
        self.watch(&prefix, cx);
        let place = PLACES
            .iter()
            .map(|(word, _)| *word)
            .find(|word| *word == given.place)
            .unwrap_or("header");
        let key = self.next_key();
        self.secrets.push(SecretLine {
            key,
            place,
            name,
            prefix,
            entry: Some(given.entry).filter(|entry| !entry.is_empty()),
        });
        cx.notify();
    }

    fn new_limit(
        &mut self,
        given: Option<(String, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let argument = line_field("app", window, cx);
        let values = line_field("gedit, Files", window, cx);
        let (a, v) = given.unwrap_or_default();
        argument.update(cx, |f, cx| f.set_value(a, window, cx));
        values.update(cx, |f, cx| f.set_value(v, window, cx));
        self.watch(&argument, cx);
        self.watch(&values, cx);
        let key = self.next_key();
        self.limits.push(Limit {
            key,
            argument,
            values,
        });
        cx.notify();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.form.close();
        self.form_error = None;
        cx.notify();
    }

    /// Saves the dialog: a new server, or the one edited.
    pub fn save(&mut self, cx: &mut Context<Self>) {
        let Some(original) = self.form.on().cloned() else {
            return;
        };
        if self.form.is_waiting() {
            return;
        }
        match self.declaration(original.as_deref(), cx) {
            Ok((mut params, writing)) => {
                if let Some(number) = self.request {
                    params["request"] = json!(number);
                }
                let method = match original {
                    Some(_) => "connection.edit",
                    None => "connection.add",
                };
                let asked = self.form.ask(writing);
                if let Writing::Edited(name) = &asked.what {
                    self.unread.saving(name, name, &asked, cx);
                }
                self.form_error = None;
                self.ask(method, params, Then::Written(asked), cx);
            }
            Err(why) => self.form_error = Some(why.into()),
        }
        cx.notify();
    }

    /// The declaration the dialog says, or why it cannot be sent.
    fn declaration(
        &self,
        original: Option<&str>,
        cx: &Context<Self>,
    ) -> Result<(Value, Writing), String> {
        let fields = self.fields.as_ref().ok_or("no form")?;
        let value = |field: &Entity<InputState>| field.read(cx).value().trim().to_owned();
        let name = original.map_or_else(|| value(&fields.name), str::to_owned);
        let about = value(&fields.about);
        if name.is_empty() || about.is_empty() {
            return Err("A server needs a name and a sentence on what it is for.".into());
        }
        let mut only = Map::new();
        for limit in &self.limits {
            let argument = value(&limit.argument);
            let values: Vec<String> = value(&limit.values)
                .split(',')
                .map(|v| v.trim().to_owned())
                .filter(|v| !v.is_empty())
                .collect();
            match (argument.is_empty(), values.is_empty()) {
                (true, true) => {}
                (false, false) => {
                    only.insert(argument, json!(values));
                }
                _ => return Err("A limit needs an argument and the values it may take.".into()),
            }
        }
        let editing = original.is_some();
        // In an edit, an empty table removes what was there: the link drops a `null`, so `{}` is
        // what says "none".
        let mut params = json!({"name": name, "about": about});
        match self.reach {
            Reach::Command => {
                let line = value(&fields.command);
                if line.is_empty() {
                    return Err("Say the command that starts the server.".into());
                }
                let words = flottille_core::command::split_line(&line)?;
                let mut entries = Map::new();
                for variable in &self.variables {
                    let typed = value(&variable.name);
                    match (&variable.entry, typed.is_empty()) {
                        (None, true) => {}
                        (Some(entry), false) => {
                            entries.insert(typed, json!({"vault": entry}));
                        }
                        (None, false) => {
                            return Err(format!("Pick the vault entry {typed} is given."));
                        }
                        (Some(_), true) => {
                            return Err("Name each variable its entry is given as.".into());
                        }
                    }
                }
                params["command"] = json!(words);
                params["env"] = Value::Object(entries);
                let idle = value(&fields.idle_minutes);
                if !idle.is_empty() && drives_a_browser(&line) {
                    let minutes = idle
                        .parse::<u64>()
                        .ok()
                        .filter(|minutes| (1..=120).contains(minutes))
                        .ok_or("The browser idle time is a number of minutes, 1 to 120.")?;
                    params["idle_minutes"] = json!(minutes);
                } else if editing {
                    // An empty time in an edit gives the default back, as does a program that
                    // drives no browser that idles.
                    params["idle_minutes"] = json!("");
                }
                if editing {
                    params["headers"] = json!({});
                    params["secrets"] = json!([]);
                    // Only a URL signs in with OAuth: an empty id takes a saved one away.
                    params["client_id"] = json!("");
                }
            }
            Reach::Url => {
                let url = value(&fields.url);
                if url.is_empty() {
                    return Err("Say the URL of the server.".into());
                }
                params["url"] = json!(url);
                // Both are always sent: an edit that gave `headers` alone would leave `secrets`
                // as they were, and one that gave `secrets` alone would drop the header lines.
                let (headers, secrets) = self.secret_lines(cx)?;
                params["headers"] = Value::Object(headers);
                params["secrets"] = json!(secrets);
                if editing {
                    params["env"] = json!({});
                }
                let client_id = value(&fields.client_id);
                if client_id.chars().any(char::is_control) {
                    return Err("A client id is one line, with no control character.".into());
                }
                // An empty id in an edit takes the saved one away.
                if editing || !client_id.is_empty() {
                    params["client_id"] = json!(client_id);
                }
            }
        }
        params["only"] = Value::Object(only);
        self.left_out(editing, &mut params, cx);
        if !editing {
            for key in ["env", "headers", "only"] {
                if params[key].as_object().is_some_and(Map::is_empty) {
                    params.as_object_mut().unwrap().remove(key);
                }
            }
            if params["secrets"].as_array().is_some_and(Vec::is_empty) {
                params.as_object_mut().unwrap().remove("secrets");
            }
        }
        let writing = match original {
            Some(_) => Writing::Edited(name),
            None => Writing::Added(name),
        };
        Ok((params, writing))
    }

    /// The lines of a URL's secrets as the daemon takes them: the header lines with no prefix as
    /// the old `headers` always were, the others as `secrets`, each in the order of the form.
    fn secret_lines(&self, cx: &Context<Self>) -> Result<(Map<String, Value>, Vec<Value>), String> {
        let mut headers = Map::new();
        let mut others = Vec::new();
        for line in &self.secrets {
            let name = line.name.read(cx).value().trim().to_owned();
            // As typed: a prefix such as `Bearer ` ends with the space.
            let prefix = line.prefix.read(cx).value().to_string();
            let Some(entry) = &line.entry else {
                if name.is_empty() && prefix.is_empty() {
                    continue;
                }
                return Err(format!(
                    "Pick the vault entry {} is read from.",
                    if name.is_empty() {
                        "each secret"
                    } else {
                        &name
                    }
                ));
            };
            if name.is_empty() && line.place != "basic" {
                return Err("Name each secret's header, query parameter or cookie.".into());
            }
            if line.place == "header" && prefix.is_empty() {
                if headers
                    .insert(name.clone(), json!({"vault": entry}))
                    .is_some()
                {
                    return Err(format!("The header {name} is given twice."));
                }
                continue;
            }
            let mut secret = json!({"in": line.place});
            if !name.is_empty() {
                secret["name"] = json!(name);
            }
            if !prefix.is_empty() {
                secret["prefix"] = json!(prefix);
            }
            secret["entry"] = json!(entry);
            others.push(secret);
        }
        Ok((headers, others))
    }

    // ── A row's gestures ─────────────────────────────────────────────────────────────────────

    fn switch(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(server) = self.server(name) else {
            return;
        };
        let on = !server.enabled;
        self.switching.insert(name.to_owned(), on);
        cx.notify();
        self.ask(
            "connection.edit",
            json!({"name": name, "enabled": on}),
            Then::Written(For::no_form(Writing::Switched(name.to_owned(), on))),
            cx,
        );
    }

    /// Asks to remove, in a confirmation; called again from it, removes.
    pub fn remove(&mut self, name: &str, cx: &mut Context<Self>) {
        if self.confirming.as_deref() != Some(name) {
            self.confirming = Some(name.to_owned());
            self.asked_name = name.to_owned();
            cx.notify();
            return;
        }
        self.confirming = None;
        self.ask(
            "connection.remove",
            json!({"name": name}),
            Then::Written(For::no_form(Writing::Removed(name.to_owned()))),
            cx,
        );
        cx.notify();
    }

    /// Opens the review of `name`: the daemon starts its server and says what it announces.
    pub fn open_review(&mut self, name: &str, cx: &mut Context<Self>) {
        self.review_after_request = false;
        self.review = Some(Rc::new(RefCell::new(Review {
            name: name.to_owned(),
            answer: None,
            settings: BTreeMap::new(),
            instructions_open: false,
            accepting: false,
            error: None,
            search: None,
            opened: HashSet::new(),
            found: Found::default(),
            folding: HashMap::new(),
            does: does::State::default(),
        })));
        self.review_open = true;
        self.modals
            .update(cx, |modals, cx| modals.open(REVIEW_MODAL, cx));
        // The entry a refused header names is listed by the time its dialog is asked for.
        self.vault.update(cx, |vault, cx| vault.read(cx));
        self.ask(
            "connection.review",
            json!({"name": name}),
            Then::Reviewed {
                name: name.to_owned(),
            },
            cx,
        );
        cx.notify();
    }

    /// The review the user's Accept of an agent's request leads into: closed without an Accept,
    /// the connection still waits, and a toast says so with a way back.
    pub fn open_review_after_request(&mut self, name: &str, cx: &mut Context<Self>) {
        self.open_review(name, cx);
        self.review_after_request = true;
    }

    /// The user closed the review without accepting it.
    fn review_left(&mut self, cx: &mut Context<Self>) {
        self.review_open = false;
        if std::mem::take(&mut self.review_after_request)
            && let Some(name) = self.review_ref().map(|review| review.name.clone())
        {
            let section = cx.weak_entity();
            let again = name.clone();
            let said = Toast::success(format!("The server {name} still waits for your review"))
                .detail("Agents get none of its new actions until you review it.")
                .action("Review", move |_, cx| {
                    section
                        .update(cx, |this, cx| this.open_review_after_request(&again, cx))
                        .ok();
                });
            toast(said, cx);
        }
        cx.notify();
    }

    /// "Edit entry": the review closes, and the vault's dialog opens on the entry, its secret to
    /// type again. The review is opened again from the row once it is replaced.
    fn edit_entry(&mut self, entry: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.review_open = false;
        self.review_after_request = false;
        let entry = entry.to_owned();
        self.vault
            .update(cx, |vault, cx| vault.replace(&entry, window, cx));
        cx.notify();
    }

    fn accept(&mut self, cx: &mut Context<Self>) {
        let Some(mut review) = self.review_mut().filter(|r| !r.accepting) else {
            return;
        };
        review.accepting = true;
        review.error = None;
        let (name, settings) = (review.name.clone(), review.settings.clone());
        self.ask(
            "connection.accept",
            json!({"name": name, "actions": settings}),
            Then::Accepted { name: name.clone() },
            cx,
        );
        cx.notify();
    }

    fn menu(&mut self, server: &Server, cx: &mut Context<Self>) -> Entity<Menu> {
        let url = server.url.is_some();
        // Only an `https://` connection goes to another machine: the others are this one's own.
        let remote = server
            .url
            .as_deref()
            .is_some_and(|url| url.to_ascii_lowercase().starts_with("https://"));
        let elsewhere = self
            .elsewhere
            .get(&server.name)
            .map(|(machine, _)| machine.clone());
        let from_all = server.from_all;
        let made = (server.enabled, url, remote, from_all, elsewhere.clone());
        if let Some((was, menu)) = self.menus.get(&server.name)
            && *was == made
        {
            return menu.clone();
        }
        let this = cx.entity().downgrade();
        let name = server.name.clone();
        let id = ElementId::Name(format!("connection-more-{name}").into());
        let menu = cx.new(|cx| {
            let (edit, review, remove) = (this.clone(), this.clone(), this.clone());
            let (to_edit, to_review, to_remove) = (name.clone(), name.clone(), name.clone());
            let menu = Menu::new(id, "More", cx)
                .entry(
                    format!("edit-connection-{name}"),
                    say!("common.change"),
                    Some(glyphs::SLIDERS),
                    move |window, cx| {
                        edit.update(cx, |this, cx| this.edit(&to_edit, window, cx))
                            .ok();
                    },
                )
                .entry(
                    format!("review-connection-{name}"),
                    say!("settings.subjects.connections.may_do"),
                    Some(glyphs::SHOW),
                    move |_, cx| {
                        review
                            .update(cx, |this, cx| this.open_review(&to_review, cx))
                            .ok();
                    },
                );
            // Signing in is a URL's: a program reaches no account of the user's.
            let menu = match url {
                true => {
                    let (sign, to_sign) = (this.clone(), name.clone());
                    menu.entry(
                        format!("sign-in-connection-{name}"),
                        "Sign in",
                        Some(glyphs::LOCK),
                        move |_, cx| {
                            sign.update(cx, |this, cx| this.sign_in(&to_sign, cx)).ok();
                        },
                    )
                }
                false => menu,
            };
            let menu = match remote {
                true => {
                    let (share, to_share) = (this.clone(), name.clone());
                    menu.entry(
                        format!("share-connection-{name}"),
                        say!("connections.copy_to"),
                        Some(Icon::Copy),
                        move |_, cx| {
                            share
                                .update(cx, |this, cx| this.share_with(&to_share, cx))
                                .ok();
                        },
                    )
                }
                false => menu,
            };
            // The copy this window shared: signed in from here, on its machine.
            let menu = match elsewhere {
                Some(machine) => {
                    let (sign, to_sign) = (this.clone(), name.clone());
                    menu.entry(
                        format!("sign-in-connection-{name}-on-{machine}"),
                        format!("Sign in on {machine}"),
                        Some(glyphs::MACHINES),
                        move |_, cx| {
                            sign.update(cx, |this, cx| this.sign_in_on(&to_sign, &machine, cx))
                                .ok();
                        },
                    )
                }
                None => menu,
            };
            // One of all machines alone is taken away there, not here.
            match from_all {
                true => menu,
                false => menu.danger(
                    format!("remove-connection-{name}"),
                    "Remove…",
                    move |_, cx| {
                        remove
                            .update(cx, |this, cx| this.remove(&to_remove, cx))
                            .ok();
                    },
                ),
            }
        });
        self.menus.insert(name, (made, menu.clone()));
        menu
    }

    /// What is said under a server's line: that all machines declare it, how its copy on another
    /// machine is, and what its browser's version may do.
    fn under(&self, server: &Server, cx: &App) -> gpui_kit::Div {
        let p = palette(cx);
        let name = server.name.clone();
        // The copy of it on another machine, once this window shared it: its state there unfolds
        // under the row, and its words fade from one state to the next.
        let mute = p.mute;
        let elsewhere = presence_of(
            SharedString::from(format!("connection-elsewhere-block-{name}")),
            self.elsewhere
                .get(&name)
                .map(|(machine, state)| SharedString::from(state.said(machine))),
            {
                let name = name.clone();
                move |said| {
                    changing(
                        SharedString::from(format!("connection-elsewhere-fade-{name}")),
                        said,
                        move |said| {
                            div()
                                .id(SharedString::from(format!("connection-elsewhere-{name}")))
                                .reads(said.clone())
                                .text_detail()
                                .text_color(mute)
                                .child(said)
                                .test_support()
                                .into_any_element()
                        },
                    )
                    .into_any_element()
                }
            },
        );
        // Said once, under the row: it unfolds when this machine's own declaration goes, and
        // folds away once there is one.
        let from_all = presence_of(
            SharedString::from(format!("connection-from-all-block-{name}")),
            server.from_all.then(|| SharedString::from(FROM_ALL)),
            {
                let name = name.clone();
                move |said| {
                    div()
                        .id(SharedString::from(format!("connection-from-all-{name}")))
                        .reads(said.clone())
                        .flex()
                        .pt(space::XS)
                        .child(Tag::new(
                            SharedString::from(format!("connection-from-all-tag-{name}")),
                            said,
                        ))
                        .test_support()
                        .into_any_element()
                }
            },
        );
        // What its browser's version may do, said once under the row: it unfolds when a start
        // finds it, folds away when a start no longer does.
        let browser = presence_of(
            SharedString::from(format!("connection-browser-version-block-{name}")),
            server
                .browser_warning
                .as_ref()
                .map(|said| SharedString::from(super::capitalized(said))),
            {
                let name = name.clone();
                move |said| {
                    div()
                        .id(SharedString::from(format!(
                            "connection-browser-version-{name}"
                        )))
                        .reads(said.clone())
                        .text_detail()
                        .text_color(mute)
                        .child(said)
                        .test_support()
                        .into_any_element()
                }
            },
        );
        div()
            .flex()
            .flex_col()
            .child(from_all)
            .child(elsewhere)
            .child(browser)
    }

    fn confirm(&self, cx: &mut Context<Self>) -> Confirm {
        let name = self.asked_name.clone();
        let (this, again) = (cx.entity().downgrade(), cx.entity().downgrade());
        let (question, sentence, action) = (
            say!("settings.subjects.connections.remove.question", name = name),
            say!("settings.subjects.connections.remove.sentence"),
            say!("settings.subjects.connections.remove.action"),
        );
        crate::dialogs::confirm(
            "connection-removal",
            question,
            self.confirming.is_some(),
            cx,
        )
        .sentence(sentence)
        .action(action)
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

    // ── The form dialog ──────────────────────────────────────────────────────────────────────

    /// The vault entries a server may be given: every project's, and not bound to another use.
    fn offered(&self, name: &str, cx: &App) -> Vec<VaultEntry> {
        let bound = flottille_core::vault::connection(name);
        self.vault
            .read(cx)
            .entries()
            .unwrap_or_default()
            .iter()
            .filter(|entry| entry.project.is_none())
            .filter(|entry| entry.bound.is_empty() || entry.bound.contains(&bound))
            .cloned()
            .collect()
    }

    fn variable_row(
        &self,
        section: &Entity<Self>,
        at: usize,
        variable: &Variable,
        offered: &[VaultEntry],
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        let id = format!("connection-variable-{at}");
        let (entries, options, chosen) = entry_options(offered, variable.entry.as_ref());
        let key = variable.key.clone();
        let this = section.downgrade();
        let select = Select::new(SharedString::from(format!("{id}-entry")), options, chosen)
            .on_choose(move |index, _, cx| {
                let entry = index.checked_sub(1).and_then(|i| entries.get(i).cloned());
                let key = key.clone();
                this.update(cx, |this, cx| {
                    if let Some(v) = this.variables.iter_mut().find(|v| v.key == key) {
                        v.entry = entry;
                    }
                    this.form_error = None;
                    cx.notify();
                })
                .ok();
            });
        let key = variable.key.clone();
        let remove = Button::icon(
            SharedString::from(format!("{id}-remove")),
            Icon::Close,
            "Remove this variable",
        )
        .on_click(window.listener_for(section, move |this, _, _, cx| {
            this.variables.retain(|v| v.key != key);
            cx.notify();
        }));
        div()
            .id(SharedString::from(id.clone()))
            .flex()
            .items_end()
            .gap(space::SM)
            .child(div().flex_1().min_w_0().child(Field::new(
                SharedString::from(format!("{id}-name-field")),
                "Variable",
                boxed(format!("{id}-name"), Input::new(&variable.name), cx),
            )))
            .child(div().flex_1().min_w_0().child(Field::new(
                SharedString::from(format!("{id}-entry-field")),
                "Vault entry",
                select,
            )))
            .child(remove)
            .into_any_element()
    }

    /// A secret of a URL's requests: where it goes, its name, its prefix (a header's), its entry.
    fn secret_row(
        &self,
        section: &Entity<Self>,
        at: usize,
        line: &SecretLine,
        offered: &[VaultEntry],
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        let id = format!("connection-secret-{at}");
        let this = section.downgrade();
        let key = line.key.clone();
        let place = Select::new(
            SharedString::from(format!("{id}-place")),
            PLACES
                .iter()
                .map(|(word, said)| SelectOption::new(*word, *said))
                .collect::<Vec<_>>(),
            PLACES
                .iter()
                .position(|(word, _)| *word == line.place)
                .unwrap_or(0),
        )
        .on_choose(move |index, window, cx| {
            let Some((word, _)) = PLACES.get(index) else {
                return;
            };
            let key = key.clone();
            this.update(cx, |this, cx| {
                if let Some(line) = this.secrets.iter_mut().find(|l| l.key == key) {
                    line.place = *word;
                    // What the place takes no more is not kept: the daemon would refuse it.
                    let mut gone = Vec::new();
                    if *word == "basic" {
                        gone.push(line.name.clone());
                    }
                    if *word != "header" {
                        gone.push(line.prefix.clone());
                    }
                    for field in gone {
                        field.update(cx, |f, cx| f.set_value("", window, cx));
                    }
                }
                this.form_error = None;
                cx.notify();
            })
            .ok();
        });
        let (entries, options, chosen) = entry_options(offered, line.entry.as_ref());
        let this = section.downgrade();
        let key = line.key.clone();
        let entry = Select::new(SharedString::from(format!("{id}-entry")), options, chosen)
            .on_choose(move |index, _, cx| {
                let entry = index.checked_sub(1).and_then(|i| entries.get(i).cloned());
                let key = key.clone();
                this.update(cx, |this, cx| {
                    if let Some(line) = this.secrets.iter_mut().find(|l| l.key == key) {
                        line.entry = entry;
                    }
                    this.form_error = None;
                    cx.notify();
                })
                .ok();
            });
        let key = line.key.clone();
        let remove = Button::icon(
            SharedString::from(format!("{id}-remove")),
            Icon::Close,
            "Remove this secret",
        )
        .on_click(window.listener_for(section, move |this, _, _, cx| {
            this.secrets.retain(|l| l.key != key);
            cx.notify();
        }));
        // A basic line has no name, and only a header takes a prefix: each folds away where it
        // does not apply.
        let name = div().child(Field::new(
            SharedString::from(format!("{id}-name-field")),
            "Name",
            boxed_short(format!("{id}-name"), Input::new(&line.name), cx),
        ));
        let prefix = div().w(px(260.)).child(Field::new(
            SharedString::from(format!("{id}-prefix-field")),
            "Prefix",
            boxed(format!("{id}-prefix"), Input::new(&line.prefix), cx),
        ));
        div()
            .id(SharedString::from(id.clone()))
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_end()
                    .gap(space::SM)
                    .child(div().w(px(150.)).child(Field::new(
                        SharedString::from(format!("{id}-place-field")),
                        "Place",
                        place,
                    )))
                    .child(div().flex_1().min_w_0().child(Field::new(
                        SharedString::from(format!("{id}-entry-field")),
                        "Vault entry",
                        entry,
                    )))
                    .child(remove),
            )
            .child(
                presence(format!("{id}-name-block"), line.place != "basic", name).space(space::SM),
            )
            .child(
                presence(format!("{id}-prefix-block"), line.place == "header", prefix)
                    .space(space::SM),
            )
            .into_any_element()
    }

    fn limit_row(
        &self,
        section: &Entity<Self>,
        at: usize,
        limit: &Limit,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        let id = format!("connection-limit-{at}");
        let key = limit.key.clone();
        let remove = Button::icon(
            SharedString::from(format!("{id}-remove")),
            Icon::Close,
            "Remove this limit",
        )
        .on_click(window.listener_for(section, move |this, _, _, cx| {
            this.limits.retain(|l| l.key != key);
            cx.notify();
        }));
        div()
            .id(SharedString::from(id.clone()))
            .flex()
            .items_end()
            .gap(space::SM)
            .child(div().w(px(160.)).child(Field::new(
                SharedString::from(format!("{id}-argument-field")),
                "Argument",
                boxed(format!("{id}-argument"), Input::new(&limit.argument), cx),
            )))
            .child(div().flex_1().min_w_0().child(Field::new(
                SharedString::from(format!("{id}-values-field")),
                "Allowed values",
                boxed(format!("{id}-values"), Input::new(&limit.values), cx),
            )))
            .child(remove)
            .into_any_element()
    }

    /// What only someone who knows the server fills, in both forms of a server.
    fn form_more(
        &self,
        this: &Entity<Self>,
        original: &Option<String>,
        fields: &FormFields,
        window: &Window,
        cx: &App,
    ) -> FormMore {
        let now = cx.background_executor().now();
        let reduce = cx.reduce_motion();
        let keys: Vec<(String, String)> = self
            .variables
            .iter()
            .map(|v| (v.key.clone(), v.key.clone()))
            .collect();
        self.variable_rows.borrow_mut().sync(keys, now, reduce);
        let keys: Vec<(String, String)> = self
            .secrets
            .iter()
            .map(|l| (l.key.clone(), l.key.clone()))
            .collect();
        self.secret_rows.borrow_mut().sync(keys, now, reduce);
        let keys: Vec<(String, String)> = self
            .limits
            .iter()
            .map(|l| (l.key.clone(), l.key.clone()))
            .collect();
        self.limit_rows.borrow_mut().sync(keys, now, reduce);

        let client_id = Field::new(
            "connection-client-id-field",
            "OAuth client id",
            boxed("connection-client-id", Input::new(&fields.client_id), cx),
        )
        .optional()
        .hint(
            "The id you registered with the server's authorization server, when it takes no \
             registration of its own.",
        );
        let idle_minutes = Field::new(
            "connection-idle-minutes-field",
            "Browser idle time, in minutes",
            boxed(
                "connection-idle-minutes",
                Input::new(&fields.idle_minutes),
                cx,
            ),
        )
        .optional()
        .hint(
            "How long a browser it drives is kept with no call, 1 to 120; 10 when empty. A \
             browser shown on screen is kept while it is shown.",
        );
        let offered = self.offered(original.as_deref().unwrap_or_default(), cx);
        let mut variables = div().flex().flex_col();
        for row in self
            .variable_rows
            .borrow()
            .rows()
            .map(|r| (r.key.to_owned(), r.placement))
            .collect::<Vec<_>>()
        {
            let (key, placement) = row;
            let at = self.variables.iter().position(|v| v.key == key);
            let content = match at {
                Some(at) => self.variable_row(this, at, &self.variables[at], &offered, window, cx),
                None => div().into_any_element(),
            };
            variables = variables.child(
                gpui_design_system::Item::new(
                    ElementId::Name(format!("connection-variable-item-{key}").into()),
                    placement,
                    content,
                )
                .gap(space::SM),
            );
        }
        let mut secrets = div().flex().flex_col();
        for (key, placement) in self
            .secret_rows
            .borrow()
            .rows()
            .map(|r| (r.key.to_owned(), r.placement))
            .collect::<Vec<_>>()
        {
            let at = self.secrets.iter().position(|l| l.key == key);
            let content = match at {
                Some(at) => self.secret_row(this, at, &self.secrets[at], &offered, window, cx),
                None => div().into_any_element(),
            };
            secrets = secrets.child(
                gpui_design_system::Item::new(
                    ElementId::Name(format!("connection-secret-item-{key}").into()),
                    placement,
                    content,
                )
                .gap(space::SM),
            );
        }
        let mut limits = div().flex().flex_col();
        for (key, placement) in self
            .limit_rows
            .borrow()
            .rows()
            .map(|r| (r.key.to_owned(), r.placement))
            .collect::<Vec<_>>()
        {
            let at = self.limits.iter().position(|l| l.key == key);
            let content = match at {
                Some(at) => self.limit_row(this, at, &self.limits[at], window, cx),
                None => div().into_any_element(),
            };
            limits = limits.child(
                gpui_design_system::Item::new(
                    ElementId::Name(format!("connection-limit-item-{key}").into()),
                    placement,
                    content,
                )
                .gap(space::SM),
            );
        }
        let new_variable = Button::secondary("connection-new-variable", "New variable")
            .leading(Icon::Plus)
            .on_click(window.listener_for(this, |this, _, window, cx| {
                this.new_variable(None, window, cx)
            }));
        let new_secret = Button::secondary("connection-new-secret", "New secret")
            .leading(Icon::Plus)
            .on_click(window.listener_for(this, |this, _, window, cx| {
                this.new_secret(None, window, cx)
            }));
        let new_limit = Button::secondary("connection-new-limit", "New limit")
            .leading(Icon::Plus)
            .on_click(
                window.listener_for(this, |this, _, window, cx| this.new_limit(None, window, cx)),
            );
        let variables = Field::new(
            "connection-variables-field",
            "Variables of its environment",
            div()
                .flex()
                .flex_col()
                .items_start()
                .child(div().w_full().child(variables))
                .child(div().pt(space::SM).child(new_variable)),
        )
        .hint(VARIABLES_HINT);
        let secrets = Field::new(
            "connection-secrets-field",
            "Secrets of its requests",
            div()
                .flex()
                .flex_col()
                .items_start()
                .child(div().w_full().child(secrets))
                .child(div().pt(space::SM).child(new_secret)),
        )
        .hint(SECRETS_HINT);
        let limits = Field::new(
            "connection-limits-field",
            "Limits on arguments",
            div()
                .flex()
                .flex_col()
                .items_start()
                .child(div().w_full().child(limits))
                .child(div().pt(space::SM).child(new_limit)),
        )
        .hint(LIMITS_HINT);
        FormMore {
            variables,
            secrets,
            limits,
            client_id,
            idle_minutes,
        }
    }

    /// The server's form, open or closing: the window's host draws it over the page shown.
    pub fn form_dialog(this: &Entity<Self>, window: &mut Window, cx: &mut App) -> Modal {
        form::dialog(this, window, cx)
    }

    // ── The review dialog ────────────────────────────────────────────────────────────────────

    /// The review of a connection, open or closing: the window's host draws it over the page
    /// shown.
    pub fn review_dialog(this: &Entity<Self>, window: &mut Window, cx: &mut App) -> Modal {
        does::dialog(this, window, cx)
    }
}

impl Render for ConnectionsSection {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.services(cx)
    }
}

/// Whether the command line runs Playwright MCP or agent-browser, its program or its package
/// through a runner: the browsers whose idle time a connection sets (#1765, #1865). It only
/// decides whether the field is asked; the daemon decides what applies.
fn drives_a_browser(line: &str) -> bool {
    flottille_core::command::split_line(line)
        .unwrap_or_default()
        .iter()
        .any(|word| {
            let program = word.rsplit('/').next();
            program == Some("playwright-mcp")
                || word == "@playwright/mcp"
                || word.starts_with("@playwright/mcp@")
                || program == Some("agent-browser")
                || word.starts_with("agent-browser@")
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_changed_line_is_read_removed_then_added() {
        assert_eq!(
            line_diff(
                "Search first.\nKeep notes short.",
                "Search first.\nWrite all."
            ),
            vec![
                Line::Same("Search first.".into()),
                Line::Removed("Keep notes short.".into()),
                Line::Added("Write all.".into()),
            ]
        );
        assert_eq!(
            line_diff("", "a"),
            vec![Line::Added("a".into())],
            "instructions given"
        );
        assert_eq!(line_diff("a", ""), vec![Line::Removed("a".into())]);
    }

    #[test]
    fn a_command_is_one_line_its_words_quoted_only_when_they_must_be() {
        let words = |w: &[&str]| w.iter().map(|w| w.to_string()).collect::<Vec<_>>();
        assert_eq!(command_line(&words(&["almanac", "mcp"])), "almanac mcp");
        assert_eq!(
            command_line(&words(&["notes", "--dir", "My notes"])),
            "notes --dir 'My notes'"
        );
        let line = command_line(&words(&["a b", "--x=1", "it's"]));
        assert_eq!(
            flottille_core::command::split_line(&line).unwrap(),
            words(&["a b", "--x=1", "it's"])
        );
    }

    #[test]
    fn a_row_says_its_state_once() {
        let server = |state: &str, more: Value| {
            let mut value = json!({"name": "almanac", "about": "a", "command": ["a"],
                "state": state, "actions": [{"name": "a", "setting": "judged"},
                    {"name": "b", "setting": "off"}]});
            for (k, v) in more.as_object().unwrap() {
                value[k] = v.clone();
            }
            Server::of(&value).line()
        };
        assert_eq!(
            server(
                "ready",
                json!({"server": {"name": "almanac", "version": "1"}})
            ),
            "On · 1 action"
        );
        assert_eq!(server("off", json!({})), "Off");
        assert_eq!(
            server("awaiting review", json!({})),
            "Waiting for its first review"
        );
        assert_eq!(
            server(
                "cut off",
                json!({"cut_off": "the server is now almanac 2, not almanac 1"})
            ),
            "Stopped: new version, review it"
        );
        assert_eq!(
            server("cut off", json!({"cut_off": "its instructions changed"})),
            "Stopped: its instructions changed, review it"
        );
        assert_eq!(
            server("ready", json!({"failing": "no such program"})),
            "Failing: no such program"
        );
        assert_eq!(
            server("signed out", json!({"signed_out": "invalid_grant"})),
            "Signed out: sign in again"
        );
    }
}

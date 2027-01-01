//! The user's machines, as this machine's daemon says them (`docs/remote.md`): the hub it is paired
//! with, the members of the hub's list, the machines it links to and their state, what this
//! machine proposes for itself when it pairs. The window reads them on a
//! connection of its own to this machine, whichever machine it shows: the list and the pairing are
//! this machine's, signed with this session's device key ([`crate::device`]).
//!
//! The sidebar lists the sessions of every machine (`docs/remote.md`, "One list of every
//! machine"): this machine's daemon keeps the light list each other machine tells it, and says it
//! with its own ([`Lists`]). The machine in front is the one whose session is open: [`Aim`] makes
//! every other connection of the window go to it, each request signed with the device key and
//! carried by this machine's daemon (`docs/remote.md`, "Requests from another machine's
//! clients").

use flottille_system::socket::UnixStream;
use std::io::{BufRead, BufReader, Write};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use flottille_face::PALETTE;
use flottille_link::DeviceKey;
use flottille_protocol::Request;
use futures::channel::mpsc::UnboundedSender;
use serde_json::{Value, json};
use zeroize::Zeroizing;

use gpui_kit::prelude::FluentBuilder as _;

use crate::a11y::Told as _;
use crate::device::Device;
use crate::link::{Conn, Connect, Update};
use crate::opening::For;

type Result<T> = std::result::Result<T, String>;

/// How long a request of the machines' worker may wait: a setup or a change waits for the hub.
const BOUND: Duration = Duration::from_secs(30);
/// How often the worker, with no event, looks whether the window is gone: nothing is read then,
/// what changes the machines says it with an event.
const AGAIN: Duration = Duration::from_secs(5);
const RETRY: Duration = Duration::from_secs(1);

/// What a member may do (`docs/remote.md`, "Roles"), with the words the window says it in.
pub const ROLES: [(&str, &str, &str); 3] = [
    (
        "runner",
        "Run agents",
        "It runs agents, and drives the other machines as a controller does.",
    ),
    (
        "controller",
        "Control only",
        "It drives your machines without running agents: a phone, a laptop.",
    ),
    (
        "viewer",
        "View only",
        "It reads your machines and their sessions, and answers nothing.",
    ),
];

/// The icons a device is drawn with (`docs/remote.md`, "A device's card"), with their words.
pub const ICONS: [(&str, &str); 5] = [
    ("desktop", "Desktop"),
    ("laptop", "Laptop"),
    ("server", "Server"),
    ("phone", "Phone"),
    ("tablet", "Tablet"),
];

/// The colours a device is drawn in (`docs/remote.md`, "A device's card"): the word the list
/// signs, its name, and its shade, the bots' palette's, one for every theme: the marks they colour are small and have
/// no ink to match.
pub const COLOURS: [(&str, &str, u32); 8] = [
    ("grey", "Grey", PALETTE[0].1),
    ("red", "Red", PALETTE[1].1),
    ("orange", "Orange", PALETTE[2].1),
    ("yellow", "Yellow", PALETTE[3].1),
    ("green", "Green", PALETTE[4].1),
    ("teal", "Teal", PALETTE[5].1),
    ("blue", "Blue", PALETTE[6].1),
    ("purple", "Purple", PALETTE[7].1),
];

/// The shade of a colour's word; grey for one it does not know.
pub fn shade(word: &str) -> gpui_kit::Hsla {
    let (_, _, hex) = COLOURS
        .iter()
        .find(|(key, _, _)| *key == word)
        .unwrap_or(&COLOURS[0]);
    gpui_design_system::color::hex(*hex)
}

/// A role as the toast says it: `control only`.
pub fn role_words(role: &str) -> String {
    ROLES
        .iter()
        .find(|(key, _, _)| *key == role)
        .map_or_else(|| role.to_owned(), |(_, words, _)| words.to_lowercase())
}

/// Another machine this one links to, as `remote.machines` says it.
#[derive(Clone, Debug, PartialEq)]
pub struct Machine {
    pub name: String,
    pub fingerprint: String,
    /// `online`, `offline` or `needs an update`.
    pub state: String,
    /// Since when, in milliseconds since the Unix epoch.
    pub since: Option<u64>,
    pub reason: Option<String>,
    /// Its role in the list; `None` before the list is checked.
    pub role: Option<String>,
    /// Whether it has a live link to this machine, which always goes through the hub.
    pub linked: bool,
    /// The projects it offered over its link, by name; `None` once the link ended or before it
    /// offered: what it keeps for a project is then its light list of sessions.
    pub projects: Option<Vec<String>>,
    /// Its build, as it last said it.
    pub version: Option<String>,
    /// Whether its build is older than this machine's (`false`: newer); `None` for the same.
    pub behind: Option<bool>,
}

impl Machine {
    fn of(value: &Value) -> Machine {
        Machine {
            name: text(&value["name"]),
            fingerprint: text(&value["fingerprint"]),
            state: text(&value["state"]),
            since: value["since"].as_u64(),
            reason: value["reason"].as_str().map(str::to_owned),
            role: value["role"].as_str().map(str::to_owned),
            linked: value["reached"].is_object(),
            projects: offered(&value["offers"]),
            version: value["version"].as_str().map(str::to_owned),
            behind: value["behind"].as_bool(),
        }
    }

    /// Whether it runs agents, as far as this machine knows: a machine whose role is not known
    /// yet is shown, one that only controls or views is not.
    pub fn runs(&self) -> bool {
        self.role.as_deref().is_none_or(|role| role == "runner")
    }

    pub fn online(&self) -> bool {
        self.state == "online"
    }

    /// Whether it speaks another protocol, and is not linked.
    pub(crate) fn is_apart(&self) -> bool {
        self.state == "needs an update"
    }

    /// Its state in words, with its build when it is another than this machine's.
    pub(crate) fn build_words(&self) -> String {
        let state = self.state_words();
        match (self.behind, &self.version) {
            (Some(behind), Some(version)) if self.online() => {
                let build = if behind { "older" } else { "newer" };
                format!("{state} · {build} build {version}")
            }
            _ => state,
        }
    }

    /// How it is reached, in words: through the hub, whichever side dialled, or how it failed.
    pub fn link_words(&self) -> String {
        if self.linked {
            return "Linked through the hub".to_owned();
        }
        match self.reason.as_deref().map(how_it_failed) {
            Some(reason) => reason.to_owned(),
            None => "Not reached yet".to_owned(),
        }
    }

    /// Its state in words: `online`, `offline since 22:14`, `needs an update`.
    pub fn state_words(&self) -> String {
        match (self.state.as_str(), self.since) {
            ("offline", Some(since)) => {
                format!("offline since {}", crate::session::clock(since))
            }
            (state, _) => state.to_owned(),
        }
    }
}

/// A member of the hub's list.
#[derive(Clone, Debug, PartialEq)]
pub struct Member {
    pub name: String,
    /// Its public key, as the daemon says it: what a change names.
    pub key: Value,
    pub fingerprint: String,
    pub role: String,
    pub added_by: String,
    /// The fingerprint of the machine it declared.
    pub machine: Option<String>,
    /// How the list signs it; `None` for a member added before pair mode.
    pub icon: Option<String>,
    pub colour: Option<String>,
    /// What the device said it is to the hub (`computer`, `phone`), once it did.
    pub kind: Option<String>,
}

impl Member {
    /// Whether the device could run agents if it were given the role: a phone's app has no
    /// daemon, so what it said it is is the one fact that tells it, never its icon nor its name.
    pub fn could_run_agents(&self) -> bool {
        self.kind.as_deref() != Some("phone")
    }

    /// Its icon and its colour, as words: what the list signs, else the defaults of its key (a
    /// desktop, and the colour its key proposes), as the command line draws it.
    pub fn look(&self) -> (String, String) {
        let colour = || {
            serde_json::from_value::<flottille_link::PublicKey>(self.key.clone())
                .map_or(flottille_link::Colour::Grey, |key| {
                    flottille_link::Colour::of(&key)
                })
        };
        (
            self.icon.clone().unwrap_or_else(|| "desktop".to_owned()),
            self.colour
                .clone()
                .unwrap_or_else(|| colour().word().to_owned()),
        )
    }

    /// The icon and colour said together, `server in teal`: a row's mark says it for the ones
    /// who do not see colours.
    pub fn look_words(&self) -> String {
        let (icon, colour) = self.look();
        format!("{icon} in {colour}")
    }
}

/// The hub this machine is set up with.
#[derive(Clone, Debug, PartialEq)]
pub struct Hub {
    pub url: String,
    /// `connected`, `unreachable`, `reset`, `refused`, `needs an update` or `none`.
    pub state: String,
    /// Since when it is in that state, in milliseconds since the Unix epoch.
    pub since: Option<u64>,
    pub reason: Option<String>,
    /// The hub answered that it no longer knows this machine: its list was reset, or it dropped
    /// this device.
    pub forgotten: bool,
}

/// A session or a child an agent of this machine started on another (`remote.launches`): what
/// its row under its pilot shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Launched {
    /// The machine it runs on, by name.
    pub machine: String,
    /// The agent of this machine that started it.
    pub caller: String,
    /// `child`, `led` or `handed`.
    pub kind: String,
    pub title: String,
    /// Its id on its machine.
    pub agent: String,
    /// `held`, `started` or `ended`.
    pub state: String,
    /// The kind of the last delivery it sent here, and when.
    pub heard: Option<String>,
    pub heard_at: Option<u64>,
    pub at: u64,
    /// The project its machine made for it, by that machine's name of it: `None` when it runs in
    /// one that machine had.
    pub making: Option<String>,
}

impl Launched {
    fn of(value: &Value) -> Launched {
        Launched {
            machine: text(&value["machine"]),
            caller: text(&value["caller"]),
            kind: text(&value["kind"]),
            title: text(&value["title"]),
            agent: text(&value["agent"]),
            state: text(&value["state"]),
            heard: value["heard"].as_str().map(str::to_owned),
            heard_at: value["heard_at"].as_u64(),
            at: value["at"].as_u64().unwrap_or_default(),
            making: value["there"]["project"]
                .as_str()
                .filter(|_| value["there"]["made"] == true)
                .map(str::to_owned),
        }
    }
}

/// A session as a machine's light list says it (`remote.sessions`): what its row shows of a
/// machine whose conversation the window does not read.
#[derive(Clone, Debug, PartialEq)]
pub struct Listed {
    pub id: String,
    pub title: String,
    pub project: String,
    /// `running`, `needs you`, `waiting` or `idle`.
    pub state: String,
    pub exchanged_at: u64,
    pub created_at: u64,
    /// The session of the agent that leads it, on the same machine.
    pub pilot: Option<String>,
    /// The agent of another machine that leads it, as its machine says it: that machine's name
    /// and the agent's id there. Its row goes under that agent's only where the window can tell
    /// that row is that machine's (`Snapshot::with_lists`).
    pub pilot_elsewhere: Option<(String, String)>,
    /// Its line, as its machine's `agent.list` says it, what its tree follows, as its
    /// `subscription.list {tree}` does, and the sub-agents those are of, each with its parent, all
    /// from its ghost (`remote.sessions`): `null` while this machine holds no ghost of it.
    pub line: Value,
    pub subscriptions: Value,
    pub sub_agents: Value,
    /// It is a routine's run the user did not write to (#1893): no row of theirs.
    pub routine: bool,
}

impl Listed {
    fn of(value: &Value) -> Listed {
        Listed {
            id: text(&value["id"]),
            // As its machine titles it (`shown_title`, once this one holds its ghost).
            title: match value["shown_title"].as_str() {
                Some(shown) => shown.to_owned(),
                None => text(&value["title"]),
            },
            project: text(&value["project"]),
            state: text(&value["state"]),
            exchanged_at: value["exchanged_at"].as_u64().unwrap_or_default(),
            created_at: value["created_at"].as_u64().unwrap_or_default(),
            pilot: value["pilot"].as_str().map(str::to_owned),
            pilot_elsewhere: value["pilot_elsewhere"]["machine"]
                .as_str()
                .zip(value["pilot_elsewhere"]["agent"].as_str())
                .map(|(machine, agent)| (machine.to_owned(), agent.to_owned())),
            line: value["line"].clone(),
            subscriptions: value["subscriptions"].clone(),
            sub_agents: value["sub_agents"].clone(),
            routine: value["routine"] == true,
        }
    }

    fn all(value: &Value) -> Vec<Listed> {
        value
            .as_array()
            .into_iter()
            .flatten()
            .map(Listed::of)
            .collect()
    }
}

/// The sessions of every machine, as this machine's daemon says them: its own, and each other
/// machine's as it last told them, kept while that machine is off.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lists {
    pub this: Vec<Listed>,
    /// Each other machine's, by its name.
    pub machines: Vec<(String, Vec<Listed>)>,
    /// The projects of this machine, by the remotes of their repositories.
    pub this_projects: Vec<MachineProject>,
    /// The projects of each other machine as it last listed them, kept while it is off; a machine
    /// whose list came before projects were listed has none.
    pub projects: Vec<(String, Vec<MachineProject>)>,
    /// What this machine's routines hold, by project (#1893).
    pub this_routines: Vec<(String, flottille_core::routine::Waiting)>,
    /// What each other machine's routines hold as it last said it, by its name, then by project.
    pub routines: Vec<(String, Vec<(String, flottille_core::routine::Waiting)>)>,
}

/// What a list says the routines of a machine hold (`remote.sessions`'s `routines`), by project.
fn routines_held(value: &Value) -> Vec<(String, flottille_core::routine::Waiting)> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|held| {
            let waiting = flottille_core::routine::Waiting {
                running: held["running"].as_u64().unwrap_or_default(),
                results: held["results"].as_u64().unwrap_or_default(),
            };
            let name = held["name"].as_str()?;
            (!waiting.is_empty()).then(|| (name.to_owned(), waiting))
        })
        .collect()
}

/// A project of a machine, as its list says it (`remote.sessions`): its name there and its
/// repositories' remotes, normalised. Two projects of two machines are the same one when their
/// remotes are equal; one with none (a repository that has no remote) is the same as no other.
#[derive(Clone, Debug, PartialEq)]
pub struct MachineProject {
    pub name: String,
    pub remotes: Vec<String>,
}

/// What a machine's list says of one of its projects, for the match of a project across machines.
#[derive(Clone, Debug, PartialEq)]
pub enum Identity {
    /// The remotes of its repositories: the same project as any other with the same.
    Remotes(Vec<String>),
    /// A repository of it has no remote: it is the same as no other.
    Alone,
    /// Its machine does not say (a list from before projects were listed): the same name is the
    /// same project.
    Unknown,
}

/// Whether the project `a` of one machine and `b` of another are the same one (`docs/remote.md`,
/// "One list of every machine"): their remotes are equal, whatever their names; by the name only
/// when a machine does not say its projects' remotes. The sidebar's rows, the page of a shared
/// project, the start choice and the settings switch all use it.
pub fn same(a: (&Identity, &str), b: (&Identity, &str)) -> bool {
    match (a.0, b.0) {
        (Identity::Remotes(x), Identity::Remotes(y)) => x == y,
        (Identity::Unknown, _) | (_, Identity::Unknown) => a.1 == b.1,
        _ => false,
    }
}

impl MachineProject {
    fn all(value: &Value) -> Vec<MachineProject> {
        value
            .as_array()
            .into_iter()
            .flatten()
            .map(|project| MachineProject {
                name: text(&project["name"]),
                remotes: project["remotes"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(text)
                    .collect(),
            })
            .collect()
    }
}

impl Hub {
    /// Whether what needs the hub (a device added, a change of the list) can work now.
    pub fn usable(&self) -> bool {
        matches!(self.state.as_str(), "connected" | "none")
    }

    /// Its state in words: `reachable`, `unreachable since 22:14`.
    pub fn state_words(&self) -> String {
        match (self.state.as_str(), self.since) {
            ("connected", _) => "reachable".to_owned(),
            ("unreachable", Some(since)) => {
                format!("unreachable since {}", crate::session::clock(since))
            }
            ("unreachable", None) => "unreachable".to_owned(),
            ("none", _) => "not tried yet".to_owned(),
            ("reset", _) => "list reset".to_owned(),
            (state, _) => state.to_owned(),
        }
    }

    /// What does not work while it is not usable, and why: `Changes wait for the hub, which
    /// cannot be reached now: …`; a hub that answered and refused says so.
    pub fn needs_words(&self) -> Option<String> {
        if self.usable() {
            return None;
        }
        let how = match self.state.as_str() {
            "unreachable" => "cannot be reached now",
            _ => "refuses now",
        };
        let why = self
            .reason
            .as_deref()
            .map(how_it_failed)
            .unwrap_or("it said no");
        Some(format!("Changes wait for the hub, which {how}: {why}"))
    }

    /// The reason a row's item gives for being disabled, in one line.
    pub fn waits_words(&self) -> &'static str {
        match (self.forgotten, self.state.as_str()) {
            (true, _) => "The hub no longer knows this machine",
            (_, "unreachable") => "The hub cannot be reached now",
            _ => "The hub refuses now",
        }
    }
}

/// How a failure to reach something went, without the state and the time the row's tag already
/// says: `server is unreachable: tried 192.0.2.10:7421 from pc, no answer in 10 s` and `the hub at
/// hub.example:7420 is unreachable since 22:14: tried 192.0.2.5:7420: refused` keep what follows
/// the colon after `is unreachable`. Any other reason is kept whole.
pub fn how_it_failed(reason: &str) -> &str {
    reason
        .split_once(" is unreachable")
        .and_then(|(_, after)| after.split_once(": "))
        .map_or(reason, |(_, how)| how)
}

/// What a machine proposes for itself when it pairs, as `remote.machines` says it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Proposed {
    pub name: String,
    pub icon: String,
    pub role: String,
}

/// Everything the window shows of the user's machines.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Machines {
    /// Why the machines cannot be read (remote is off), when they cannot.
    pub off: Option<String>,
    /// This machine's member's name, when it is one.
    pub this: Option<String>,
    /// This machine's build.
    pub this_version: Option<String>,
    pub hub: Option<Hub>,
    pub machines: Vec<Machine>,
    pub members: Vec<Member>,
    /// The hash of the list's last change, which the next one is signed after.
    pub head: Value,
    /// What this machine proposes for itself when it pairs: its name, icon and role.
    pub proposed: Proposed,
    /// The sessions this machine's agents started on the others.
    pub launches: Vec<Launched>,
    /// The sessions of every machine.
    pub lists: Lists,
    /// The projects this machine offers, by name, when it says them.
    pub this_projects: Option<Vec<String>>,
    /// When the phones are told (`remote.settings`): `away`, the default, or `always`.
    pub notify: String,
}

impl Machines {
    /// Whether this machine is in a member list: with none, Settings offers to connect to a hub.
    pub fn member(&self) -> bool {
        self.hub.is_some() && self.this.is_some()
    }

    /// Whether the hub answered that it no longer knows this machine: the list is an old one.
    pub fn forgotten(&self) -> bool {
        self.hub.as_ref().is_some_and(|hub| hub.forgotten)
    }

    /// The machines beside this one that run agents.
    pub fn runners(&self) -> impl Iterator<Item = &Machine> {
        self.machines.iter().filter(|machine| machine.runs())
    }

    pub fn machine(&self, name: &str) -> Option<&Machine> {
        self.machines.iter().find(|machine| machine.name == name)
    }

    /// The session `launched` as its machine's light list says it now, when it lists it.
    pub fn listed(&self, launched: &Launched) -> Option<&Listed> {
        self.lists
            .machines
            .iter()
            .find(|(name, _)| *name == launched.machine)
            .and_then(|(_, listed)| listed.iter().find(|session| session.id == launched.agent))
    }

    /// When the member `name` was last seen, as its machine's state says it.
    pub fn seen(&self, member: &Member) -> Option<&Machine> {
        let machine = member.machine.as_deref()?;
        self.machines
            .iter()
            .find(|seen| seen.fingerprint == machine)
    }
}

/// The names of the projects an `offers` value holds, `None` when it holds none (no offer).
fn offered(offers: &Value) -> Option<Vec<String>> {
    offers["projects"].as_array().map(|projects| {
        projects
            .iter()
            .filter_map(|project| project["name"].as_str().map(str::to_owned))
            .collect()
    })
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

/// What the user asks of the machines, off the UI's thread.
pub enum Ask {
    /// Pairs this machine with the hub of `code`, what `flottille-hub pair` printed, as the card
    /// the user confirmed.
    Pair {
        code: Zeroizing<String>,
        name: String,
        icon: String,
        role: String,
        /// This machine is a member already: the old membership is replaced (`--replace`).
        replace: bool,
        /// The opening of the dialog it is asked from.
        asked: For,
    },
    Rename {
        name: String,
        new_name: String,
    },
    Remove {
        name: String,
    },
    /// Turns remote on or off (`remote.configure`).
    Configure {
        on: bool,
    },
    /// When the phones are told, `away` or `always` (`remote.configure`).
    Notify {
        notify: String,
    },
    /// A member's icon and colour, signed with this device's key as `flottille remote icon` and
    /// `colour` do.
    Look {
        name: String,
        icon: String,
        colour: String,
    },
    /// A member's name, its icon and its colour in one go, each only when it changes: two changes
    /// of the list, the second signed after the first.
    Card {
        name: String,
        new_name: Option<String>,
        look: Option<(String, String)>,
    },
    /// A step of the update of the machine `name`, run there as its own window asks it.
    Update {
        name: String,
        method: &'static str,
        params: Value,
    },
}

impl Ask {
    fn kind(&self) -> Asked {
        match self {
            Ask::Pair { asked, .. } => Asked::Pair(asked.clone()),
            Ask::Rename { new_name, .. } => Asked::Rename(new_name.clone()),
            Ask::Remove { name } => Asked::Remove(name.clone()),
            Ask::Configure { .. } => Asked::Configure,
            Ask::Notify { .. } => Asked::Notify,
            Ask::Look { name, .. } => Asked::Look(name.clone()),
            Ask::Card { name, new_name, .. } => {
                Asked::Card(new_name.as_ref().unwrap_or(name).clone())
            }
            Ask::Update { name, .. } => Asked::Update(name.clone()),
        }
    }
}

/// What was asked, as its answer says it.
#[derive(Clone, Debug, PartialEq)]
pub enum Asked {
    Pair(For),
    Rename(String),
    Remove(String),
    Configure,
    Notify,
    Look(String),
    Card(String),
    Update(String),
}

/// What the machines' worker tells the window.
#[derive(Clone, Debug, PartialEq)]
pub enum News {
    /// A fresh read of the machines.
    Read(Box<Machines>),
    /// What was asked was done, or why not.
    Done(Asked, std::result::Result<(), String>),
    /// A member was added to the list, whoever added it.
    Added {
        name: String,
        role: String,
        added_by: String,
        at: u64,
    },
}

/// The machines' worker: a watch of this machine's events that reads the machines again when one
/// is about them, and a thread for each thing asked.
#[derive(Clone)]
pub struct Remote {
    local: Connect,
    device: Option<Device>,
    updates: UnboundedSender<Update>,
    /// Whether another machine is in front: this machine's sessions are then its list's.
    elsewhere: Arc<AtomicBool>,
    /// Where its watch says why it broke (#2143).
    log: crate::window_log::Log,
}

impl Remote {
    /// Starts the watch on `local`, this machine's daemon.
    pub fn spawn(
        local: Connect,
        device: Option<Device>,
        updates: UnboundedSender<Update>,
    ) -> Remote {
        Remote::spawn_logged(local, device, updates, crate::window_log::Log::default())
    }

    /// [`Remote::spawn`], its watch saying in `log` why it broke.
    pub fn spawn_logged(
        local: Connect,
        device: Option<Device>,
        updates: UnboundedSender<Update>,
        log: crate::window_log::Log,
    ) -> Remote {
        let remote = Remote {
            local,
            device,
            updates,
            elsewhere: Arc::default(),
            log,
        };
        let watching = remote.clone();
        std::thread::Builder::new()
            .name("flottille-machines".into())
            .spawn(move || watching.watch())
            .expect("a thread for the machines");
        remote
    }

    /// Says whether another machine is in front (`elsewhere`): this machine's sessions are then
    /// shown from its list, read at once and again as they change.
    pub fn front(&self, elsewhere: bool) {
        if self.elsewhere.swap(elsewhere, Ordering::SeqCst) || !elsewhere {
            return;
        }
        let remote = self.clone();
        let _ = std::thread::Builder::new()
            .name("flottille-machines-front".into())
            .spawn(move || remote.read_apart());
    }

    /// Reads the machines on a connection of its own, off the UI's thread: what changed is read at
    /// once, not at the next event.
    fn read_apart(&self) {
        if let Ok(stream) = (self.local)()
            && let Ok(mut conn) = Conn::new(stream)
            && let Ok(read) = read(&mut conn)
        {
            self.tell(News::Read(Box::new(read)));
        }
    }

    pub fn device(&self) -> Option<&Device> {
        self.device.as_ref()
    }

    fn tell(&self, news: News) -> bool {
        self.updates
            .unbounded_send(Update::Machines(Box::new(news)))
            .is_ok()
    }

    fn watch(&self) {
        while !self.updates.is_closed() {
            // Flottille out of reach is said by the main link; the machines are read again once
            // it answers. The log says why this watch broke.
            if let Err(why) = self.follow() {
                self.log.info(format!("the machines' link: lost: {why}"));
            }
            std::thread::sleep(RETRY);
        }
    }

    fn follow(&self) -> Result<()> {
        let stream = (self.local)().map_err(|error| error.to_string())?;
        let mut conn = Conn::new(stream).map_err(|error| error.to_string())?;
        conn.request("events.watch", json!({}))?;
        let mut last: Option<Machines> = None;
        // Since when what is shown is stale: read at the first quiet, once for every event that
        // said it, as the main link does (#1740).
        let mut stale = Some(std::time::Instant::now());
        loop {
            let wait = crate::link::quiet_wait(stale).unwrap_or(AGAIN);
            match conn.next_event(Some(wait))? {
                Some(event) => {
                    if !self.heard(&event, last.as_ref(), &mut stale) {
                        return Ok(());
                    }
                }
                None if stale.take().is_some() => {
                    let read = read(&mut conn)?;
                    if last.as_ref() != Some(&read) {
                        last = Some(read.clone());
                        if !self.tell(News::Read(Box::new(read))) {
                            return Ok(());
                        }
                    }
                    // Those that came while it read: one more read for all of them, if any.
                    while let Some(event) = conn.queued() {
                        if !self.heard(&event, last.as_ref(), &mut stale) {
                            return Ok(());
                        }
                    }
                }
                None => {}
            }
            if self.updates.is_closed() {
                return Ok(());
            }
        }
    }

    /// Takes `event`: what it tells is told, and what is shown marked stale when it changes it.
    /// False once the window is gone.
    fn heard(
        &self,
        event: &flottille_protocol::Event,
        shown: Option<&Machines>,
        stale: &mut Option<std::time::Instant>,
    ) -> bool {
        if changes(event, shown, self.elsewhere.load(Ordering::SeqCst)) {
            stale.get_or_insert_with(std::time::Instant::now);
        }
        let data = &event.data;
        match event.name.as_str() {
            "remote.member_added" => self.tell(News::Added {
                name: text(&data["name"]),
                role: text(&data["role"]),
                added_by: text(&data["added_by"]),
                at: data["at"].as_u64().unwrap_or(event.at),
            }),
            _ => true,
        }
    }

    /// Tells this machine's daemon whether the user is at the window and gave it an input
    /// (`client.presence`), off the UI's thread: the hub tells the runners, which tell the phone
    /// only while the user is away. Nothing comes back.
    pub fn presence(&self, focused: bool, input: bool) {
        let local = self.local.clone();
        let _ = std::thread::Builder::new()
            .name("flottille-presence".into())
            .spawn(move || {
                if let Ok(stream) = local()
                    && let Ok(mut conn) = Conn::new(stream)
                {
                    let _ = conn.ask_within(
                        "client.presence",
                        json!({"focused": focused, "input": input}),
                        BOUND,
                    );
                }
            });
    }

    /// Asks `ask` of this machine's daemon, off the UI's thread: the answer comes back as news.
    pub fn ask(&self, ask: Ask) {
        let remote = self.clone();
        std::thread::Builder::new()
            .name("flottille-machines-ask".into())
            .spawn(move || {
                let kind = ask.kind();
                let done = remote.perform(ask);
                remote.tell(News::Done(kind, done));
                remote.read_apart();
            })
            .expect("a thread for what is asked of the machines");
    }

    /// Closes the session `agent` of the machine `machine`, off the UI's thread: this machine's
    /// daemon keeps the close, signed by this device, until that machine takes it, now or when it
    /// links again (`docs/remote.md`, "One list of every machine"). The answer comes back as
    /// [`Update::Closed`], then the lists read again.
    pub fn close(&self, machine: String, agent: String) {
        let remote = self.clone();
        std::thread::Builder::new()
            .name("flottille-machines-close".into())
            .spawn(move || {
                let done = remote.closing(&machine, &agent);
                let _ = remote.updates.unbounded_send(Update::Closed {
                    machine,
                    agent,
                    refused: done.err(),
                });
                if let Ok(stream) = (remote.local)()
                    && let Ok(mut conn) = Conn::new(stream)
                    && let Ok(read) = read(&mut conn)
                {
                    remote.tell(News::Read(Box::new(read)));
                }
            })
            .expect("a thread for a close");
    }

    fn closing(&self, machine: &str, agent: &str) -> Result<()> {
        let key = self.key()?;
        let close = flottille_link::Request::sign(
            &key,
            &format!("close-{agent}"),
            machine,
            "agent.stop",
            &json!({"agent": agent}),
            std::time::SystemTime::now(),
        )
        .map_err(|error| error.to_string())?;
        let stream = (self.local)().map_err(|error| format!("cannot reach Flottille: {error}"))?;
        let mut conn = Conn::new(stream).map_err(|error| error.to_string())?;
        conn.ask_within("remote.close", json!({"request": close}), BOUND)??;
        Ok(())
    }

    /// The device key, which signs the requests for the machine the window shows.
    pub fn key(&self) -> Result<DeviceKey> {
        self.device
            .as_ref()
            .ok_or("this window holds no device key".to_owned())?
            .key()
    }

    /// Asks `method` of the machine `name`, signed with the device key. Its restart may cut the
    /// link before it answers, or be its own, asked before: what it says next tells.
    fn updating(&self, name: String, method: &str, params: Value) -> Result<()> {
        let aim = Aim::default();
        aim.set(Some((name, Arc::new(self.key()?))));
        let asked = aim.connect(self.local.clone())()
            .map_err(|error| error.to_string())
            .and_then(|stream| Conn::new(stream).map_err(|error| error.to_string()))
            .and_then(|mut conn| conn.ask_within_coded(method, params, BOUND));
        let went = |code: &str| ["unavailable", "nothing-staged"].contains(&code);
        match asked {
            _ if method != "update.restart" => asked?.map_err(|error| error.message).map(drop),
            Ok(Err(error)) if !went(&error.code) => Err(error.message),
            _ => Ok(()),
        }
    }

    fn perform(&self, ask: Ask) -> std::result::Result<(), String> {
        if let Ask::Update {
            name,
            method,
            params,
        } = ask
        {
            return self.updating(name, method, params);
        }
        let stream = (self.local)().map_err(|error| format!("cannot reach Flottille: {error}"))?;
        let mut conn = Conn::new(stream).map_err(|error| error.to_string())?;
        let mut request = |method: &str, params: Value| -> Result<Value> {
            conn.ask_within(method, params, BOUND)?
        };
        match ask {
            Ask::Pair {
                code,
                name,
                icon,
                role,
                replace,
                asked: _,
            } => {
                let device = self
                    .device
                    .as_ref()
                    .ok_or("this window holds no device key".to_owned())?;
                let key = device.key_to_pair()?;
                let machine: flottille_link::PublicKey = serde_json::from_value(
                    request("remote.machines", json!({}))?["this"]["key"].clone(),
                )
                .map_err(|error| error.to_string())?;
                let proposed = flottille_link::Proposed {
                    key: key.public(),
                    name,
                    role: flottille_link::Role::from_word(&role)
                        .ok_or_else(|| format!("{role} is no role"))?,
                    icon: flottille_link::Icon::from_word(&icon)
                        .ok_or_else(|| format!("{icon} is no icon"))?,
                    colour: flottille_link::Colour::of(&key.public()),
                };
                let paired = request(
                    "remote.pair",
                    json!({"code": code.as_str(), "proposed": proposed, "replace": replace}),
                )?;
                let head: flottille_link::ChangeHash =
                    serde_json::from_value(paired["head"].clone())
                        .map_err(|error| error.to_string())?;
                // Claimed by the machine's daemon, which holds its key.
                let declared = flottille_link::Change::sign(
                    head,
                    flottille_link::Action::Machine {
                        key: key.public(),
                        machine,
                    },
                    &key,
                );
                request("remote.declare", json!({"change": declared}))?;
                Ok(())
            }
            Ask::Rename { name, new_name } => {
                let key = self.key()?;
                let members = request("remote.members", json!({}))?;
                let member = member_key(&members, &name)?;
                let change = signed_after(
                    &members,
                    flottille_link::Action::Rename {
                        key: member,
                        name: new_name,
                    },
                    &key,
                )?;
                request("remote.change", json!({"change": change}))?;
                Ok(())
            }
            Ask::Remove { name } => {
                let key = self.key()?;
                let members = request("remote.members", json!({}))?;
                let member = member_key(&members, &name)?;
                let change = signed_after(
                    &members,
                    flottille_link::Action::Remove { key: member },
                    &key,
                )?;
                request("remote.change", json!({"change": change}))?;
                Ok(())
            }
            Ask::Configure { on } => {
                request("remote.configure", json!({"on": on}))?;
                Ok(())
            }
            Ask::Notify { notify } => {
                request("remote.configure", json!({"notify": notify}))?;
                Ok(())
            }
            Ask::Look { name, icon, colour } => {
                let key = self.key()?;
                let members = request("remote.members", json!({}))?;
                let member = member_key(&members, &name)?;
                let change = signed_after(
                    &members,
                    flottille_link::Action::Look {
                        key: member,
                        icon: flottille_link::Icon::from_word(&icon)
                            .ok_or_else(|| format!("{icon} is no icon"))?,
                        colour: flottille_link::Colour::from_word(&colour)
                            .ok_or_else(|| format!("{colour} is no colour"))?,
                    },
                    &key,
                )?;
                request("remote.change", json!({"change": change}))?;
                Ok(())
            }
            Ask::Card {
                name,
                new_name,
                look,
            } => {
                let named = new_name.clone().unwrap_or_else(|| name.clone());
                if let Some(new_name) = new_name {
                    self.perform(Ask::Rename { name, new_name })?;
                }
                if let Some((icon, colour)) = look {
                    let name = named;
                    self.perform(Ask::Look { name, icon, colour })?;
                }
                Ok(())
            }
            // Asked above, of the machine itself.
            Ask::Update { .. } => Ok(()),
        }
    }
}

/// Whether `event` changes what the window shows of the machines (`read`), `shown` being the last
/// read and `elsewhere` whether another machine is in front. The machines, their link and their
/// lists say it with `remote.*`; this machine's projects with `project.*`. This machine's own
/// sessions are in its list, shown only while another machine is in front (its own link shows
/// them otherwise), and in the launches its agents made on other machines.
fn changes(event: &flottille_protocol::Event, shown: Option<&Machines>, elsewhere: bool) -> bool {
    let name = event.name.as_str();
    if name.starts_with("remote.") || name.starts_with("project.") {
        return true;
    }
    if elsewhere && crate::link::matters(event) {
        return true;
    }
    // A launch on another machine, which its row shows at once.
    if name == "agent.tool_served" {
        return event.data["tool"] == "agent_launch";
    }
    // What reaches the agent that launched, or its end, which the launch's row says.
    let launcher = name.starts_with("delivery.")
        || matches!(name, "agent.ended" | "agent.failed" | "agent.died");
    let agent = event.data["agent"].as_str();
    launcher
        && agent.is_some_and(|agent| {
            shown.is_some_and(|shown| shown.launches.iter().any(|l| l.caller == agent))
        })
}

/// Everything the window shows of the machines, on one connection to this machine.
fn read(conn: &mut Conn) -> Result<Machines> {
    let machines = match conn.ask_within("remote.machines", json!({}), BOUND)? {
        Ok(machines) => machines,
        Err(why) => {
            return Ok(Machines {
                off: Some(why),
                ..Machines::default()
            });
        }
    };
    let hub = (!machines["hub"].is_null()).then(|| Hub {
        url: text(&machines["hub"]["url"]),
        state: text(&machines["hub"]["state"]),
        since: machines["hub"]["since"].as_u64(),
        reason: machines["hub"]["reason"].as_str().map(str::to_owned),
        forgotten: machines["hub"]["forgotten"].as_bool().unwrap_or(false),
    });
    let mut read = Machines {
        off: None,
        this: None,
        this_version: machines["this"]["version"].as_str().map(str::to_owned),
        machines: machines["machines"]
            .as_array()
            .into_iter()
            .flatten()
            .map(Machine::of)
            .collect(),
        hub,
        members: Vec::new(),
        head: Value::Null,
        proposed: Proposed {
            name: text(&machines["proposed"]["name"]),
            icon: text(&machines["proposed"]["icon"]),
            role: text(&machines["proposed"]["role"]),
        },
        launches: Vec::new(),
        lists: Lists::default(),
        this_projects: offered(&machines["this"]["offers"]),
        notify: "away".to_owned(),
    };
    if let Ok(settings) = conn.ask_within("remote.settings", json!({}), BOUND)? {
        read.notify = settings["notify"].as_str().unwrap_or("away").to_owned();
    }
    if let Ok(lists) = conn.ask_within("remote.sessions", json!({}), BOUND)? {
        read.lists = Lists {
            this: Listed::all(&lists["this"]),
            machines: lists["machines"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|list| (text(&list["name"]), Listed::all(&list["sessions"])))
                .collect(),
            this_projects: MachineProject::all(&lists["projects"]),
            projects: lists["machines"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|list| (text(&list["name"]), MachineProject::all(&list["projects"])))
                .collect(),
            this_routines: routines_held(&lists["this_routines"]),
            routines: lists["machines"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|list| (text(&list["name"]), routines_held(&list["routines"])))
                .collect(),
        };
    }
    if let Ok(launched) = conn.ask_within("remote.launches", json!({}), BOUND)? {
        read.launches = launched["launches"]
            .as_array()
            .into_iter()
            .flatten()
            .map(Launched::of)
            .collect();
    }
    if read.hub.is_some()
        && let Ok(members) = conn.ask_within("remote.members", json!({}), BOUND)?
    {
        read.this = members["this"].as_str().map(str::to_owned);
        read.head = members["head"].clone();
        read.members = members["members"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|member| Member {
                name: text(&member["name"]),
                key: member["key"].clone(),
                fingerprint: text(&member["fingerprint"]),
                role: text(&member["role"]),
                added_by: text(&member["added_by"]),
                machine: member["machine"].as_str().map(str::to_owned),
                icon: member["icon"].as_str().map(str::to_owned),
                colour: member["colour"].as_str().map(str::to_owned),
                kind: member["kind"].as_str().map(str::to_owned),
            })
            .collect();
    }
    Ok(read)
}

/// The key of the member named `name` in `remote.members`' answer.
fn member_key(members: &Value, name: &str) -> Result<flottille_link::PublicKey> {
    let found = members["members"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|member| member["name"] == name)
        .ok_or_else(|| format!("{name} is not a member any more"))?;
    serde_json::from_value(found["key"].clone()).map_err(|error| error.to_string())
}

/// `action`, signed with `key` after the head of the list `remote.members` answered.
fn signed_after(
    members: &Value,
    action: flottille_link::Action,
    key: &DeviceKey,
) -> Result<flottille_link::Change> {
    let head: flottille_link::ChangeHash =
        serde_json::from_value(members["head"].clone()).map_err(|error| error.to_string())?;
    Ok(flottille_link::Change::sign(head, action, key))
}

/// The machine the window shows, when it is not this one: what the cards of a session there say
/// of where it runs.
#[derive(Default)]
pub struct Shown(pub Option<String>);

impl gpui_kit::Global for Shown {}

/// The machine the window shows, when it is not this one.
pub fn shown_machine(cx: &gpui_kit::App) -> Option<String> {
    cx.try_global::<Shown>().and_then(|shown| shown.0.clone())
}

/// Where a card of the machine shown says it runs: `on server`, nothing on this machine.
pub fn shown_on(cx: &gpui_kit::App) -> Option<String> {
    cx.try_global::<Shown>()
        .and_then(|shown| shown.0.clone())
        .map(|machine| format!("on {machine}"))
}

/// A machine the user may choose where a page is a machine's (Settings of, Add project, the
/// composer): this one first, then the other machines that run agents.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    /// `None`: this machine.
    pub name: Option<String>,
    pub title: String,
    pub role: Option<String>,
    /// Its state in words: `online`, `offline since 22:14`.
    pub state: String,
    /// Its icon and its colour, as the member list signs them (`desktop`, `teal`).
    pub icon: String,
    pub colour: String,
    pub online: bool,
}

impl Choice {
    /// Its key among the options: `here` for this machine, its name for another.
    pub fn key(&self) -> gpui_kit::SharedString {
        self.name
            .clone()
            .unwrap_or_else(|| "here".to_owned())
            .into()
    }

    /// What it is and how it is: `runner · online`, `this machine · runner · online`.
    pub fn line(&self) -> gpui_kit::SharedString {
        let mut said: Vec<&str> = Vec::new();
        if self.name.is_none() {
            said.push("this machine");
        }
        said.extend(self.role.as_deref());
        said.push(&self.state);
        said.join(" · ").into()
    }

    /// Its role and its state, without saying it is this machine: the second line of its row.
    pub(crate) fn detail(&self) -> gpui_kit::SharedString {
        let mut said: Vec<&str> = self.role.as_deref().into_iter().collect();
        said.push(&self.state);
        said.join(" · ").into()
    }

    /// How it is drawn, in words: `server in teal`.
    pub fn look_words(&self) -> String {
        format!("{} in {}", self.icon, self.colour)
    }

    /// Its picture, in a choice.
    fn picture(&self) -> gpui_design_system::Picture {
        crate::choice_picture::machine(&self.icon, &self.colour)
    }
}

/// The icon and the colour, as words, the member list signs `name` with (this machine's own when
/// `None`): a grey desktop for a machine that is in no list.
fn look_of(machines: &Machines, name: Option<&str>) -> (String, String) {
    let name = name.or(machines.this.as_deref());
    machines
        .members
        .iter()
        .find(|member| Some(member.name.as_str()) == name)
        .map(Member::look)
        .unwrap_or_else(|| ("desktop".to_owned(), "grey".to_owned()))
}

/// The machines the user may choose, as `machines` says them: none but this one while it is in
/// no member list.
pub fn choices(machines: &Machines) -> Vec<Choice> {
    let role_of = |name: &str| {
        machines
            .members
            .iter()
            .find(|member| member.name == name)
            .map(|member| member.role.clone())
    };
    let this = machines.this.clone();
    let (icon, colour) = look_of(machines, None);
    let here = Choice {
        name: None,
        title: this.clone().unwrap_or_else(|| "This machine".to_owned()),
        role: this.as_deref().and_then(role_of),
        state: "online".to_owned(),
        icon,
        colour,
        online: true,
    };
    if !machines.member() {
        return vec![here];
    }
    std::iter::once(here)
        .chain(machines.runners().map(|machine| {
            let (icon, colour) = look_of(machines, Some(&machine.name));
            Choice {
                name: Some(machine.name.clone()),
                title: machine.name.clone(),
                role: machine.role.clone(),
                state: machine.state_words(),
                icon,
                colour,
                online: machine.online(),
            }
        }))
        .collect()
}

/// What a choice of machine is told: the index chosen.
pub type OnChoose = Box<dyn Fn(usize, &mut gpui_kit::Window, &mut gpui_kit::App) + 'static>;

/// The picker of a machine among `choices`, each with its icon in its colour and its line (its
/// role and state): radios up to `MAX_RADIO_CHOICES`, else a select. `chosen` is the index shown.
/// Without `on_choose` it is a fact, not a choice (a bot's machine, which it never leaves): the
/// select, disabled, showing the chosen one alone. The one picker of the window: a dialog that
/// asks for a machine draws it, never its own.
pub fn machine_choice(
    id: &'static str,
    label: &'static str,
    choices: &[Choice],
    chosen: usize,
    on_choose: Option<OnChoose>,
) -> gpui_kit::AnyElement {
    use gpui_design_system::{RadioChoices, Select, SelectOption};
    use gpui_kit::IntoElement as _;
    match on_choose {
        Some(on_choose) if choices.len() <= gpui_design_system::radio::MAX_RADIO_CHOICES => choices
            .iter()
            .fold(RadioChoices::new(id, label), |radios, choice| {
                radios
                    .choice(choice.key(), choice.title.clone(), choice.line())
                    .picture(choice.picture())
            })
            .chosen(chosen)
            .on_choose(on_choose)
            .into_any_element(),
        on_choose => {
            let fixed = on_choose.is_none();
            let options = choices
                .iter()
                .enumerate()
                .filter(|(at, _)| !fixed || *at == chosen)
                .map(|(_, choice)| {
                    SelectOption::new(choice.key(), choice.title.clone())
                        .picture(choice.picture())
                        .line(choice.line())
                })
                .collect::<Vec<_>>();
            let select = Select::new(id, options, if fixed { 0 } else { chosen }).disabled(fixed);
            match on_choose {
                Some(on_choose) => select.on_choose(on_choose).into_any_element(),
                None => select.into_any_element(),
            }
        }
    }
}

impl Machines {
    /// Keeps the projects the machines offered in `before` for those that offer none now: a
    /// machine that is off still has its projects, and the composer's picker says it is off.
    pub fn remember_offers(&mut self, before: &Machines) {
        for machine in &mut self.machines {
            if machine.projects.is_none() {
                machine.projects = before
                    .machine(&machine.name)
                    .and_then(|machine| machine.projects.clone());
            }
        }
        if self.this_projects.is_none() {
            self.this_projects = before.this_projects.clone();
        }
    }

    /// Whether the machine `name` (`None`: this one) has the project: what it offered over its
    /// link, else its light list of sessions, which is kept while it is off.
    pub fn has_project(&self, name: Option<&str>, project: &str) -> bool {
        let named = |listed: &[Listed]| listed.iter().any(|session| session.project == project);
        let offers = |offered: &Option<Vec<String>>| {
            offered
                .as_ref()
                .is_some_and(|names| names.iter().any(|offered| offered == project))
        };
        match name {
            None => offers(&self.this_projects) || named(&self.lists.this),
            Some(name) => {
                self.machine(name)
                    .is_some_and(|machine| offers(&machine.projects))
                    || self
                        .lists
                        .machines
                        .iter()
                        .any(|(machine, listed)| machine == name && named(listed))
            }
        }
    }

    /// The machine `machine` (`None`: this one) as `None` when it is this one.
    fn other<'a>(&self, machine: Option<&'a str>) -> Option<&'a str> {
        machine.filter(|name| Some(*name) != self.this.as_deref())
    }

    /// The projects `machine` (`None`: this one) listed, with their remotes: this machine's own
    /// daemon says its own.
    fn held(&self, machine: Option<&str>) -> &[MachineProject] {
        match self.other(machine) {
            None => &self.lists.this_projects,
            Some(name) => self
                .lists
                .projects
                .iter()
                .find(|(listed, _)| listed == name)
                .map_or(&[][..], |(_, held)| held.as_slice()),
        }
    }

    /// What `machine` (`None`: this one) says of its project `name`.
    pub fn identity(&self, machine: Option<&str>, name: &str) -> Identity {
        match self.held(machine).iter().find(|held| held.name == name) {
            Some(held) if held.remotes.is_empty() => Identity::Alone,
            Some(held) => Identity::Remotes(held.remotes.clone()),
            None => Identity::Unknown,
        }
    }
}

/// Machines named in a sentence: `server`, `server or laptop`, `server, laptop or pi`.
pub fn said_or(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} or {last}", rest.join(", ")),
    }
}

/// The machines that have a project, as the composer's picker lists them: this one first, each
/// with its state. They are the ones its row in the sidebar marks (`homes`, #1410), and the
/// machine in front (`front`, `None` for this one) is always one of them.
pub fn project_choices(
    machines: &Machines,
    homes: &[crate::model::Home],
    front: Option<&str>,
) -> Vec<Choice> {
    choices(machines)
        .into_iter()
        .filter(|choice| {
            choice.name.as_deref() == front
                || homes.iter().any(|home| match choice.name.as_deref() {
                    None => home.here,
                    Some(name) => home.machine == name,
                })
        })
        .collect()
}

/// The machine in front as a choice, when the user has several machines: what the header of a
/// session and the pickers say. `None` while this machine is alone.
pub fn front_choice(machines: &Machines, front: Option<&str>) -> Option<Choice> {
    let all = choices(machines);
    if all.len() < 2 {
        return None;
    }
    all.into_iter()
        .find(|choice| choice.name.as_deref() == front)
}

/// A machine's mark: its icon in its colour, saying both in words for what the colour cannot
/// (`server in teal`). It fades in over `HOVER` when another machine takes its place.
pub fn mark(
    id: impl Into<gpui_kit::ElementId>,
    icon: &str,
    colour: &str,
    size: f32,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) -> impl gpui_kit::IntoElement {
    use gpui_kit::{InteractiveElement as _, ParentElement as _, SharedString, Styled as _};
    use gpui_kit::{TestSupportExt as _, div, px};
    let id = id.into();
    let said = SharedString::from(format!("{icon} in {colour}"));
    let shown = gpui_design_system::changed(&id, &said, window, cx);
    div()
        .id(id)
        .reads(said)
        .flex_none()
        .opacity(shown)
        .child(
            gpui_design_system::icon(crate::glyphs::device(icon))
                .size(px(size))
                .text_color(shade(colour)),
        )
        .test_support()
}

/// A machine's picture: its icon in its colour on a ground of it, `side` wide, greyed as far as it
/// is `off`.
pub(crate) fn tile(
    glyph: &str,
    colour: &str,
    side: gpui_kit::Pixels,
    off: f32,
    cx: &gpui_kit::App,
) -> gpui_kit::Div {
    use crate::design::radius;
    use gpui_design_system::color::mix;
    use gpui_kit::{ParentElement as _, Styled as _, div};
    let p = gpui_design_system::palette(cx);
    let colour = mix(shade(colour), p.faint, off);
    let (corner, inside) = match f32::from(side) {
        side if side > 32. => (radius::DIALOG, 0.52),
        side if side > 24. => (radius::CONTROL, 0.56),
        _ => (radius::SMALL, 0.64),
    };
    div()
        .flex_none()
        .size(side)
        .rounded(corner)
        .flex()
        .items_center()
        .justify_center()
        .bg(colour.opacity(0.18))
        .opacity(1. - 0.5 * off)
        .child(
            gpui_design_system::icon(crate::glyphs::device(glyph))
                .size(side * inside)
                .text_color(mix(p.text, colour, 0.82)),
        )
}

/// What a chooser of the machines last had to show: kept so that it can fold away with its
/// words once the user has no choice left (the project is on one machine only).
struct Kept(Vec<Choice>);

/// `choices` while there are two or more, else the ones the chooser `id` last showed (none if it
/// never showed any), and whether there is a choice now.
pub fn kept(
    id: &'static str,
    choices: Vec<Choice>,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) -> (Vec<Choice>, bool) {
    let present = choices.len() >= 2;
    let state = window.use_keyed_state(id, cx, |_, _| Kept(Vec::new()));
    let shown = state.update(cx, |kept, _| {
        if present {
            kept.0 = choices;
        }
        kept.0.clone()
    });
    (shown, present)
}

/// What [`narrowing`] remembers: how far the block is in, and its width as the last frame
/// measured it.
struct Narrow {
    motion: gpui_design_system::motion::Motion,
    width: std::rc::Rc<std::cell::Cell<f32>>,
}

/// `content`, a block of a toolbar that goes while the toolbar stays: it narrows to nothing and
/// fades over `PANEL` when `present` turns false, and widens in when it turns true again, what
/// is beside it moving with it. Present at its first frame it is simply there. None once it has
/// folded away. Build it on every frame, also when it is absent: it is its own state.
pub fn narrowing(
    id: &'static str,
    present: bool,
    content: gpui_kit::AnyElement,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) -> Option<gpui_kit::AnyElement> {
    use gpui_design_system::motion::{Motion, PANEL};
    use gpui_kit::{Bounds, InteractiveElement as _, IntoElement as _, ParentElement as _};
    use gpui_kit::{Pixels, Styled as _, TestSupportExt as _, canvas, div, px};
    let state = window.use_keyed_state(id, cx, move |_, _| Narrow {
        motion: Motion::settled(if present { 1.0 } else { 0.0 }),
        width: Default::default(),
    });
    let now = cx.background_executor().now();
    let reduce = cx.reduce_motion();
    let target = if present { 1.0 } else { 0.0 };
    let (t, running, width) = state.update(cx, |narrow, _| {
        if narrow.motion.target() != target {
            narrow.motion.animate(target, PANEL, now, reduce);
        }
        let running = narrow.motion.is_running(now);
        if !running {
            narrow.motion.settle(now);
        }
        (narrow.motion.value(now), running, narrow.width.clone())
    });
    if running {
        window.request_animation_frame();
    }
    if t == 0.0 && !present {
        return None;
    }
    let measured = width.clone();
    let measure = canvas(
        move |bounds: Bounds<Pixels>, _, _| measured.set(f32::from(bounds.size.width)),
        |_, _, _, _| {},
    )
    .absolute()
    .size_full();
    // Clipped only while it moves, so that a list the content opens is not. A row, so that the
    // content keeps its own width under the clip and the measure reads it whole: in a block it
    // would shrink with the clip, and widen in again from nothing.
    let moving = t < 1.0;
    Some(
        div()
            .id(id)
            .flex()
            .flex_none()
            .when(moving, |d| {
                d.overflow_hidden().w(px(width.get() * t)).opacity(t)
            })
            .child(div().relative().flex_none().child(content).child(measure))
            .test_support()
            .into_any_element(),
    )
}

/// A picker of the machines: the machine chosen as its icon, in its colour, and its name, and
/// the list of the machines, each with its icon in its colour, its role and its state, a check
/// on the one chosen. One that is off or needs an update is greyed and says why; it is not
/// picked. The owner keeps whether the list is open.
#[allow(clippy::too_many_arguments)]
pub fn picker(
    id: &'static str,
    entries: &'static str,
    choices: &[Choice],
    chosen: usize,
    open: bool,
    on_toggle: impl Fn(&mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
    on_choose: impl Fn(Option<String>, &mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
) -> gpui_kit::AnyElement {
    picker_of(
        id, entries, choices, chosen, None, open, on_toggle, on_choose,
    )
}

/// The entry of Settings' picker before the machines: the values every machine uses
/// (`docs/remote.md`, "Settings for all machines"), whether it is chosen, and what choosing it
/// does.
pub struct AllMachines {
    pub chosen: bool,
    pub on_choose: OnAll,
}

/// What choosing All machines does.
pub type OnAll = Box<dyn Fn(&mut gpui_kit::Window, &mut gpui_kit::App) + 'static>;

/// What the picker says of All machines, under its name.
pub const ALL_MACHINES_DETAIL: &str = "What every machine uses, unless it changes it";

/// [`picker`], All machines first when `all` is given: chosen, it is what the picker shows, and no
/// machine is checked.
#[allow(clippy::too_many_arguments)]
pub fn picker_of(
    id: &'static str,
    entries: &'static str,
    choices: &[Choice],
    chosen: usize,
    all: Option<AllMachines>,
    open: bool,
    on_toggle: impl Fn(&mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
    on_choose: impl Fn(Option<String>, &mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
) -> gpui_kit::AnyElement {
    use gpui_design_system::{Dropdown, MenuItem};
    use gpui_kit::{IntoElement as _, div};
    let current = choices.get(chosen).or(choices.first());
    let Some(current) = current else {
        return div().into_any_element();
    };
    let on_all = all.as_ref().is_some_and(|all| all.chosen);
    let chosen = if on_all { usize::MAX } else { chosen };
    let first = all.map(|all| {
        let on_choose = all.on_choose;
        MenuItem::new(format!("{entries}-all"), "All machines")
            .leading(crate::glyphs::MACHINES)
            .detail(ALL_MACHINES_DETAIL)
            .selected(all.chosen)
            .checked(all.chosen)
            .on_click(move |window, cx| on_choose(window, cx))
    });
    let on_choose = std::rc::Rc::new(on_choose);
    let items = choices.iter().enumerate().map(|(at, choice)| {
        let item = MenuItem::new(format!("{entries}-{}", choice.key()), choice.title.clone())
            .picture(choice.picture())
            .detail(choice.detail())
            .selected(at == chosen)
            .checked(at == chosen);
        let item = match choice.name.is_none() {
            true => item.note("this machine"),
            false => item,
        };
        match choice.online {
            false => item.disabled(choice.state.clone()),
            true => {
                let (name, on_choose) = (choice.name.clone(), on_choose.clone());
                item.on_click(move |window, cx| on_choose(name.clone(), window, cx))
            }
        }
    });
    let dropdown = match on_all {
        true => Dropdown::new(id, "All machines").leading(crate::glyphs::MACHINES),
        false => Dropdown::new(id, current.title.clone()).picture(current.picture()),
    };
    dropdown
        .open(open)
        .on_toggle(on_toggle)
        .entries(first.into_iter().chain(items))
        .into_any_element()
}

/// Why the pages of the machine in front take no change now, when they take none: that machine
/// is off (`server offline since 22:14`: nothing is sent to it, nothing is kept for it), or this
/// device may only view it (`This device may only view server`: the daemon's refusal is the guard,
/// this only says it beforehand). Said once, at the top of the page; its controls fade and take
/// no click.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Held(pub Option<Holding>);

impl gpui_kit::Global for Held {}

#[derive(Clone, Debug, PartialEq)]
pub struct Holding {
    /// The line the page says it in.
    pub line: String,
    /// The machine is off: the link to it is not a daemon that does not answer.
    pub offline: bool,
}

/// Why the pages of the machine `front` take no change, as `machines` says it.
pub fn holding(front: Option<&str>, machines: Option<&Machines>) -> Option<Holding> {
    let (name, machines) = (front?, machines?);
    if let Some(machine) = machines.machine(name).filter(|machine| !machine.online()) {
        return Some(Holding {
            line: format!("{name} {}", machine.state_words()),
            offline: true,
        });
    }
    let this = machines.this.as_deref()?;
    machines
        .members
        .iter()
        .find(|member| member.name == this && member.role == "viewer")
        .map(|_| Holding {
            line: format!("This device may only view {name}"),
            offline: false,
        })
}

/// Why this device signs no share of what the machine `from` holds, when it signs none: `from` is
/// off, or this device may only view it. This machine's own are this device's.
pub fn sharing_held(from: &str, machines: Option<&Machines>) -> Option<Holding> {
    let this = machines.and_then(|machines| machines.this.as_deref());
    holding(Some(from).filter(|from| this != Some(*from)), machines)
}

/// The machines seen linked on a build that takes what card was in front of the user with a message
/// (#2219): this one's or a newer one. A message kept for one of them while it is off says it.
#[derive(Default)]
struct TakesSeen(std::collections::HashSet<String>);

impl gpui_kit::Global for TakesSeen {}

/// Keeps what the machines linked now take.
pub fn note_builds(machines: &Machines, cx: &mut gpui_kit::App) {
    let takes = &mut cx.default_global::<TakesSeen>().0;
    for machine in machines.machines.iter().filter(|m| m.version.is_some()) {
        match machine.behind {
            Some(true) => takes.remove(&machine.name),
            _ => takes.insert(machine.name.clone()),
        };
    }
}

/// Whether the machine in front takes it: this one, or another seen to.
pub fn front_takes_seen(cx: &gpui_kit::App) -> bool {
    shown_machine(cx).is_none_or(|name| {
        cx.try_global::<TakesSeen>()
            .is_some_and(|takes| takes.0.contains(&name))
    })
}

/// What [`Held`] says now.
pub fn held(cx: &gpui_kit::App) -> Option<Holding> {
    cx.try_global::<Held>().and_then(|held| held.0.clone())
}

/// `page`, the controls of a page of the machine in front, held while [`Held`] says so: its ink
/// fades over `HOVER` and no click reaches it, while it still scrolls and is read. The same
/// element held or not: what the controls keep between frames stays theirs.
pub fn hold(
    page: gpui_kit::Stateful<gpui_kit::Div>,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let holding = held(cx).is_some();
    hold_when(page, holding, window, cx)
}

/// Whether Settings or a project's settings are open as a modal over the page (#1145).
#[derive(Clone, Copy, Debug, Default)]
pub struct UnderModal(pub bool);

impl gpui_kit::Global for UnderModal {}

/// As [`hold`], for a page that a modal may cover: under one, the modal's own page is held, and
/// what is under it, out of reach behind the scrim, is not held a second time.
pub fn hold_unless_covered(
    page: gpui_kit::Stateful<gpui_kit::Div>,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let covered = cx.try_global::<UnderModal>().is_some_and(|under| under.0);
    let holding = held(cx).is_some() && !covered;
    hold_when(page, holding, window, cx)
}

/// As [`hold`], but only for a machine that takes no change from this device (a viewer): one that
/// is off leaves the page free, for what picks another machine to be reached. Under a modal, as
/// [`hold_unless_covered`], it is not held a second time.
pub fn hold_unless_off(
    page: gpui_kit::Stateful<gpui_kit::Div>,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let covered = cx.try_global::<UnderModal>().is_some_and(|under| under.0);
    let holding = held(cx).is_some_and(|holding| !holding.offline) && !covered;
    hold_when(page, holding, window, cx)
}

fn hold_when(
    page: gpui_kit::Stateful<gpui_kit::Div>,
    holding: bool,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    use gpui_design_system::{fade, motion::HOVER};
    use gpui_kit::{InteractiveElement as _, ParentElement as _, Styled as _};
    use gpui_kit::{TestSupportExt as _, div};
    let t = fade("page-held-fade", holding, HOVER, window, cx);
    page.opacity(1.0 - 0.45 * t).when(holding, |d| {
        d.capture_any_mouse_down(|_, _, cx| cx.stop_propagation())
            .capture_any_mouse_up(|_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .id("page-held-veil")
                    .absolute()
                    .size_0()
                    .test_support(),
            )
    })
}

// ── The machine shown ─────────────────────────────────────────────────────────────────────────

/// The machine the window shows, and the connections made for it: every connection the window
/// opens through [`Aim::connect`] goes to that machine, each request signed with the device key
/// and carried by this machine's daemon. Choosing another machine cuts them all, and each part of
/// the window connects again, to the new one, as after any broken connection.
#[derive(Clone, Default)]
pub struct Aim {
    aiming: Arc<Mutex<Aiming>>,
    /// How many times a machine was chosen: what the window's link stamps on what it reads, so
    /// that a read of the machine shown before is told from one of the machine shown now.
    generation: Arc<AtomicU64>,
}

#[derive(Default)]
struct Aiming {
    machine: Option<(String, Arc<DeviceKey>)>,
    /// The connections made, each the window's end and the daemon's: cut at the next choice.
    made: Vec<Weak<Pair>>,
}

/// One connection made through the aim: the window's end of a pair and the daemon's stream.
struct Pair {
    window: UnixStream,
    daemon: UnixStream,
}

impl Pair {
    fn cut(&self) {
        flottille_system::socket::close(&self.window);
        flottille_system::socket::close(&self.daemon);
    }
}

impl Aim {
    /// The machine shown, when it is not this one.
    pub fn machine(&self) -> Option<String> {
        self.aiming
            .lock()
            .unwrap()
            .machine
            .as_ref()
            .map(|(name, _)| name.clone())
    }

    /// Shows `machine` (`None`: this one), signing with `key`, and cuts every connection made for
    /// the one shown before.
    pub fn set(&self, machine: Option<(String, Arc<DeviceKey>)>) {
        let made = {
            let mut aiming = self.aiming.lock().unwrap();
            aiming.machine = machine;
            // Under the lock that `open` reads the machine under: a connection opened between a
            // read of the generation and the next one that finds it unchanged goes to the
            // machine of that generation.
            self.generation.fetch_add(1, Ordering::SeqCst);
            std::mem::take(&mut aiming.made)
        };
        for pair in made.iter().filter_map(Weak::upgrade) {
            pair.cut();
        }
    }

    /// The generation of the machine shown: one more at each choice.
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    /// [`Aim::generation`], for the link to read beside each connection it opens.
    pub fn generations(&self) -> Arc<AtomicU64> {
        self.generation.clone()
    }

    /// `local`'s connections, made to the machine shown.
    pub fn connect(&self, local: Connect) -> Connect {
        let aim = self.clone();
        Arc::new(move || aim.open(&local))
    }

    fn open(&self, local: &Connect) -> std::io::Result<UnixStream> {
        let daemon = local()?;
        let (window, ours) = UnixStream::pair()?;
        let pair = Arc::new(Pair {
            window: ours,
            daemon,
        });
        let machine = {
            let mut aiming = self.aiming.lock().unwrap();
            aiming.made.retain(|made| made.strong_count() > 0);
            aiming.made.push(Arc::downgrade(&pair));
            aiming.machine.clone()
        };
        let (to, back) = (pair.clone(), pair);
        std::thread::Builder::new()
            .name("flottille-aim-to".into())
            .spawn(move || {
                let _ = carry(&to, machine.as_ref());
                to.cut();
            })?;
        std::thread::Builder::new()
            .name("flottille-aim-back".into())
            .spawn(move || {
                let _ = std::io::copy(&mut &back.daemon, &mut &back.window);
                back.cut();
            })?;
        Ok(window)
    }
}

/// Writes each line the window sends to the daemon: as it is for this machine, signed for
/// another.
fn carry(pair: &Pair, machine: Option<&(String, Arc<DeviceKey>)>) -> std::io::Result<()> {
    let Some((name, key)) = machine else {
        std::io::copy(&mut &pair.window, &mut &pair.daemon)?;
        return Ok(());
    };
    let mut lines = BufReader::new(&pair.window);
    let mut line = String::new();
    loop {
        line.clear();
        if lines.read_line(&mut line)? == 0 {
            return Ok(());
        }
        let request: Request =
            serde_json::from_str(line.trim_end()).map_err(std::io::Error::other)?;
        let signed = flottille_link::Request::sign(
            key,
            &request.id,
            name,
            &request.method,
            &request.params,
            std::time::SystemTime::now(),
        )
        .map_err(|error| std::io::Error::other(error.to_string()))?;
        let mut out = serde_json::to_vec(&signed).map_err(std::io::Error::other)?;
        out.push(b'\n');
        (&pair.daemon).write_all(&out)?;
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Holding, Listed, Lists, Machine, Machines, Member, front_choice, holding, project_choices,
        sharing_held,
    };
    use serde_json::Value;

    fn machines(state: &str, role: &str) -> Machines {
        Machines {
            this: Some("pc".to_owned()),
            machines: vec![Machine {
                name: "server".to_owned(),
                fingerprint: "f2".to_owned(),
                state: state.to_owned(),
                since: None,
                reason: None,
                role: Some("runner".to_owned()),
                linked: false,
                projects: None,
                version: None,
                behind: None,
            }],
            members: vec![Member {
                name: "pc".to_owned(),
                key: Value::Null,
                fingerprint: "f1".to_owned(),
                role: role.to_owned(),
                added_by: "the hub".to_owned(),
                machine: None,
                icon: None,
                colour: None,
                kind: None,
            }],
            ..Machines::default()
        }
    }

    #[test]
    fn a_machine_of_another_build_is_online_and_nothing_more() {
        let mut read = machines("online", "runner");
        read.machines[0].version = Some("0.6.2".to_owned());
        read.machines[0].behind = Some(true);
        assert_eq!(read.machines[0].state_words(), "online");
    }

    #[test]
    fn this_machine_in_front_holds_nothing() {
        assert_eq!(holding(None, Some(&machines("offline", "viewer"))), None);
    }

    #[test]
    fn a_machine_that_is_off_is_held_with_its_state() {
        assert_eq!(
            holding(Some("server"), Some(&machines("offline", "runner"))),
            Some(Holding {
                line: "server offline".to_owned(),
                offline: true,
            })
        );
    }

    #[test]
    fn a_viewer_is_held_with_the_reason() {
        assert_eq!(
            holding(Some("server"), Some(&machines("online", "viewer"))),
            Some(Holding {
                line: "This device may only view server".to_owned(),
                offline: false,
            })
        );
        assert_eq!(
            holding(Some("server"), Some(&machines("online", "controller"))),
            None
        );
    }
    #[test]
    fn a_viewer_device_signs_no_share_from_the_machine_it_views() {
        // In front: this machine, where the launch is held. The files are server's.
        assert_eq!(
            sharing_held("server", Some(&machines("online", "viewer"))),
            Some(Holding {
                line: "This device may only view server".to_owned(),
                offline: false,
            })
        );
        assert_eq!(
            sharing_held("server", Some(&machines("online", "controller"))),
            None
        );
        // This machine's own files are this device's to share.
        assert_eq!(
            sharing_held("pc", Some(&machines("online", "viewer"))),
            None
        );
    }

    fn listing(project: &str) -> Listed {
        Listed {
            id: "s1".to_owned(),
            title: "A session".to_owned(),
            project: project.to_owned(),
            state: "idle".to_owned(),
            exchanged_at: 1,
            created_at: 1,
            pilot: None,
            pilot_elsewhere: None,
            line: Value::Null,
            subscriptions: Value::Null,
            sub_agents: Value::Null,
            routine: false,
        }
    }

    /// `pc` (this machine, the hub's member) and `server`, which kept a session of `site` in its
    /// list and offered `app` while it was linked.
    fn two(server_offers: Option<Vec<&str>>, state: &str) -> Machines {
        let mut read = machines(state, "runner");
        read.hub = Some(super::Hub {
            url: "http://hub".to_owned(),
            state: "connected".to_owned(),
            since: None,
            reason: None,
            forgotten: false,
        });
        read.machines[0].projects =
            server_offers.map(|names| names.into_iter().map(str::to_owned).collect());
        read.this_projects = Some(vec!["app".to_owned(), "solo".to_owned()]);
        read.lists = Lists {
            this: Vec::new(),
            machines: vec![("server".to_owned(), vec![listing("site")])],
            ..Lists::default()
        };
        read
    }

    #[test]
    fn a_project_is_on_the_machines_that_offered_it_or_listed_a_session_of_it() {
        let read = two(Some(vec!["app"]), "online");
        assert!(read.has_project(None, "app"));
        assert!(read.has_project(Some("server"), "app"), "offered");
        assert!(
            read.has_project(Some("server"), "site"),
            "its list names it, as it does while it is off and offers nothing"
        );
        assert!(!read.has_project(Some("server"), "solo"));
        assert!(!read.has_project(Some("nobody"), "app"));
    }

    /// A machine a project's row marks: this one, or another by its name.
    fn home(machine: &str, here: bool) -> crate::model::Home {
        crate::model::Home {
            machine: machine.to_owned(),
            here,
            icon: String::new(),
            colour: String::new(),
            state: String::new(),
            offline: false,
            project: "app".to_owned(),
        }
    }

    #[test]
    fn the_composer_lists_this_machine_first_then_those_that_have_the_project() {
        let read = two(Some(vec!["app"]), "online");
        let names = |homes: &[crate::model::Home]| -> Vec<Option<String>> {
            project_choices(&read, homes, None)
                .into_iter()
                .map(|choice| choice.name)
                .collect()
        };
        let shared = [home("pc", true), home("server", false)];
        assert_eq!(names(&shared), [None, Some("server".to_owned())]);
        assert_eq!(names(&shared[..1]), [None], "one machine: no picker");
        assert_eq!(
            names(&shared[1..]),
            [None, Some("server".to_owned())],
            "the machine in front is always one"
        );
    }

    #[test]
    fn a_machine_that_is_off_is_listed_as_off_and_the_one_in_front_always_is() {
        let read = two(None, "offline");
        // Its row marks it: it is listed, off, after this machine, which is in front.
        let choices = project_choices(&read, &[home("server", false)], None);
        assert_eq!(choices.len(), 2);
        assert!(!choices[1].online);
        assert_eq!(choices[1].state, "offline");
        // In front, it is listed whatever its lists say.
        assert_eq!(
            project_choices(&read, &[home("pc", true)], Some("server")).len(),
            2
        );
    }

    #[test]
    fn the_header_names_a_machine_only_among_several() {
        assert_eq!(front_choice(&Machines::default(), None), None);
        let read = two(Some(vec!["app"]), "online");
        assert_eq!(
            front_choice(&read, Some("server")).map(|choice| choice.title),
            Some("server".to_owned())
        );
        let (icon, colour) = front_choice(&read, None)
            .map(|c| (c.icon, c.colour))
            .unwrap();
        assert_eq!((icon.as_str(), colour.as_str()), ("desktop", "grey"));
    }
}

/// What the machines' worker asks of a daemon that counts the requests (#1740): it reads the
/// machines when something about them changes, once for many, and never at rest.
#[cfg(test)]
mod follows {
    use flottille_system::socket::UnixStream;
    use std::io::{BufRead, BufReader, Write};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use futures::channel::mpsc::{UnboundedReceiver, unbounded};
    use serde_json::{Value, json};

    use super::Remote;
    use crate::link::Update;

    /// A daemon on socket pairs: it keeps each method asked, answers at once, and its watching
    /// connection is where the test writes its events.
    #[derive(Clone, Default)]
    struct Daemon {
        asked: Arc<Mutex<Vec<String>>>,
        watching: Arc<Mutex<Option<UnixStream>>>,
        /// What `remote.launches` answers.
        launches: Arc<Mutex<Value>>,
    }

    impl Daemon {
        fn connect(&self) -> crate::link::Connect {
            let daemon = self.clone();
            Arc::new(move || {
                let (window, ours) = UnixStream::pair()?;
                let daemon = daemon.clone();
                std::thread::spawn(move || {
                    let mut writer = ours.try_clone().unwrap();
                    for line in BufReader::new(ours).lines() {
                        let Ok(line) = line else { return };
                        let request: Value = serde_json::from_str(&line).unwrap();
                        let method = request["method"].as_str().unwrap().to_owned();
                        daemon.asked.lock().unwrap().push(method.clone());
                        let result = match method.as_str() {
                            "remote.machines" => json!({"this": {"name": "pc"}, "machines": [
                                {"name": "server", "state": "online", "reached": {}}],
                                "hub": null, "proposed": {}}),
                            "remote.launches" => {
                                json!({"launches": daemon.launches.lock().unwrap().clone()})
                            }
                            _ => json!({}),
                        };
                        let answer = json!({"id": request["id"], "result": result});
                        // The answer first, then the events: a watch starts once it is answered.
                        let mut watching = daemon.watching.lock().unwrap();
                        writeln!(writer, "{answer}").unwrap();
                        if method == "events.watch" {
                            *watching = Some(writer.try_clone().unwrap());
                        }
                    }
                });
                Ok(window)
            })
        }

        /// How many times the machines were read.
        fn reads(&self) -> usize {
            self.count("remote.machines")
        }

        fn count(&self, method: &str) -> usize {
            self.asked
                .lock()
                .unwrap()
                .iter()
                .filter(|asked| *asked == method)
                .count()
        }

        fn requests(&self) -> usize {
            self.asked.lock().unwrap().len()
        }

        /// Writes the events `names`, with `data`, at once, to the watching connection.
        fn say(&self, names: &[&str], data: Value) {
            let mut watching = self.watching.lock().unwrap();
            let stream = watching.as_mut().expect("a watch");
            let mut out = String::new();
            for (seq, name) in names.iter().enumerate() {
                let event = json!({"event": {"seq": seq + 1, "at": 1, "name": name,
                    "data": data}});
                out.push_str(&format!("{event}\n"));
            }
            stream.write_all(out.as_bytes()).unwrap();
        }
    }

    fn until(what: &str, done: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done() {
            assert!(Instant::now() < deadline, "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// The worker started on `daemon`, once its first read is done and its watch is on.
    fn started(daemon: &Daemon) -> (Remote, UnboundedReceiver<Update>) {
        let (sender, updates) = unbounded();
        let remote = Remote::spawn(daemon.connect(), None, sender);
        until("the first read", || {
            daemon.count("remote.launches") == 1 && daemon.watching.lock().unwrap().is_some()
        });
        (remote, updates)
    }

    /// What a session of this machine says, again and again while it works.
    const SESSION: [&str; 5] = [
        "agent.message",
        "agent.tool_call",
        "agent.created",
        "agent.turn_ended",
        "agent.titled",
    ];

    fn session_events() -> Vec<&'static str> {
        SESSION.iter().copied().cycle().take(50).collect()
    }

    #[test]
    fn at_rest_the_worker_sends_no_request() {
        let daemon = Daemon::default();
        let _worker = started(&daemon);
        let asked = daemon.requests();

        // Longer than any wait of the worker's: nothing changed, nothing is asked.
        std::thread::sleep(Duration::from_secs(6));
        assert_eq!(
            daemon.requests(),
            asked,
            "{:?}",
            daemon.asked.lock().unwrap()
        );
    }

    #[test]
    fn an_event_about_a_session_of_this_machine_reads_no_machines_list() {
        let daemon = Daemon::default();
        let _worker = started(&daemon);

        daemon.say(&session_events(), json!({"agent": "a1"}));
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(daemon.reads(), 1, "{:?}", daemon.asked.lock().unwrap());
    }

    #[test]
    fn a_burst_of_machine_events_gives_one_read_not_one_per_event() {
        let daemon = Daemon::default();
        let _worker = started(&daemon);

        let burst: Vec<&str> = ["remote.connected", "remote.sessions", "remote.disconnected"]
            .into_iter()
            .cycle()
            .take(50)
            .collect();
        daemon.say(&burst, json!({"name": "server"}));
        until("the machines are read again", || daemon.reads() > 1);
        std::thread::sleep(Duration::from_millis(500));
        let reads = daemon.reads() - 1;
        assert!((1..=2).contains(&reads), "{reads} reads for 50 events");
    }

    #[test]
    fn this_machines_sessions_are_read_while_another_machine_is_in_front() {
        let daemon = Daemon::default();
        let (remote, _updates) = started(&daemon);

        // Another machine in front: this machine's sessions are its list's, read at once.
        remote.front(true);
        until("this machine's list is read", || {
            daemon.count("remote.sessions") == 2
        });
        daemon.say(&["agent.created"], json!({"agent": "a1"}));
        until("a new session of this machine is read", || {
            daemon.count("remote.sessions") == 3
        });

        // This machine in front again: its sessions are its own link's.
        remote.front(false);
        std::thread::sleep(Duration::from_millis(200));
        let reads = daemon.reads();
        daemon.say(&session_events(), json!({"agent": "a1"}));
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(daemon.reads(), reads);
    }

    #[test]
    fn what_reaches_an_agent_that_launched_on_another_machine_reads_its_launch() {
        let daemon = Daemon::default();
        *daemon.launches.lock().unwrap() = json!([{"machine": "server", "caller": "a1",
            "kind": "child", "title": "Export", "agent": "c1", "state": "held", "at": 1}]);
        let _worker = started(&daemon);

        // Another agent's delivery shows nothing of the machines.
        daemon.say(
            &["delivery.queued"],
            json!({"agent": "a2", "kind": "child-report"}),
        );
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(daemon.reads(), 1);

        // The launcher's says how its launch goes.
        daemon.say(
            &["delivery.queued"],
            json!({"agent": "a1", "kind": "child-report"}),
        );
        until("the launches are read again", || daemon.reads() == 2);
        daemon.say(&["agent.ended"], json!({"agent": "a1"}));
        until("the launcher's end is read", || daemon.reads() == 3);

        // A launch on another machine, by any agent: its row shows at once.
        daemon.say(
            &["agent.tool_served"],
            json!({"agent": "a3", "tool": "agent_launch", "outcome": "ok"}),
        );
        until("a new launch is read", || daemon.reads() == 4);
        daemon.say(
            &["agent.tool_served"],
            json!({"agent": "a3", "tool": "fs_read"}),
        );
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(daemon.reads(), 4);
    }
}

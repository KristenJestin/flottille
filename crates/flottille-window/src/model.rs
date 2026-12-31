//! What the window shows, made from the daemon's answers: projects, their places, the sessions in
//! each place, and what waits for the user. Nothing here talks to the socket.

use std::collections::{HashMap, HashSet};

use crate::state::AgentState;
use flottille_core::workspace::{Action, FetchOutcome, Step, StepState, Workspace as Record};
use flottille_protocol::offers::Offers;
use flottille_protocol::titles::{self, title_of};
use flottille_protocol::usage_limits::{self, AccountLine, Clock, Room, Wait, Waiter};
use serde_json::{Value, json};

/// What a session needs of the user when it is an answer ([`Session::needs`]).
const A_QUESTION: &str = "a question";

/// Everything the shell draws, as one fresh read of the daemon gives it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    /// By name.
    pub projects: Vec<Project>,
    /// The projects whose settings file is gone but which still hold live sessions or workspaces
    /// (`project.list`, `unconfigured`): this machine's alone, by name. They are in no list of
    /// projects: the sidebar shows them, to be removed.
    pub unconfigured: Vec<Unconfigured>,
    pub sessions: Vec<Session>,
    /// The sessions this machine's agents started on other machines, each under its pilot: rows
    /// of the tree only. This machine's daemon does not know them, so nothing else reads them (a
    /// project's page, search, a session's page).
    pub elsewhere: Vec<Session>,
    /// By project, then name.
    pub workspaces: Vec<Workspace>,
    /// The notification centre, oldest first, read and unread.
    pub bell: Vec<BellItem>,
    /// How many are unread: those that need the user, and the others.
    pub unread: (usize, usize),
    /// Why the desktop shows none of Flottille's notifications (`notifications.status`), `None`
    /// while it does: Settings says it.
    pub desktop_why: Option<String>,
    /// The reads that failed alone, each with why: what they would have shown is missing.
    pub not_read: Vec<String>,
    /// How many `project.changed` events the link has seen: a project's file was edited when it
    /// grows.
    pub project_changes: u64,
    /// The root of each agent's tree, by the agent's id: the session it belongs to.
    pub roots: HashMap<String, String>,
    /// The user's machines, this one first, as the sidebar marks them; empty while this machine
    /// is alone, when no row is marked.
    pub homes: Vec<Home>,
    /// The name of the machine this was read from, once there is another machine: this one, or the
    /// one in front.
    pub this_machine: Option<String>,
    /// The bots of every machine, as `bot.list` gives them (`docs/bots.md`): the sidebar's Bots
    /// section.
    pub bots: Vec<Bot>,
    /// When the read of `bots` began: what the daemon answered before then is in it. `None` when
    /// they are not what it says now.
    pub bots_read_at: Option<std::time::Instant>,
    /// What each project's routines hold for the user (#1893), by machine: `None` for the one
    /// this was read from. The sidebar says nothing of it (#2111).
    pub routines: Vec<Routines>,
    /// The usage limits two or more of its sessions and bots wait on, each said once for them all
    /// ([`Snapshot::gather_limits`]).
    pub limits: Vec<AccountLine>,
}

/// What a project's routines hold on one machine: its runs under way, its results not opened.
#[derive(Clone, Debug, PartialEq)]
pub struct Routines {
    /// `None` for the machine the snapshot was read from.
    pub machine: Option<String>,
    pub project: String,
    pub waiting: flottille_core::routine::Waiting,
}

/// A bot, as its row and its page draw it.
#[derive(Clone, Debug, PartialEq)]
pub struct Bot {
    pub id: String,
    pub name: String,
    pub role: String,
    pub look: BotLook,
    /// What its face wears, or wore when its look is none now: read with `bot.show`.
    pub worn: Option<crate::face::Style>,
    /// Its machine takes a part of a face alone; one of before takes a whole one only.
    pub takes_parts: bool,
    /// `working`, `at_rest` or `offline`.
    pub state: String,
    /// What its face shows, as its daemon says it (`expression`): the one answer of every client.
    /// `None` for a bot of a machine of before, which says none: its face is then given by its
    /// state and whether something of it waits for the user ([`crate::bots::face_of`]).
    pub expression: Option<String>,
    /// When the message its face says is not seen came, in ms after the epoch.
    pub unread_since: Option<u64>,
    /// The last thing it said to the user; `None` for a bot that said nothing, and for one of a
    /// machine of before.
    pub last: Option<LastSaid>,
    pub mode: String,
    /// Its scope (`docs/bots.md`, "Its scope"): `None` for all projects, else the projects it
    /// covers. A light list of another machine says none, read with `bot.show` when its settings
    /// open.
    pub scope: Option<Vec<String>>,
    /// Its machine when it is another; `None` for the one read.
    pub machine: Option<String>,
    pub default: bool,
    /// The model it runs on; `None` for its provider's default.
    pub bot_model: Option<String>,
    pub sessions_model: Option<String>,
    pub helpers_model: Option<String>,
    /// The provider it runs on, as its settings say it; `None` for a machine of before, which takes
    /// none.
    pub bot_provider: Option<String>,
    /// The providers of what it launches; `None` for the bot's own.
    pub sessions_provider: Option<String>,
    pub helpers_provider: Option<String>,
    /// The effort of each model; `None` for the model's own.
    pub bot_effort: Option<String>,
    pub sessions_effort: Option<String>,
    pub helpers_effort: Option<String>,
    /// The models it may use for its sessions and for its helpers, as its machine says them
    /// (`docs/bots.md`, "The models it may use"); `None` for a machine of before, which keeps none.
    pub sessions_models: Option<Vec<Value>>,
    pub helpers_models: Option<Vec<Value>>,
    /// Its helpers follow the list of its sessions.
    pub helpers_as_sessions: bool,
    /// The days after which a task of its that has not moved wakes it.
    pub stale_days: u32,
    /// Its page shows its work beside what it tells (`docs/bots.md`, "What the user sees").
    pub show_work: bool,
    /// The size of its context, in tokens, past which it compacts at rest.
    pub ceiling: u64,
    /// Set apart from the user's other bots: it writes to none and takes no message of theirs.
    pub apart: bool,
    /// It waits for its account's usage limit to be over.
    pub quota: Option<Wait>,
    /// The account its settings name; `None` for the active one.
    pub account: Option<String>,
    /// What its settings offer for it, read with `bot.show`: empty while there is nothing to choose.
    pub accounts: Vec<flottille_protocol::accounts::Offered>,
    /// The same on each provider of its machine, by the provider's name.
    pub accounts_on: HashMap<String, Vec<flottille_protocol::accounts::Offered>>,
    /// What it runs on now, which what its settings say may not be yet: `None` until `bot.show`
    /// says it, and for a machine of before.
    pub runs_on: Option<BotRunsOn>,
}

/// The last thing a bot said to the user: its first words, plain, and when, in ms after the epoch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LastSaid {
    pub text: String,
    pub at: u64,
}

impl LastSaid {
    pub fn of(value: &Value) -> Option<LastSaid> {
        Some(LastSaid {
            text: value["text"].as_str()?.to_owned(),
            at: value["at"].as_u64()?,
        })
    }
}

/// What a bot runs on now: its provider, and the model and the effort once they are known.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BotRunsOn {
    pub provider: String,
    pub model: Option<String>,
    pub effort: Option<String>,
}

/// What a bot's avatar is.
#[derive(Clone, Debug, PartialEq)]
pub enum BotLook {
    /// `#rrggbb`.
    Colour(String),
    /// An icon of the kit by its name, on its colour (a name of `FACE_COLOURS`; `None` for an
    /// icon kept before it had one, on grey).
    Icon {
        name: String,
        colour: Option<String>,
    },
    /// Read with `bot.show`.
    Picture,
    /// A face: its head and its colour, by the names of `flottille_core::bot::FACE_HEADS` and
    /// `FACE_COLOURS`, with a mouth or not, and what tells it from another.
    Face {
        head: String,
        colour: String,
        mouth: bool,
        style: crate::face::Style,
    },
}

impl Bot {
    pub fn of(value: &Value) -> Option<Bot> {
        let text = |key: &str| value[key].as_str().map(str::to_owned);
        let look = &value["look"];
        let look = if let Some(colour) = look["colour"].as_str() {
            BotLook::Colour(colour.to_owned())
        } else if let Some(icon) = look["icon"].as_str() {
            BotLook::Icon {
                name: icon.to_owned(),
                colour: None,
            }
        } else if let Some(icon) = look["icon"]["name"].as_str() {
            BotLook::Icon {
                name: icon.to_owned(),
                colour: look["icon"]["colour"].as_str().map(str::to_owned),
            }
        } else if look.get("picture").is_some() {
            BotLook::Picture
        } else if let (Some(head), Some(colour)) = (
            look["face"]["head"].as_str(),
            look["face"]["colour"].as_str(),
        ) {
            BotLook::Face {
                head: head.to_owned(),
                colour: colour.to_owned(),
                mouth: look["face"]["mouth"] == true,
                style: crate::face::style_of(&look["face"]),
            }
        } else {
            BotLook::Colour("#808080".to_owned())
        };
        Some(Bot {
            id: text("id")?,
            name: text("name")?,
            role: text("role").unwrap_or_default(),
            look,
            takes_parts: value.get("worn").is_some(),
            worn: value["worn"]["temper"]
                .is_string()
                .then(|| crate::face::style_of(&value["worn"])),
            state: text("state").unwrap_or_else(|| "at_rest".to_owned()),
            expression: text("expression"),
            unread_since: value["unread_since"].as_u64(),
            last: LastSaid::of(&value["last"]),
            mode: text("mode").unwrap_or_default(),
            scope: match &value["scope"] {
                Value::String(all) if all == "all" => None,
                Value::Array(projects) => Some(
                    projects
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect(),
                ),
                _ => None,
            },
            machine: text("machine"),
            default: value["default"] == true,
            bot_model: value["models"]["bot"].as_str().map(str::to_owned),
            sessions_model: value["models"]["sessions"].as_str().map(str::to_owned),
            helpers_model: value["models"]["helpers"].as_str().map(str::to_owned),
            bot_provider: value["models"]["bot_provider"].as_str().map(str::to_owned),
            sessions_provider: value["models"]["sessions_provider"]
                .as_str()
                .map(str::to_owned),
            helpers_provider: value["models"]["helpers_provider"]
                .as_str()
                .map(str::to_owned),
            bot_effort: value["models"]["bot_effort"].as_str().map(str::to_owned),
            sessions_effort: value["models"]["sessions_effort"]
                .as_str()
                .map(str::to_owned),
            helpers_effort: value["models"]["helpers_effort"]
                .as_str()
                .map(str::to_owned),
            sessions_models: value["models"]["sessions_models"].as_array().cloned(),
            helpers_models: value["models"]["helpers_models"].as_array().cloned(),
            helpers_as_sessions: value["models"]["helpers_as_sessions"] == true,
            // A light list of another machine says none: the default, until `bot.show` reads it.
            stale_days: value["stale_days"]
                .as_u64()
                .and_then(|days| u32::try_from(days).ok())
                .unwrap_or(flottille_core::bot::STALE_DAYS),
            show_work: value["show_work"] == true,
            ceiling: value["ceiling"]
                .as_u64()
                .unwrap_or(flottille_core::bot::CEILING),
            apart: value["apart"] == true,
            quota: Wait::of(&value["quota"]),
            account: text("account"),
            accounts: flottille_protocol::accounts::Offered::list(value),
            accounts_on: value["accounts_by_provider"]
                .as_object()
                .into_iter()
                .flat_map(|by_provider| by_provider.keys())
                .map(|provider| {
                    let on = flottille_protocol::accounts::Offered::on_provider(value, provider);
                    (provider.clone(), on)
                })
                .collect(),
            runs_on: value["runs_on"]["provider"]
                .as_str()
                .map(|provider| BotRunsOn {
                    provider: provider.to_owned(),
                    model: value["runs_on"]["model"].as_str().map(str::to_owned),
                    effort: value["runs_on"]["effort"].as_str().map(str::to_owned),
                }),
        })
    }

    /// What it is doing, in the words its row and its page say (#2042): off while its machine
    /// is, then needing the user while one of its questions or a held request waits for them
    /// (`needs_you`) or a session it launched needs them, then working in its own turn or while a
    /// session it launched works, else idle.
    pub fn status(&self, needs_you: bool, launched: Launched) -> BotStatus {
        match (self.state.as_str(), &self.machine) {
            ("offline", machine) => BotStatus::Off(machine.clone()),
            _ if needs_you || launched.needs_you => BotStatus::NeedsYou,
            ("working", _) => BotStatus::Working,
            _ if launched.working => BotStatus::Working,
            _ => BotStatus::Idle,
        }
    }

    /// Whether the machine it runs on, another, is off.
    pub fn off(&self) -> bool {
        self.state == "offline" && self.machine.is_some()
    }
}

/// What a bot is doing, said once (#2112): by its face, or by its row's mark; its page's header
/// names its machine while it is off.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BotStatus {
    Working,
    Idle,
    NeedsYou,
    /// Its machine, another, is off (`server is off`); `None`: it is offline here.
    Off(Option<String>),
}

/// What the sessions a bot launched say of it: how many are open, whether one works and whether
/// one needs the user.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Launched {
    pub open: usize,
    pub working: bool,
    pub needs_you: bool,
}

impl Launched {
    /// Its bot's row's second line: how many of its sessions are open (`2 sessions`), none at
    /// none.
    pub fn said(&self) -> Option<String> {
        match self.open {
            0 => None,
            1 => Some("1 session".to_owned()),
            n => Some(format!("{n} sessions")),
        }
    }
}

impl Snapshot {
    /// What the sessions the bot `id` launched say, on every machine: those that ended are not
    /// counted, nor are the runs of its routines, which have no line.
    pub fn launched_by_bot(&self, id: &str) -> Launched {
        self.sessions
            .iter()
            .chain(&self.elsewhere)
            .filter(|session| session.bot.as_deref() == Some(id) && !session.ended)
            .fold(Launched::default(), |launched, session| Launched {
                open: launched.open + usize::from(!session.routine),
                working: launched.working || session.mark == Some(AgentState::Running),
                needs_you: launched.needs_you || session.mark == Some(AgentState::NeedsYou),
            })
    }

    /// Says each usage limit two or more of the sessions and the bots wait on in one line, for them
    /// all: their rows keep their mark alone. One that waits alone says it on its own.
    pub fn gather_limits(&mut self, clock: &Clock) {
        let sessions = self.sessions.iter().chain(&self.elsewhere);
        let sessions = sessions.filter(|session| !session.ended && !session.child);
        let waiters: Vec<Waiter> = sessions
            .filter_map(|session| Some((session.quota.as_ref()?, None)))
            .chain(
                self.bots
                    .iter()
                    .filter_map(|bot| Some((bot.quota.as_ref()?, Some(bot.name.as_str())))),
            )
            .map(|(wait, bot)| Waiter { wait, bot })
            .collect();
        self.limits = usage_limits::account_lines(&waiters, clock);
        for session in self.sessions.iter_mut().chain(&mut self.elsewhere) {
            if session.mark == Some(AgentState::Waiting)
                && let Some(wait) = &session.quota
            {
                session.mark_said = wait.said(clock);
                session.waits = match usage_limits::gathered(&self.limits, wait) {
                    true => String::new(),
                    false => wait.row(clock),
                };
            }
        }
    }

    /// What the row of `bot` says of its wait at a usage limit, while no line says it for several.
    pub fn bot_waits(&self, bot: &Bot, clock: &Clock) -> Option<String> {
        let wait = bot.quota.as_ref().filter(|_| !bot.off())?;
        (!usage_limits::gathered(&self.limits, wait)).then(|| wait.row(clock))
    }

    /// Takes the bots as `bot.list` answered them.
    pub fn set_bots(&mut self, answer: &Value) {
        self.bots = list(answer, "bots").iter().filter_map(Bot::of).collect();
    }

    /// The bot of this id.
    pub fn bot(&self, id: &str) -> Option<&Bot> {
        self.bots.iter().find(|bot| bot.id == id)
    }

    /// The bot whose conversation `session` is, as a notification names it: of this machine
    /// (`machine` none) by its id, of another by its id there (`a1@server`).
    pub fn bot_of_session(&self, machine: Option<&str>, session: &str) -> Option<&Bot> {
        self.bots
            .iter()
            .find(|bot| match (machine, bot.machine.as_deref()) {
                (None, None) => bot.id == session,
                (Some(machine), Some(its)) => {
                    machine == its && session == elsewhere_id(machine, &bot.id)
                }
                _ => false,
            })
    }

    /// The bot whose page the notification of `kind` about `session` opens: the bot's own, or that
    /// of the run of its routine, which has no line of its own (#2767). A question is answered on
    /// the page of who asks it.
    pub fn bot_told_of(&self, machine: Option<&str>, session: &str, kind: &str) -> Option<&Bot> {
        self.bot_of_session(machine, session).or_else(|| {
            let mut rows = self.sessions.iter().chain(&self.elsewhere);
            let run = rows.find(|row| row.id == session && kind != "question")?;
            self.carried_by(run)
        })
    }
}

/// The order of the sessions that live: the later last exchange first, then the newest.
fn by_last_exchange(a: &Session, b: &Session) -> std::cmp::Ordering {
    (b.exchanged_at, b.created_at)
        .cmp(&(a.exchanged_at, a.created_at))
        .then(a.id.cmp(&b.id))
}

/// A project with no settings file that the daemon still holds something of.
#[derive(Clone, Debug, PartialEq)]
pub struct Unconfigured {
    pub name: String,
    /// How many live sessions and how many workspaces it holds.
    pub sessions: usize,
    pub workspaces: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Project {
    pub name: String,
    pub folder: String,
    /// Its repositories' paths, `.` for the folder itself.
    pub repositories: Vec<String>,
    /// The repositories a workspace takes by default; all of them when none.
    pub default_repositories: Option<Vec<String>>,
    /// Its setup, whose steps a new workspace chooses (`docs/projects.md`, "The setup").
    pub setup: Vec<flottille_core::project::SetupStep>,
    /// Its workspaces by name; `main`, the project folder, is always there and not listed.
    pub workspaces: Vec<String>,
    /// The provider and the model its file gives its agents, when it gives them.
    pub provider: Option<String>,
    pub model: Option<String>,
    /// How many commands its agents run now: the tree shows an icon while there is one.
    pub commands: usize,
    /// It declares a tracker: its page has a Progress tab.
    pub tracked: bool,
    /// The machines that have it, this one first: empty while this machine is alone.
    pub homes: Vec<Home>,
    /// The machine that tells it from a project of the same name it does not match (another
    /// repository): the row says its name in small after the project's.
    pub apart: Option<String>,
}

impl Project {
    /// What the row says: the name, without what tells it apart from another of the same name.
    pub fn title(&self) -> &str {
        match &self.apart {
            Some(machine) => self
                .name
                .strip_suffix(&format!("@{machine}"))
                .unwrap_or(&self.name),
            None => &self.name,
        }
    }

    /// The name the machine `machine` (`None`: this one) has this row's project by, as the
    /// sidebar grouped it (#1410); `None` when the row does not mark that machine. A row of a
    /// machine alone, which marks none, is this machine's project of its name.
    pub fn name_on(&self, machine: Option<&str>) -> Option<&str> {
        if self.homes.is_empty() {
            return machine.is_none().then_some(self.name.as_str());
        }
        self.homes
            .iter()
            .find(|home| match machine {
                None => home.here,
                Some(machine) => home.machine == machine,
            })
            .map(|home| home.project.as_str())
    }

    /// Whether every machine that has it is off: its row is greyed.
    pub fn offline(&self) -> bool {
        !self.homes.is_empty() && self.homes.iter().all(|home| home.offline)
    }
}

/// A machine as the sidebar marks it (`docs/design.md` §10): its icon in its colour, its name and
/// its state.
#[derive(Clone, Debug, PartialEq)]
pub struct Home {
    pub machine: String,
    /// The machine whose window this is.
    pub here: bool,
    /// The icon and the colour its member signs, as words (`server`, `teal`).
    pub icon: String,
    pub colour: String,
    /// `online`, `offline since 14:02`, `needs an update`.
    pub state: String,
    /// Not online: its projects are greyed.
    pub offline: bool,
    /// In a project's row, the name this machine has the row's project by (#1410): the one the
    /// sidebar grouped, which a switch to this machine opens. Empty in the list of the machines.
    pub project: String,
}

impl Home {
    /// What hovering its mark says: `server · offline since 14:02`.
    pub fn said(&self) -> String {
        match self.here {
            true => format!("{} · this machine", self.machine),
            false => format!("{} · {}", self.machine, self.state),
        }
    }

    /// The badge its mark carries: the shape of its state.
    pub fn presence(&self) -> gpui_design_system::MachineState {
        match self.here {
            true => gpui_design_system::MachineState::Here,
            false => presence(&self.state),
        }
    }

    fn of(machines: &crate::machines::Machines, name: &str, here: bool) -> Home {
        let (icon, colour) = machines
            .members
            .iter()
            .find(|member| member.name == name)
            .map_or_else(
                || ("desktop".to_owned(), "grey".to_owned()),
                crate::machines::Member::look,
            );
        let seen = machines.machine(name).filter(|_| !here);
        Home {
            machine: name.to_owned(),
            here,
            icon,
            colour,
            state: seen.map_or_else(|| "online".to_owned(), |machine| machine.state_words()),
            offline: seen.is_some_and(|machine| !machine.online()),
            project: String::new(),
        }
    }
}

/// The shape of a machine's state as its words say it (`online`, `offline since 14:02`, `needs an
/// update`): any other word is a state this machine cannot vouch for.
pub fn presence(state: &str) -> gpui_design_system::MachineState {
    use gpui_design_system::MachineState;
    match state {
        "online" => MachineState::Online,
        "needs an update" => MachineState::Update,
        state if state.starts_with("offline") => MachineState::Offline,
        _ => MachineState::Unknown,
    }
}

/// The projects `machine` says it has: this machine's own, or the ones it last listed.
fn held_by<'a>(
    machines: &'a crate::machines::Machines,
    this: &str,
    machine: &str,
) -> &'a [crate::machines::MachineProject] {
    match machine == this {
        true => machines.lists.this_projects.as_slice(),
        false => machines
            .lists
            .projects
            .iter()
            .find(|(name, _)| name == machine)
            .map_or(&[][..], |(_, held)| held.as_slice()),
    }
}

/// The project of each session `machine` lists.
fn listed_by<'a>(
    machines: &'a crate::machines::Machines,
    this: &str,
    machine: &str,
) -> Vec<&'a str> {
    let sessions = match machine == this {
        true => machines.lists.this.as_slice(),
        false => machines
            .lists
            .machines
            .iter()
            .find(|(name, _)| name == machine)
            .map_or(&[][..], |(_, listed)| listed.as_slice()),
    };
    sessions.iter().map(|s| s.project.as_str()).collect()
}

/// One row of the projects' list: a project and the machines that have it.
struct Group {
    key: String,
    identity: crate::machines::Identity,
    /// The machines that have it, each with the name it has it by.
    machines: Vec<(String, String)>,
    /// The name this machine's own project goes by in it, when this machine has it.
    own: Option<String>,
    /// The machine that has a project of this name which this is not.
    apart: Option<String>,
}

/// A workspace as its place on the project page shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Workspace {
    pub project: String,
    pub name: String,
    pub branch: String,
    /// Its folder, opened in the user's editor.
    pub folder: String,
    /// The base branches its repositories started from, each once, in order.
    pub bases: Vec<String>,
    pub repositories: Vec<String>,
    pub preparation: Preparation,
    /// Each step of its preparation, in order.
    pub steps: Vec<SetupLine>,
    /// When it was made, in milliseconds since the Unix epoch: the project page lists the newest
    /// first.
    pub created_at: u64,
    /// From its creation to the end of its last step, once it is ready: what the setup block
    /// says it took (the wall clock's timestamps, the daemon's own total being the same span).
    pub total_ms: Option<u64>,
    /// What its making took, for a ready workspace to unfold: the reach of each repository's
    /// remote, then every step with its time, the checkouts the setup's list drops included.
    pub made: Vec<SetupLine>,
    /// Its teardown steps, which its removal's confirmation offers.
    pub teardown: Vec<crate::teardown::TeardownBox>,
    /// Its removal waits for its disk, which is not mounted.
    pub waits_for_disk: bool,
}

/// One step of a workspace's preparation, as its place lists it: "Run `pnpm install`".
#[derive(Clone, Debug, PartialEq)]
pub struct SetupLine {
    /// Its place in the preparation: the same step keeps it while the list changes.
    pub position: u32,
    pub verb: String,
    /// Whether it runs a command: only such a step has an output to open.
    pub runs: bool,
    /// What it acts on, in the mono face.
    pub object: Option<String>,
    pub state: StepState,
    /// Milliseconds since the Unix epoch.
    pub started_at: Option<u64>,
    pub ended_at: Option<u64>,
    /// How long it took, as the daemon measured it on a monotonic clock, once it ended.
    pub duration_ms: Option<u64>,
}

impl SetupLine {
    fn of(step: &Step) -> SetupLine {
        let place = step.repository.clone().unwrap_or_else(|| ".".into());
        let (verb, object) = match &step.action {
            Action::Worktree => ("Check out", Some(place)),
            Action::Copy { globs } => ("Copy", Some(globs.join(" "))),
            Action::Link { path } => ("Link", Some(path.clone())),
            Action::RootEntries { .. } => ("Link the project folder's entries", None),
            Action::Run {
                task: Some(task), ..
            } => ("Run task", Some(task.clone())),
            Action::Run { line, .. } => ("Run", Some(line.clone())),
        };
        SetupLine {
            position: step.position,
            verb: verb.to_owned(),
            runs: matches!(step.action, Action::Run { .. }),
            object,
            state: step.state,
            started_at: step.started_at,
            ended_at: step.ended_at,
            duration_ms: step.duration_ms,
        }
    }
}

/// What a workspace's making took, line by line: the reach of each repository's remote when it
/// was timed, then every step. A fetch that failed says so; a workspace made before the times
/// were kept has no fetch line and steps without a time.
fn made(record: &Record) -> Vec<SetupLine> {
    let fetches = record.repositories.iter().filter_map(|worktree| {
        let fetch = worktree.base.fetch.as_ref()?;
        let failed = fetch.outcome == FetchOutcome::Failed;
        Some(SetupLine {
            position: 0,
            verb: if failed { "Fetch failed" } else { "Fetch" }.to_owned(),
            runs: false,
            object: Some(worktree.path.clone()),
            state: if failed {
                StepState::Failed
            } else {
                StepState::Done
            },
            started_at: Some(fetch.started_at),
            ended_at: None,
            duration_ms: Some(fetch.duration_ms),
        })
    });
    fetches
        .chain(record.steps.iter().map(SetupLine::of))
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
pub enum Preparation {
    /// `done` of `total` steps are over, and what the next one does.
    Preparing {
        done: usize,
        total: usize,
        doing: String,
    },
    /// What the failed step was doing, and its last lines, masked by the daemon.
    Failed {
        doing: String,
        output: String,
    },
    Ready,
}

impl Workspace {
    fn of(record: &Record) -> Workspace {
        let mut bases: Vec<String> = Vec::new();
        for worktree in &record.repositories {
            if !bases.contains(&worktree.base.branch) {
                bases.push(worktree.base.branch.clone());
            }
        }
        let failed = record
            .steps
            .iter()
            .find(|step| step.state == StepState::Failed);
        let next = record
            .steps
            .iter()
            .find(|step| matches!(step.state, StepState::Pending | StepState::Running));
        let preparation = match (failed, next) {
            (Some(step), _) => Preparation::Failed {
                doing: step
                    .failure
                    .as_ref()
                    .map_or_else(|| step.doing(), |failure| failure.doing.clone()),
                output: step
                    .failure
                    .as_ref()
                    .map(|failure| failure.output.clone())
                    .unwrap_or_default(),
            },
            (None, Some(step)) => Preparation::Preparing {
                done: record
                    .steps
                    .iter()
                    .filter(|step| matches!(step.state, StepState::Done | StepState::Skipped))
                    .count(),
                total: record.steps.len(),
                doing: step.doing(),
            },
            (None, None) => Preparation::Ready,
        };
        let ready = preparation == Preparation::Ready;
        let total_ms = match ready {
            true => record
                .steps
                .iter()
                .filter_map(|step| step.ended_at)
                .max()
                .map(|ended| ended.saturating_sub(record.created_at)),
            false => None,
        };
        Workspace {
            project: record.project.clone(),
            name: record.name.clone(),
            branch: record.branch.clone(),
            folder: record.folder.display().to_string(),
            bases,
            repositories: record
                .repositories
                .iter()
                .map(|worktree| worktree.path.clone())
                .collect(),
            preparation,
            // A checkout done is not part of the setup the project declares: it leaves the list.
            steps: record
                .steps
                .iter()
                .filter(|step| {
                    !matches!(step.action, Action::Worktree)
                        || !matches!(step.state, StepState::Done | StepState::Skipped)
                })
                .map(SetupLine::of)
                .collect(),
            created_at: record.created_at,
            total_ms,
            made: if ready { made(record) } else { Vec::new() },
            teardown: crate::teardown::TeardownBox::of(&record.teardown),
            waits_for_disk: record.waits_for_disk,
        }
    }
}

/// Where a session works: `None` for the project folder (`main`), else a workspace.
pub type Place = Option<String>;

/// A root agent and every agent it launched.
#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    /// The root agent's id.
    pub id: String,
    pub project: String,
    pub place: Place,
    pub title: String,
    /// `Running`, `NeedsYou`, or `Waiting` (between turns, for what happens outside); `None` for
    /// a session at rest.
    pub mark: Option<AgentState>,
    /// What its mark means, in words, for its tooltip: `Needs you: a permission`, `Running`,
    /// `Waiting: checks of #1`; empty without a mark.
    pub mark_said: String,
    /// What a waiting session waits for, in a few words, for its row's second line:
    /// `waits for checks of #1`, `resumes Sun 27 Dec, 13:00`; empty unless it waits.
    pub waits: String,
    /// What it needs of the user, when its mark says it does and this machine knows what:
    /// `a permission`, `a question`.
    pub needs: Option<&'static str>,
    /// How many agents its tree holds, the root included.
    pub agents: usize,
    /// How many of them have not ended: what ending the session ends.
    pub live: usize,
    /// Its root can be started again on its own session (`agent.resume`).
    pub resumable: bool,
    /// The user keeps it open: it is never closed for inactivity (`agent.pin`).
    pub pinned: bool,
    /// Its root ended or failed: the left tree lists it in its project's "Ended" group.
    pub ended: bool,
    /// The last sign of activity of its tree, in milliseconds since the Unix epoch.
    pub active_at: u64,
    /// Its last exchange: the later of the last message the user gave its root and the end of its
    /// root's last turn, its creation before either. The sidebar sorts by it: work done during a
    /// turn never moves a row.
    pub exchanged_at: u64,
    /// When its root ended, in milliseconds since the Unix epoch: its last sign of activity for a
    /// root that is not over, or whose end was not recorded. The "Ended" group sorts by it.
    pub ended_at: u64,
    pub created_at: u64,
    /// How many commands the agents of its tree run now.
    pub commands: usize,
    /// How many browsers its agents drive are open (#1691): a globe on its row.
    pub browsers: usize,
    /// The agent that started it for the user, by the name it goes by: `None` for a session the
    /// user started. Its title stays the first line of its brief.
    pub started_by: Option<String>,
    /// The agent that leads it, by the name it goes by: `None` for a session no agent leads (one
    /// handed to the user, or detached from its pilot).
    pub led_by: Option<String>,
    /// What its root agent runs on, its model and effort by name, as the daemon names them.
    pub runs: String,
    /// The session of the agent that leads it, whose row it sits under.
    pub pilot: Option<String>,
    /// Whether the agent that leads it works in another project: its row sits among its own
    /// project's and names it.
    pub led_from_elsewhere: bool,
    /// It runs on another machine, started by an agent of this one: its row sits under its
    /// pilot's, and opening it shows that machine.
    pub elsewhere: Option<Elsewhere>,
    /// The machine it runs on, when it is not this one: its row carries the machine's name.
    pub tag: Option<String>,
    /// Its root is a child an agent of another machine launched here, that agent by name
    /// (`agent b1 of pc`): only that agent writes to it, never the user.
    pub child_of: Option<String>,
    /// A child its pilot's tree launched on another machine: its row sits under its pilot's, but
    /// it is no session its pilot leads.
    pub child: bool,
    /// At rest, it waits on a person, as the daemon derives it (`blocked`); `None` otherwise.
    pub blocked: Option<Blocked>,
    /// It waits for its account's usage limit to be over.
    pub quota: Option<Wait>,
    /// Where it may run, the one it is on first: empty while there is no choice.
    pub places: Vec<Room>,
    /// What it is about, as the daemon derives it: `None` while it held nothing.
    pub subject: Option<Subject>,
    /// The last run it followed ended red, as its tree's line says it (`run`).
    pub run_red: bool,
    /// The user named it (Rename…): its title stays on its row's first line.
    pub renamed: bool,
    /// How many launches of led sessions its root asked wait for the user's approval: each needs
    /// the user in its summary.
    pub held: usize,
    /// Its own mark and its words, while it carries a launch's (`Snapshot::carry_launched`):
    /// carrying again starts from them, never from what it carried.
    pub own_mark: Option<(Option<AgentState>, String)>,
    /// For a child an agent of another machine launched here: that agent, whose Agents panel
    /// holds it once its row is known (#1537).
    pub launcher: Option<Launcher>,
    /// It is a routine's run the user did not write to (#1893): it lives in its project's
    /// Routines tab, no row of theirs unless it needs them (`Snapshot::kept_by_routine`).
    pub routine: bool,
    /// The bot that leads it, of any machine (`docs/bots.md`, "The sessions it launches"): its
    /// only mark, the bot's avatar on its row. Such a session is the user's, in the sidebar like
    /// any, with no pilot's row to sit under and nothing more said of who leads it.
    pub bot: Option<String>,
}

impl Session {
    /// The row as it is shown when a bot leads it: the user's own, with no pilot's row to sit
    /// under and no `led by` or `started by` said of it (`docs/bots.md`, "The sessions it
    /// launches"); its bot's avatar is its only mark.
    fn led_by_bot(mut self) -> Session {
        if self.bot.is_some() {
            self.started_by = None;
            self.led_by = None;
            self.pilot = None;
            self.led_from_elsewhere = false;
        }
        self
    }
}

/// The agent of another machine that launched a child here.
#[derive(Clone, Debug, PartialEq)]
pub struct Launcher {
    pub machine: String,
    /// The root of its tree there, whose page lists the child.
    pub session: String,
    /// Its id there: the child's row sits under its own in that page.
    pub agent: String,
}

/// What [`Snapshot::carry_launched`] reads of a session: its id, its launcher's session, its
/// mark, what it needs of the user and its title.
type MarkOf = (
    String,
    Option<String>,
    Option<AgentState>,
    Option<&'static str>,
    String,
);

/// Whether a request of `approval.list` is a held launch of a led session.
fn is_held_launch(request: &Value) -> bool {
    request["tool"] == "agent_launch" && request["call"]["kind"] == "led"
}

/// Whom a session blocked by someone else, or a bot's task, waits on, what for and since when.
#[derive(Clone, Debug, PartialEq)]
pub struct Blocked {
    /// The people, by the names the forge or the tracker gives them.
    pub by: Vec<String>,
    /// What for, in words: `review of #123`, `ticket SHOP-12`.
    pub why: String,
    /// What it waits on, as the daemon says it as data; none from a daemon of before.
    pub on: Option<WaitOn>,
    /// Since when, in milliseconds since the Unix epoch.
    pub since: u64,
}

/// What a blocked session waits on.
#[derive(Clone, Debug, PartialEq)]
pub enum WaitOn {
    /// The review of a pull request: its number, and its repository's path in the project (#12
    /// of another repository is not it); none from a daemon of before, then the number alone.
    PullRequest {
        repository: Option<String>,
        number: u64,
    },
    /// A ticket assigned to someone else, by its key as the tracker says it (`#5`, `SHOP-12`).
    Ticket(String),
}

impl Blocked {
    pub(crate) fn of(value: &Value) -> Option<Blocked> {
        let by: Vec<String> = value["by"]
            .as_array()?
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
        (!by.is_empty()).then(|| Blocked {
            by,
            why: value["why"].as_str().unwrap_or_default().to_owned(),
            on: match value["on"]["kind"].as_str() {
                Some("pull_request") => {
                    value["on"]["number"]
                        .as_u64()
                        .map(|number| WaitOn::PullRequest {
                            repository: value["on"]["repository"].as_str().map(str::to_owned),
                            number,
                        })
                }
                Some("ticket") => value["on"]["key"]
                    .as_str()
                    .map(|key| WaitOn::Ticket(key.to_owned())),
                _ => None,
            },
            since: value["since"].as_u64().unwrap_or_default(),
        })
    }

    /// Who, as a row's line says them: `Maya`, `Maya and Noor`, `Maya, Noor and Sam`.
    pub fn who(&self) -> String {
        flottille_protocol::words::waited_for(&self.by)
    }

    /// The row's second line: `waits for Maya · review of #123`.
    pub fn line(&self) -> String {
        flottille_protocol::words::waits_said(&self.by, &self.why)
    }
}

/// What a session is about (`docs/design.md` §10, "What a session is about"), as `agent.list`
/// gives it: a ticket, a pull request, or nothing in hand any more.
#[derive(Clone, Debug, PartialEq)]
pub struct Subject {
    /// `ticket`, `pull_request` or `free`.
    pub kind: String,
    /// `SHOP-60`, `#5`, `#12`; `None` when free.
    pub key: Option<String>,
    pub title: Option<String>,
    /// A ticket's page on its tracker, as the items last read it.
    pub url: Option<String>,
    /// Where it comes from, in a few words: `the workspace's linked ticket`.
    pub from: String,
    /// What a free session last held: `SHOP-60 done · #117 merged`.
    pub last: Option<String>,
    /// Its pull request, the one it opened or its branch's.
    pub pull: Option<crate::session_link::PullRequest>,
}

pub use flottille_protocol::words::FREE;

impl Subject {
    pub fn of(subject: &Value) -> Option<Subject> {
        let kind = subject["kind"].as_str()?.to_owned();
        let said = |field: &str| subject[field].as_str().map(str::to_owned);
        let pull = &subject["pull_request"];
        Some(Subject {
            kind,
            key: said("key"),
            title: said("title"),
            url: said("url"),
            from: said("from").unwrap_or_default(),
            last: said("last"),
            pull: pull["key"]
                .as_str()
                .and_then(|key| key.trim_start_matches('#').parse().ok())
                .map(|number| crate::session_link::PullRequest {
                    repository: pull["repository"].as_str().unwrap_or_default().to_owned(),
                    number,
                    state: pull["state"].as_str().unwrap_or_default().to_owned(),
                    mark: pull["checks"].as_str().map(str::to_owned),
                    url: pull["url"].as_str().unwrap_or_default().to_owned(),
                }),
        })
    }

    /// The words of its row's first line, the phone's too (`words::subject_line`).
    pub fn line(&self) -> String {
        flottille_protocol::words::subject_line(
            &self.kind,
            self.title.as_deref(),
            self.key.as_deref(),
        )
    }
}

/// The words a session's row says on its first line: what it is about, unless the user named it
/// or it leads others (its second line then sums up what it leads), else its own `title`.
pub fn first_line(subject: Option<&Subject>, renamed: bool, leads: bool, title: &str) -> String {
    match subject.filter(|_| !renamed && !leads) {
        Some(subject) => subject.line(),
        None => title.to_owned(),
    }
}

/// The words a session's page header says: its row's first line by the same rule (#1661), but a
/// session that holds nothing says its own title rather than the row's faint placeholder.
pub fn header_line(subject: Option<&Subject>, renamed: bool, leads: bool, title: &str) -> String {
    match first_line(subject, renamed, leads, title) {
        line if line == FREE && title != FREE => title.to_owned(),
        line => line,
    }
}

/// A session on another machine, as its row under its pilot shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Elsewhere {
    /// The machine it runs on, by name.
    pub machine: String,
    /// Its id on that machine.
    pub agent: String,
    /// Its state as last known: `running`, `waiting`, `reported`, `failed`, `offline since 22:14`.
    pub state: String,
    /// A row of the one list (`docs/remote.md`, "One list of every machine"): the session as its
    /// machine lists it, closed through this machine's daemon; otherwise a session an agent of
    /// this machine started there, under its pilot.
    pub listed: bool,
    /// Its machine is off: the row is greyed and does not open.
    pub offline: bool,
    /// How its machine is drawn, `server in teal`: its icon and its colour, as the member list
    /// signs them; `None` while the list is not read.
    pub look: Option<String>,
    /// A session of this machine, listed while another machine's session is open: opening it
    /// brings this machine back in front.
    pub here: bool,
}

/// The id of the row of the session `agent` of `machine` in this machine's tree: never an id of
/// this machine's.
pub fn elsewhere_id(machine: &str, agent: &str) -> String {
    format!("{agent}@{machine}")
}

/// Whether a session started on another machine is shown under its pilot: a child or a led session
/// while it lives or once it reported. A session handed to the user is theirs, on its machine only.
fn under_its_pilot(launched: &crate::machines::Launched) -> bool {
    launched.kind != "handed"
        && !(launched.state == "ended" && launched.heard.as_deref() != Some("child-report"))
}

/// Whether a child started on another machine ended with its report: an ended child, as one of
/// this machine, and no row of any panel (#1520, #1635).
fn reported(launched: &crate::machines::Launched) -> bool {
    launched.state == "ended" && launched.heard.as_deref() == Some("child-report")
}

/// A session or a child an agent of this machine started on another, as the lists of its pilot's
/// session say it: a row with its machine's icon in the rail's Agents and, for a child, in the
/// sub-agents list.
#[derive(Clone, Debug, PartialEq)]
pub struct RemoteAgent {
    /// The id of its row among the agents of this machine's tree: never an id of this machine's.
    pub key: String,
    pub machine: String,
    /// Its id on its machine.
    pub agent: String,
    /// The agent of this machine that started it.
    pub caller: String,
    /// `child` or `led`.
    pub kind: String,
    pub title: String,
    /// As last known: `running`, `waiting`, `reported`, `failed`, `offline since 22:14`.
    pub state: String,
    pub mark: crate::state::AgentState,
    /// Its machine's icon and colour, as the member list signs them.
    pub icon: String,
    pub colour: String,
    pub offline: bool,
    /// The machine of the agent that launched it, `None` for this one: only a page of that
    /// machine lists it.
    pub from: Option<String>,
    /// It runs on this machine, launched by an agent of another one: it is read here.
    pub here: bool,
}

/// What [`remote_agents`] says now, kept where a page reads it with no read of the shell, which
/// may be updating it.
#[derive(Default)]
pub struct RemoteAgents(pub Vec<RemoteAgent>);

impl gpui_kit::Global for RemoteAgents {}

/// The sessions and the children the agents of this machine started on others, which a session
/// page lists beside its own agents when the agent that started them is one of its tree.
pub fn remote_agents(machines: &crate::machines::Machines) -> Vec<RemoteAgent> {
    use crate::state::AgentState;
    machines
        .launches
        .iter()
        // An agent that ended is in no panel, on any machine: a child that reported has left it,
        // as `launched_here` leaves one that ended.
        .filter(|launched| under_its_pilot(launched) && !reported(launched))
        .map(|launched| {
            let machine = machines.machine(&launched.machine);
            let listed = machines.listed(launched);
            let (state, mark) = last_known(launched, machine, listed, &carried(listed));
            let offline = machine.is_some_and(|machine| !machine.online());
            let mark = match (mark, state.as_str()) {
                (Some(mark), _) => mark,
                (None, "reported") => AgentState::Completed,
                (None, "failed") => AgentState::Failed,
                (None, _) => AgentState::Idle,
            };
            let (icon, colour) = machines
                .members
                .iter()
                .find(|member| member.name == launched.machine)
                .map_or_else(
                    || ("desktop".to_owned(), "grey".to_owned()),
                    crate::machines::Member::look,
                );
            RemoteAgent {
                key: elsewhere_id(&launched.machine, &launched.agent),
                machine: launched.machine.clone(),
                agent: launched.agent.clone(),
                caller: launched.caller.clone(),
                kind: launched.kind.clone(),
                title: match launched.title.is_empty() {
                    true => format!("agent {}", launched.agent),
                    false => launched.title.clone(),
                },
                state,
                mark,
                icon,
                colour,
                offline,
                from: None,
                here: false,
            }
        })
        .collect()
}

/// The children agents of other machines launched on this one, which live: each is a row of its
/// launcher's page here, as on its launcher's machine (#1537, `docs/remote.md`, "Machines are
/// one"), read on this machine.
pub fn launched_here(
    snapshot: &Snapshot,
    machines: &crate::machines::Machines,
) -> Vec<RemoteAgent> {
    use crate::state::AgentState;
    let Some(this) = machines
        .this
        .clone()
        .or_else(|| snapshot.this_machine.clone())
    else {
        return Vec::new();
    };
    let (icon, colour) = machines
        .members
        .iter()
        .find(|member| member.name == this)
        .map_or_else(
            || ("desktop".to_owned(), "grey".to_owned()),
            crate::machines::Member::look,
        );
    snapshot
        .sessions
        .iter()
        .filter(|session| !session.ended)
        .filter_map(|session| {
            let launcher = session.launcher.as_ref()?;
            let state = match session.mark {
                Some(AgentState::Running) => "running",
                Some(AgentState::NeedsYou) => "needs you",
                Some(AgentState::Waiting) => "waiting",
                _ => "idle",
            };
            Some(RemoteAgent {
                key: session.id.clone(),
                machine: this.clone(),
                agent: session.id.clone(),
                caller: launcher.agent.clone(),
                kind: "child".to_owned(),
                title: session.title.clone(),
                state: state.to_owned(),
                mark: session.mark.unwrap_or(AgentState::Idle),
                icon: icon.clone(),
                colour: colour.clone(),
                offline: false,
                from: Some(launcher.machine.clone()),
                here: true,
            })
        })
        .collect()
}

/// The mark of a session as its machine's light list says its state.
pub(crate) fn listed_mark(state: &str) -> Option<AgentState> {
    match state {
        "running" => Some(AgentState::Running),
        "needs you" => Some(AgentState::NeedsYou),
        "waiting" => Some(AgentState::Waiting),
        _ => None,
    }
}

/// The state of a session started on another machine as last known here, in words, and its mark:
/// the state its machine lists it in (`listed`), else what it last told here, unless that machine
/// is off now. `there` is what its ghost says of it.
fn last_known(
    launched: &crate::machines::Launched,
    machine: Option<&crate::machines::Machine>,
    listed: Option<&crate::machines::Listed>,
    there: &Carried,
) -> (String, Option<AgentState>) {
    if let Some(machine) = machine.filter(|machine| !machine.online()) {
        return (machine.state_words(), None);
    }
    // Nothing said here yet, in a project made for it: the row cannot tell that machine's setup
    // from its first turn, which its list says `running` (or `idle` before the turn starts), so
    // only a list that says it asks the user is believed before the first delivery.
    let preparing = launched.heard.is_none() && launched.making.is_some();
    // Held, it waits for the user there: a machine of before lists it idle, which says less.
    let held = launched.state == "held";
    let says_less = |state: &str| match (held, preparing) {
        (true, _) => state == "idle",
        (_, true) => matches!(state, "idle" | "running"),
        _ => false,
    };
    if let Some(listed) = listed.filter(|listed| !says_less(&listed.state)) {
        // Idle in its list, it may wait between turns for what happens outside: its ghost says
        // so, read as a session of this machine is.
        if listed.state == "idle" && there.waiting.is_some() {
            return ("waiting".to_owned(), Some(AgentState::Waiting));
        }
        return (listed.state.clone(), listed_mark(&listed.state));
    }
    // A held launch is `held` until the user's answer there comes back: allowed, it is `started`.
    match launched.heard.as_deref() {
        None if launched.state == "held" => ("needs you".to_owned(), Some(AgentState::NeedsYou)),
        // Nothing heard yet of a project made for it there: that machine is preparing it.
        None => match &launched.making {
            Some(project) => (format!("preparing {project}"), Some(AgentState::Running)),
            None => ("running".to_owned(), Some(AgentState::Running)),
        },
        Some("child-report") => ("reported".to_owned(), None),
        Some("child-failed") => ("failed".to_owned(), None),
        Some(_) => ("waiting".to_owned(), Some(AgentState::Waiting)),
    }
}

/// One notification of the centre the daemon keeps (`notifications.list`, `docs/protocol.md`).
#[derive(Clone, Debug, PartialEq)]
pub struct BellItem {
    /// The daemon's number for it.
    pub id: u64,
    /// `n-<id>`: what its elements are named by.
    pub key: String,
    pub kind: String,
    /// The root agent of the session it belongs to; none for what is no session's.
    pub session: Option<String>,
    /// Why it is there: `Request #3 waits for you`.
    pub label: String,
    /// What about, one line, masked by the daemon.
    pub detail: String,
    pub at: u64,
    pub read: bool,
    /// What it waited for was answered.
    pub resolved: bool,
    /// It waits for the user's answer, rather than tells them of something.
    pub needs_you: bool,
    /// An outside service's incident: its page, which its toast opens with the system's handler.
    pub link: Option<String>,
}

impl BellItem {
    pub fn of(row: &Value) -> Option<BellItem> {
        let id = row["id"].as_u64()?;
        Some(BellItem {
            id,
            key: format!("n-{id}"),
            kind: text(row, "kind"),
            session: row["session"].as_str().map(str::to_owned),
            label: match row["resets_at"].as_u64() {
                Some(at) => flottille_core::provider::reset_retold(&text(row, "title"), at),
                None => text(row, "title"),
            },
            // An agent's text is shown as its words, never its raw Markdown.
            detail: flottille_core::notification::shown(
                row["kind"].as_str().unwrap_or_default(),
                &text(row, "excerpt"),
            ),
            at: number(row, "at"),
            read: !row["read_at"].is_null(),
            resolved: row["resolved"] == true,
            needs_you: row["needs_you"] == true,
            link: row["link"].as_str().map(str::to_owned),
        })
    }

    /// It waits for the user and has not been read.
    pub fn waits(&self) -> bool {
        self.needs_you && !self.read
    }
}

/// Whether a notification of `kind` is said nowhere else in the window, neither by a row nor by a
/// page: a toast says it (#2625).
pub fn said_by_a_toast(kind: &str, session: Option<&str>) -> bool {
    match kind {
        "incident" | "limit" | "dropped" | "unchecked" | "put_back" => true,
        "failure" => session.is_none(),
        _ => false,
    }
}

/// A ticket or a pull request an agent created or changed: what `agent.tool_served` says of a
/// write of `forge` or `tickets` that was done. The session's row says it until the session is
/// opened.
#[derive(Clone, Debug, PartialEq)]
pub struct Forged {
    /// The event's number.
    pub seq: u64,
    pub agent: String,
    /// A ticket's, rather than a pull request's.
    pub ticket: bool,
    /// What was done, in words: `Opened a pull request`.
    pub said: String,
    /// A short excerpt of what it posted: the title, the start of the comment.
    pub excerpt: String,
    pub at: u64,
}

impl Forged {
    /// What an event says was done to a ticket or a pull request, when it says it: the daemon's
    /// reading of it, which is also what its notification says (`flottille_core::notification`).
    pub fn of(event: &flottille_protocol::Event) -> Option<Forged> {
        let forged = flottille_core::notification::forged(event)?;
        Some(Forged {
            seq: event.seq,
            agent: forged.agent,
            ticket: forged.ticket,
            said: forged.said.to_owned(),
            excerpt: forged.excerpt,
            at: event.at,
        })
    }
}

/// Something new in a session that is no ticket nor pull request: an agent said something,
/// reported, or was woken by what it waited for. The session's row says it until it is opened.
#[derive(Clone, Debug, PartialEq)]
pub struct News {
    pub agent: String,
    /// In words, as the row's tooltip finishes `New since you looked:`.
    pub said: &'static str,
}

impl News {
    /// An agent said something: the weakest news.
    pub const MESSAGE: &'static str = "a new message";

    pub fn of(event: &flottille_protocol::Event) -> Option<News> {
        let data = &event.data;
        let said = match event.name.as_str() {
            // The history a load replays was said before.
            "agent.message" if data["replay"] != true => Self::MESSAGE,
            "agent.reported" => "a report",
            "delivery.queued" if data["kind"] == "subscription" => "a subscription woke the agent",
            "session.following_paused" => "it and the agent that started it talk without you",
            _ => return None,
        };
        Some(News {
            agent: data["agent"].as_str()?.to_owned(),
            said,
        })
    }
}

/// A link an agent handed the user (`agent.link_shown`, `docs/events.md`): the window offers it
/// in a toast and in the conversation, and opens it only when the user clicks Open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkShown {
    pub agent: String,
    /// What Open opens: the address, or the file's absolute path.
    pub target: String,
    /// The few words the agent gave.
    pub title: Option<String>,
    /// The address's host, or the file's path in the place.
    pub whence: String,
    /// The number of the event: what names a file to the machine that serves it.
    pub seq: u64,
    /// A folder, opened in the file manager.
    pub folder: bool,
    /// A file a desktop would run: its folder opens with it, never the file.
    pub program: bool,
    /// The machine the file is on, when it is another than its session's.
    pub machine: Option<String>,
}

impl LinkShown {
    pub fn of(event: &flottille_protocol::Event) -> Option<LinkShown> {
        if event.name != "agent.link_shown" {
            return None;
        }
        let data = &event.data;
        let text = |field: &str| data[field].as_str().filter(|text| !text.is_empty());
        Some(LinkShown {
            agent: text("agent")?.to_owned(),
            target: text("target")?.to_owned(),
            title: text("title").map(str::to_owned),
            whence: text("host").or_else(|| text("shown"))?.to_owned(),
            seq: event.seq,
            folder: data["kind"] == "folder",
            program: data["program"] == true,
            machine: text("machine").map(str::to_owned),
        })
    }

    /// What names the link: the title, else where it leads.
    pub fn name(&self) -> &str {
        self.title.as_deref().unwrap_or(&self.whence)
    }
}

/// A notification the daemon rang in the window (`notification.rang`, `docs/events.md`): the
/// window was focused and did not show its session, so the daemon sent no system notification and
/// the window draws a toast of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rang {
    /// The notification's number in the centre of the machine it comes from.
    pub id: u64,
    /// The machine it comes from, `None` for this one: it rang here because the user is here.
    pub machine: Option<String>,
    pub kind: String,
    /// The session it is of, as this window names it: `<id>@<machine>` for another machine's.
    pub session: Option<String>,
    pub title: String,
    pub excerpt: String,
    /// What the daemon says may be answered from it.
    pub offers: Offers,
    /// The request's number, for a request: what Deny and Allow answer.
    pub request: Option<u64>,
    /// The question's number, for a question: what a choice answers.
    pub question: Option<u64>,
    /// The call and why it was held, uncut, when the daemon can say them whole.
    pub whole: Option<String>,
    /// What names the words of the request it says whole: what its Allow is to.
    pub words: Option<String>,
    /// How many notifications the quiet hours or Do not disturb held since the last that rang.
    pub waited: usize,
    /// How many others of the machine it comes from came while this one was off.
    pub missed: usize,
}

impl Rang {
    /// What the toast says under its title: the call whole when the daemon can say it, else the
    /// excerpt, and what waited in the quiet.
    pub fn detail(&self) -> Option<String> {
        let said = self.whole.as_ref().unwrap_or(&self.excerpt);
        let waited = [(self.waited, "quiet"), (self.missed, "away")]
            .into_iter()
            .filter(|(count, _)| *count > 0)
            .map(|(count, why)| format!("{count} new while {why}"))
            .collect::<Vec<_>>();
        let waited = (!waited.is_empty()).then(|| waited.join("\n"));
        match (said.is_empty(), waited) {
            (true, waited) => waited,
            (false, None) => Some(said.clone()),
            (false, Some(waited)) => Some(format!("{said}\n{waited}")),
        }
    }

    pub fn of(event: &flottille_protocol::Event) -> Option<Rang> {
        if event.name != "notification.rang" || event.data["in"] != "window" {
            return None;
        }
        let data = &event.data;
        Some(Rang {
            id: data["id"].as_u64()?,
            machine: data["machine"].as_str().map(str::to_owned),
            kind: data["kind"].as_str().unwrap_or_default().to_owned(),
            session: data["session"].as_str().map(str::to_owned),
            title: data["title"].as_str()?.to_owned(),
            // An agent's text is shown as its words, never its raw Markdown.
            excerpt: flottille_core::notification::shown(
                data["kind"].as_str().unwrap_or_default(),
                data["excerpt"].as_str().unwrap_or_default(),
            ),
            offers: serde_json::from_value(data["offers"].clone()).unwrap_or_default(),
            request: data["request"].as_u64(),
            question: data["question"].as_u64(),
            whole: data["whole"].as_str().map(str::to_owned),
            words: data["words"].as_str().map(str::to_owned),
            waited: data["waited"].as_u64().unwrap_or_default() as usize,
            missed: data["missed"].as_u64().unwrap_or_default() as usize,
        })
    }
}

/// What the daemon answered, the raw results of each method.
pub struct Answers<'a> {
    /// `project.list`
    pub projects: &'a Value,
    /// `workspace.list`
    pub workspaces: &'a Value,
    /// `agent.list`
    pub agents: &'a Value,
    /// `approval.list`
    pub approvals: &'a Value,
    /// `vault.asks`: the requests for a vault entry that wait for the user.
    pub vault_asks: &'a Value,
    /// The roots whose `needs_user` the daemon says is true (`agent.trees`).
    pub needs_user: &'a HashSet<String>,
    /// The first message of each root whose daemon does not say its title, by id.
    pub briefs: &'a HashMap<String, String>,
    /// `run.list`: the commands running.
    pub commands: &'a Value,
    /// `subscription.list`: what the agents wait for outside Flottille.
    pub subscriptions: &'a Value,
}

/// What an agent runs on, as the rail and the sidebar say it: the model and the effort the daemon
/// named (`runs_on` of an agent's summary), never named again here.
pub fn runs_on(runs_on: &Value) -> String {
    let model = runs_on["model"].as_str().unwrap_or_default();
    match runs_on["effort"].as_str() {
        Some(effort) => format!("{model} · {effort}"),
        None => model.to_owned(),
    }
}

fn text(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or_default().to_owned()
}

/// The machine and the id there of the agent of another machine that leads the root `agent`, while
/// it does: it is led by that agent's stand-in (`<agent>@<machine's key>`), which no row is, and
/// its launch from that machine was a led one. Its row goes under that agent's row of the one list.
fn led_across(agent: &Value) -> Option<(String, String)> {
    let from = &agent["launched_from"];
    let by = agent["led_by"].as_str()?;
    let caller = from["agent"].as_str()?;
    (from["kind"] == "led" && by.split_once('@').is_some_and(|(id, _)| id == caller))
        .then(|| (text(from, "machine"), caller.to_owned()))
}

/// The agent of another machine whose child the root `agent` is, by name, from its
/// `launched_from`; `None` for any other root, a session another machine's agent leads included.
/// Such a child has no parent here and is at depth 1 from the moment it is made, before its
/// launch names it.
fn child_of(agent: &Value) -> Option<String> {
    let from = &agent["launched_from"];
    let child = from["kind"] == "child" || number(agent, "depth") > 0;
    child.then(|| match from["kind"] == "child" {
        true => format!("agent {} of {}", text(from, "agent"), text(from, "machine")),
        false => "an agent of another machine".to_owned(),
    })
}

/// The agent of another machine whose child the root `agent` is, from its `launched_from`.
fn launcher_of(agent: &Value) -> Option<Launcher> {
    let from = &agent["launched_from"];
    let session = from["session"]
        .as_str()
        .filter(|_| from["kind"] == "child")?;
    Some(Launcher {
        machine: text(from, "machine"),
        session: session.to_owned(),
        agent: text(from, "agent"),
    })
}

fn number(value: &Value, key: &str) -> u64 {
    value[key].as_u64().unwrap_or(0)
}

fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value[key].as_array().map(Vec::as_slice).unwrap_or_default()
}

/// The title of the session of `root`: the one its daemon says (`shown_title`), else the one its
/// agent or the user gave it, or the one of the launch of another machine that started it, else the
/// first line of its first message; the neutral `agent <id>` while none says what the work is.
fn session_title(root: &Value, id: &str, brief: Option<&String>) -> String {
    // Decided by the daemon, for every client; one of before says nothing.
    if let Some(shown) = root["shown_title"].as_str() {
        return match shown.is_empty() {
            true => format!("agent {id}"),
            false => shown.to_owned(),
        };
    }
    if let Some(title) = titles::given(
        root["title"].as_str(),
        !root["titled_by"].is_null(),
        root["launched_by"].as_str(),
        !root["detached_from"].is_null(),
    ) {
        return title.to_owned();
    }
    brief
        .map(|brief| title_of(brief))
        .filter(|title| !title.is_empty())
        .unwrap_or_else(|| format!("agent {id}"))
}

/// A question a root asked the user that waits for the answer, as `agent.tree` gives it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OpenQuestion {
    /// The number of its `agent.asked` event: the card at its place in the conversation.
    pub seq: u64,
    pub text: String,
    pub at: u64,
    /// Its questions with their answers to choose, as its card asks them.
    pub questions: Vec<flottille_core::question::Question>,
    /// The routine a bot asks it for, by its name.
    pub routine: Option<String>,
}

impl OpenQuestion {
    /// The open questions of an entry of a tree.
    pub fn of_entry(entry: &Value) -> Vec<OpenQuestion> {
        entry["questions"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|question| OpenQuestion {
                seq: number(question, "seq"),
                text: text(question, "question"),
                at: number(question, "at"),
                questions: flottille_core::question::of(question),
                routine: question["routine"]["name"].as_str().map(str::to_owned),
            })
            .collect()
    }
}

/// A root of `agent.list` whose question waits for the user's answer, as the daemon keeps it.
pub fn asks_the_user(agent: &Value) -> bool {
    agent["parent"].is_null()
        && agent["waiting_on_answer"] == true
        && !matches!(agent["state"].as_str(), Some("ended" | "failed"))
}

/// The root of `id` in a tree of agents given by their parents.
fn root_of<'a>(parents: &HashMap<&'a str, Option<&'a str>>, mut id: &'a str) -> &'a str {
    // A tree is at most a few levels deep; the bound only guards against a loop in bad data.
    for _ in 0..64 {
        match parents.get(id) {
            Some(Some(parent)) => id = parent,
            _ => break,
        }
    }
    id
}

/// Whether an agent or one of its parents ended.
fn under_an_ended<'a>(
    parents: &HashMap<&'a str, Option<&'a str>>,
    ended: &HashSet<&str>,
    mut id: &'a str,
) -> bool {
    for _ in 0..64 {
        if ended.contains(id) {
            return true;
        }
        match parents.get(id) {
            Some(Some(parent)) => id = parent,
            _ => break,
        }
    }
    false
}

/// What a session whose following is paused waits for: the user's next message, which resumes it.
pub(crate) const PAUSED: &str = "paused, resumes when you write";

/// What a row of another machine says as a row of this machine says it: its place, what it runs
/// on, what it is about and whom it waits on.
#[derive(Default)]
struct Carried {
    place: Option<String>,
    /// The browsers its agents drive that are open, as its root's line says.
    browsers: usize,
    runs: String,
    subject: Option<Subject>,
    run_red: bool,
    /// The user named it, or its agent did in a later turn than its first: its title wins over
    /// its subject's, as on a session of this machine (#1788).
    renamed: bool,
    /// While it waits on someone else: whom, and its mark's words and its row's line of it.
    blocked: Option<(Blocked, String, String)>,
    /// While it waits between turns for what happens outside (a wake, a pull request, a run, a
    /// session it follows): its mark's words and its row's line of it. Its machine's list says
    /// such a session `idle`.
    waiting: Option<(String, String)>,
    /// Its wait at a usage limit.
    quota: Option<Wait>,
    /// Where it may run.
    places: Vec<Room>,
}

impl Carried {
    /// The mark of a row of another machine whose machine is `online`, given its `mark` and its
    /// mark's words `said` as its list says them: blocked by someone else when its ghost says so
    /// and it neither runs nor needs the user, as `Snapshot::build` marks a row of this machine,
    /// with its line (`waits`); else waiting for what happens outside when its ghost says so, in
    /// the words a row of this machine says it. An off machine's row says only that it is off.
    fn mark(
        &mut self,
        online: bool,
        mark: Option<AgentState>,
        said: String,
    ) -> (Option<AgentState>, String, String, Option<Blocked>) {
        match self.blocked.take() {
            Some((blocked, said, waits))
                if online && matches!(mark, None | Some(AgentState::Waiting)) =>
            {
                (Some(AgentState::Blocked), said, waits, Some(blocked))
            }
            _ if online
                && matches!(mark, None | Some(AgentState::Waiting))
                && let Some((said, waits)) = self.waiting.take() =>
            {
                (Some(AgentState::Waiting), said, waits, None)
            }
            _ => (mark, said, String::new(), None),
        }
    }
}

/// [`Carried`] of a session of another machine, read from that machine's line of it, what its
/// tree follows and the sub-agents that follow it (its ghost, `remote.sessions`) by the very code
/// that reads this machine's own (`Snapshot::build`):
/// machines are one (`docs/remote.md`). Nothing while no ghost of it is held.
fn carried(listed: Option<&crate::machines::Listed>) -> Carried {
    let Some(listed) = listed.filter(|listed| listed.line.is_object()) else {
        return Carried::default();
    };
    let empty = json!({});
    let agents: Vec<&Value> = std::iter::once(&listed.line)
        .chain(listed.sub_agents.as_array().into_iter().flatten())
        .collect();
    Snapshot::build(Answers {
        projects: &empty,
        workspaces: &empty,
        agents: &json!({"agents": agents}),
        approvals: &empty,
        vault_asks: &empty,
        needs_user: &HashSet::new(),
        briefs: &HashMap::new(),
        commands: &empty,
        subscriptions: &json!({"subscriptions": listed.subscriptions}),
    })
    .sessions
    .into_iter()
    .find(|session| session.id == listed.id)
    .map(|session| Carried {
        waiting: (session.mark == Some(AgentState::Waiting))
            .then(|| (session.mark_said.clone(), session.waits.clone())),
        blocked: session
            .blocked
            .map(|blocked| (blocked, session.mark_said, session.waits)),
        place: session.place,
        browsers: session.browsers,
        runs: session.runs,
        subject: session.subject,
        run_red: session.run_red,
        renamed: session.renamed,
        quota: session.quota,
        places: session.places,
    })
    .unwrap_or_default()
}

impl Snapshot {
    /// What waits for the user is the daemon's to say, as `flottille status` shows it:
    ///
    /// - a session is a root agent and its tree, in its root's place;
    /// - the notifications are the daemon's (`set_notifications`), never made of the requests and
    ///   questions here: what the rows of a session say it waits on is read from them;
    /// - a session needs the user (`NEEDS YOU`) when the daemon says its root `needs_user`;
    ///   otherwise it is running when an agent of its tree starts or works; otherwise it shows no
    ///   mark.
    pub fn build(answers: Answers) -> Snapshot {
        let agents = list(answers.agents, "agents");
        let parents: HashMap<&str, Option<&str>> = agents
            .iter()
            .map(|agent| {
                (
                    agent["id"].as_str().unwrap_or_default(),
                    agent["parent"].as_str(),
                )
            })
            .collect();

        // What each session waits on, for its row's words.
        let mut asks: Vec<(String, &'static str)> = Vec::new();
        // How many launches of led sessions each root asked are held for the user.
        let mut held: HashMap<&str, usize> = HashMap::new();
        for request in list(answers.approvals, "requests") {
            let asker = request["agent"].as_str().unwrap_or_default();
            asks.push((root_of(&parents, asker).to_owned(), "a permission"));
            if is_held_launch(request) {
                *held.entry(root_of(&parents, asker)).or_default() += 1;
            }
        }
        // An agent's request for a vault entry waits for the user as a held request does: its
        // session's row says it, the card being in the rail's "Waiting for you".
        let mut needs_user = answers.needs_user.clone();
        for ask in list(answers.vault_asks, "asks") {
            let asker = ask["agent"].as_str().unwrap_or_default();
            let session = root_of(&parents, asker).to_owned();
            needs_user.insert(session.clone());
            asks.push((session, "a vault entry"));
        }
        for root in agents.iter().filter(|agent| asks_the_user(agent)) {
            asks.push((text(root, "id"), A_QUESTION));
        }

        let ended = |agent: &Value| matches!(agent["state"].as_str(), Some("ended" | "failed"));
        let final_ids: HashSet<&str> = agents
            .iter()
            .filter(|agent| ended(agent))
            .filter_map(|agent| agent["id"].as_str())
            .collect();
        let mut trees: HashMap<&str, (bool, u64, usize, usize)> = HashMap::new();
        for agent in agents {
            let id = agent["id"].as_str().unwrap_or_default();
            let root = root_of(&parents, id);
            // Nothing runs under an agent that ended: whatever its record still says.
            let busy = (matches!(agent["state"].as_str(), Some("starting" | "working"))
                || agent["compacting"] == true)
                && !under_an_ended(&parents, &final_ids, id);
            let active = agent["active_at"]
                .as_u64()
                .unwrap_or_else(|| number(agent, "created_at"));
            let entry = trees.entry(root).or_default();
            entry.0 |= busy;
            entry.1 = entry.1.max(active);
            entry.2 += 1;
            entry.3 += usize::from(!ended(agent));
        }
        let compacting: HashSet<&str> = agents
            .iter()
            .filter(|agent| agent["compacting"] == true)
            .map(|agent| root_of(&parents, agent["id"].as_str().unwrap_or_default()))
            .collect();
        let running = list(answers.commands, "commands");
        let commands_of = |key: &str, name: &str| {
            running
                .iter()
                .filter(|command| command[key].as_str() == Some(name))
                .count()
        };
        // A wake a day away or more is a date its agent keeps, not what it waits for: the daemon
        // reads it so too (`subscriptions::waiting_for`). Of the others, the next one is said.
        let far = crate::shell::now_ms() + flottille_core::subscription::NEAR_MS;
        let mut open: Vec<&Value> = list(answers.subscriptions, "subscriptions")
            .iter()
            .filter(|s| s["source"] != "timer" || s["expires_at"].as_u64().unwrap_or(0) < far)
            .collect();
        open.sort_by_key(|s| match s["source"] == "timer" {
            true => s["expires_at"].as_u64().unwrap_or(0),
            false => 0,
        });
        // The roots whose agents wait, between turns, for what happens outside.
        let waiting: HashSet<&str> = open
            .iter()
            .filter_map(|subscription| subscription["agent"].as_str())
            .map(|agent| root_of(&parents, agent))
            .collect();
        let name_of = |id: &str| {
            let agent = agents.iter().find(|a| a["id"].as_str() == Some(id));
            agent
                .and_then(|a| a["title"].as_str())
                .or_else(|| agent.and_then(|a| a["shown_title"].as_str()))
                .map(str::to_owned)
                .or_else(|| answers.briefs.get(id).map(|brief| title_of(brief)))
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| format!("agent {id}"))
        };
        // What each of those roots waits for, in a few words: the first of its subscriptions.
        let mut waiting_for: HashMap<&str, (String, String)> = HashMap::new();
        for subscription in open {
            let Some(agent) = subscription["agent"].as_str() else {
                continue;
            };
            let events: Vec<&str> = list(subscription, "events")
                .iter()
                .filter_map(Value::as_str)
                .collect();
            let number = subscription["target"]["number"].as_u64();
            let target = &subscription["target"];
            let run = (subscription["source"] == "run")
                .then(|| target["run"].as_u64())
                .flatten()
                .map(|run| match target["forge"] == "github" {
                    true => format!("run {run}"),
                    false => format!("run #{run}"),
                });
            let wake = (subscription["source"] == "timer")
                .then(|| subscription["expires_at"].as_u64())
                .flatten();
            // A session it follows: the one it launched and waits for, by the title it has now,
            // not the one it had at the launch.
            let following =
                (subscription["source"] == "session").then(|| match target["session"].as_str() {
                    Some(session) => name_of(session),
                    None => target["title"].as_str().unwrap_or_default().to_owned(),
                });
            let paused = following.is_some() && subscription["paused"] == true;
            // What it waits for, said once: the tooltip puts "Waiting: " before it, the row's
            // line "waits for " (a wake is `wakes at`).
            let (said, line) = match (events.is_empty(), number) {
                _ if run.is_some() => {
                    let run = run.unwrap_or_default();
                    (format!("Waiting: {run}"), format!("waits for {run}"))
                }
                _ if wake.is_some() => {
                    let at = crate::session::clock(wake.unwrap_or(0));
                    (format!("Waiting: wake at {at}"), format!("wakes at {at}"))
                }
                // It waits for the user, not for the session: the two wrote to each other alone.
                _ if paused => (format!("Waiting: {PAUSED}"), PAUSED.to_owned()),
                _ if let Some(title) = following.filter(|title| !title.is_empty()) => {
                    (format!("Waiting: {title}"), format!("waits for {title}"))
                }
                (false, Some(n)) => {
                    let what = format!("{} of #{n}", events.join(", "));
                    (format!("Waiting: {what}"), format!("waits for {what}"))
                }
                (true, Some(n)) => (format!("Waiting: #{n}"), format!("waits for #{n}")),
                _ => ("Waiting".to_owned(), "waits".to_owned()),
            };
            waiting_for
                .entry(root_of(&parents, agent))
                .or_insert((said, line));
        }
        // An agent of another project than the session it started or leads is named with its
        // project: the session is that project's, its pilot is not.
        let across = |session: &Value, id: &str| {
            let name = name_of(id);
            let theirs = agents
                .iter()
                .find(|a| a["id"].as_str() == Some(id))
                .and_then(|a| a["project"].as_str())
                .filter(|theirs| Some(*theirs) != session["project"].as_str());
            match theirs {
                Some(project) => format!("{name} in {project}"),
                None => name,
            }
        };
        let clock = crate::limit_bar::clock_now();
        let mut sessions: Vec<Session> = agents
            .iter()
            .filter(|agent| agent["parent"].is_null())
            .map(|agent| {
                let id = text(agent, "id");
                let led_across = led_across(agent);
                let (busy, active_at, size, live) =
                    trees.get(id.as_str()).copied().unwrap_or_default();
                // Between turns, it waits for its quota's reset.
                // A row of another machine says no state: its list does, and an off one shows none.
                let quota = (agent["state"].is_null() || agent["state"] == "idle")
                    .then(|| Wait::of_line(agent))
                    .flatten();
                // At rest, it waits on a person (`blocked`, as the daemon derives it).
                let blocked = Blocked::of(&agent["blocked"]).filter(|_| !ended(agent));
                let mark = if ended(agent) {
                    None
                } else if needs_user.contains(&id) {
                    Some(AgentState::NeedsYou)
                } else if busy {
                    Some(AgentState::Running)
                } else if blocked.is_some() {
                    Some(AgentState::Blocked)
                } else if waiting.contains(id.as_str()) || quota.is_some() {
                    Some(AgentState::Waiting)
                } else {
                    None
                };
                let waits = match mark {
                    Some(AgentState::Blocked) if let Some(blocked) = &blocked => blocked.line(),
                    Some(AgentState::Waiting) if let Some(quota) = &quota => quota.row(&clock),
                    Some(AgentState::Waiting) => waiting_for
                        .get(id.as_str())
                        .map(|(_, line)| line.clone())
                        .unwrap_or_else(|| "waits".to_owned()),
                    _ => String::new(),
                };
                let mark_said = match mark {
                    None => String::new(),
                    Some(AgentState::Running) if compacting.contains(id.as_str()) => {
                        "Compacting".to_owned()
                    }
                    Some(AgentState::Running) => "Running".to_owned(),
                    Some(AgentState::Blocked) if let Some(blocked) = &blocked => {
                        format!("Blocked by {}: {}", blocked.who(), blocked.why)
                    }
                    Some(AgentState::Waiting) if let Some(quota) = &quota => quota.said(&clock),
                    Some(AgentState::Waiting) => waiting_for
                        .get(id.as_str())
                        .map(|(said, _)| said.clone())
                        .unwrap_or_else(|| "Waiting".to_owned()),
                    Some(_) => match asks.iter().find(|(session, _)| *session == id) {
                        Some((_, what)) => format!("Needs you: {what}"),
                        None => "Needs you".to_owned(),
                    },
                };
                let needs = match mark {
                    Some(AgentState::NeedsYou) => asks
                        .iter()
                        .find(|(session, _)| *session == id)
                        .map(|(_, what)| *what),
                    _ => None,
                };
                let row = Session {
                    title: session_title(agent, &id, answers.briefs.get(&id)),
                    project: text(agent, "project"),
                    place: agent["workspace"].as_str().map(str::to_owned),
                    mark,
                    mark_said,
                    needs,
                    waits,
                    agents: size.max(1),
                    live,
                    resumable: agent["resumable"] == true,
                    pinned: agent["pinned"] == true,
                    ended: ended(agent),
                    active_at,
                    exchanged_at: agent["exchanged_at"]
                        .as_u64()
                        .unwrap_or_else(|| number(agent, "created_at")),
                    ended_at: agent["ended_at"].as_u64().unwrap_or(active_at),
                    created_at: number(agent, "created_at"),
                    commands: commands_of("root", &id),
                    browsers: agent["browsers"].as_u64().unwrap_or(0) as usize,
                    started_by: agent["launched_by"].as_str().map(|by| across(agent, by)),
                    led_by: match &led_across {
                        Some((machine, lead)) => Some(format!("agent {lead} of {machine}")),
                        None => agent["led_by"].as_str().map(|by| across(agent, by)),
                    },
                    runs: runs_on(&agent["runs_on"]),
                    pilot: match &led_across {
                        Some((machine, pilot)) => Some(elsewhere_id(machine, pilot)),
                        None => agent["led_by"]
                            .as_str()
                            .map(|pilot| root_of(&parents, pilot).to_owned()),
                    },
                    led_from_elsewhere: agent["led_by"].as_str().is_some_and(|pilot| {
                        agents
                            .iter()
                            .find(|a| a["id"].as_str() == Some(pilot))
                            .is_some_and(|a| a["project"] != agent["project"])
                    }),
                    elsewhere: None,
                    tag: None,
                    child_of: child_of(agent),
                    child: false,
                    blocked: blocked.filter(|_| mark == Some(AgentState::Blocked)),
                    quota,
                    places: Room::list(agent),
                    subject: Subject::of(&agent["subject"]),
                    run_red: agent["run"]["result"]
                        .as_str()
                        .is_some_and(flottille_core::leads::run_ended_red),
                    renamed: agent["titled_by"] == "user",
                    held: held.remove(id.as_str()).unwrap_or_default(),
                    own_mark: None,
                    launcher: launcher_of(agent),
                    routine: flottille_core::routine::is_run(agent),
                    bot: agent["bot"].as_str().map(str::to_owned),
                    id,
                };
                row.led_by_bot()
            })
            .collect();
        // Newest first within a place.
        sessions.sort_by(|a, b| b.created_at.cmp(&a.created_at).then(a.id.cmp(&b.id)));

        let mut projects: Vec<Project> = list(answers.projects, "projects")
            .iter()
            .map(|project| {
                let name = text(project, "name");
                let mut workspaces: Vec<String> = list(answers.workspaces, "workspaces")
                    .iter()
                    .filter(|w| w["project"].as_str() == Some(name.as_str()))
                    .map(|w| text(w, "name"))
                    .collect();
                workspaces.sort();
                let commands = commands_of("project", &name);
                Project {
                    folder: text(project, "folder"),
                    repositories: list(project, "repositories")
                        .iter()
                        .map(|repository| text(repository, "path"))
                        .collect(),
                    default_repositories: project["default_repositories"].as_array().map(|set| {
                        set.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect()
                    }),
                    // A step this window cannot read leaves the setup to the defaults.
                    setup: serde_json::from_value(project["setup"].clone()).unwrap_or_default(),
                    name,
                    workspaces,
                    provider: project["provider"].as_str().map(str::to_owned),
                    model: project["model"].as_str().map(str::to_owned),
                    commands,
                    tracked: !project["tracker"].is_null(),
                    homes: Vec::new(),
                    apart: None,
                }
            })
            .collect();
        projects.sort_by(|a, b| a.name.cmp(&b.name));
        let mut unconfigured: Vec<Unconfigured> = list(answers.projects, "unconfigured")
            .iter()
            .map(|project| Unconfigured {
                name: text(project, "name"),
                sessions: number(project, "sessions") as usize,
                workspaces: number(project, "workspaces") as usize,
            })
            .filter(|project| !projects.iter().any(|known| known.name == project.name))
            .collect();
        unconfigured.sort_by(|a, b| a.name.cmp(&b.name));
        let mut workspaces: Vec<Workspace> = list(answers.workspaces, "workspaces")
            .iter()
            .filter_map(|w| serde_json::from_value::<Record>(w.clone()).ok())
            .map(|record| Workspace::of(&record))
            .collect();
        workspaces.sort_by(|a, b| (&a.project, &a.name).cmp(&(&b.project, &b.name)));
        let mut snapshot = Snapshot {
            projects,
            unconfigured,
            sessions,
            elsewhere: Vec::new(),
            workspaces,
            bell: Vec::new(),
            unread: (0, 0),
            desktop_why: None,
            not_read: Vec::new(),
            project_changes: 0,
            roots: parents
                .keys()
                .map(|id| ((*id).to_owned(), root_of(&parents, id).to_owned()))
                .collect(),
            homes: Vec::new(),
            this_machine: None,
            bots: Vec::new(),
            bots_read_at: None,
            routines: Vec::new(),
            limits: Vec::new(),
        };
        snapshot.carry_launched();
        snapshot
    }

    /// Takes the notification centre as `notifications.list` answered it.
    pub fn set_notifications(&mut self, answer: &Value) {
        self.bell = list(answer, "notifications")
            .iter()
            .filter_map(BellItem::of)
            .collect();
        let unread = |key: &str| number(&answer["unread"], key) as usize;
        self.unread = (unread("needs_you"), unread("new"));
    }

    /// Takes what the routines of the machine read hold, as `routine.list` answered it.
    pub fn set_routines(&mut self, answer: &Value) {
        self.routines = flottille_core::routine::waiting(answer)
            .into_iter()
            .map(|(project, waiting)| Routines {
                machine: None,
                project,
                waiting,
            })
            .collect();
    }

    /// What the routines of `project` hold, on the machine `machine` or on every machine, none
    /// when nothing runs and every result was opened.
    pub fn routines_said(&self, project: &str, machine: Option<&str>) -> Option<String> {
        let mut waiting = flottille_core::routine::Waiting::default();
        let read = self.this_machine.as_deref().unwrap_or_default();
        for held in self.routines.iter().filter(|held| held.project == project) {
            let on = held.machine.as_deref().unwrap_or(read);
            if machine.is_none_or(|machine| machine == on) {
                waiting.running += held.waiting.running;
                waiting.results += held.waiting.results;
            }
        }
        waiting.said()
    }

    /// Whether `session` is a routine's run the user did not write to, which lives in its
    /// project's Routines tab (#1893): no row of the sidebar, its "Ended" group or the quick
    /// switcher. One that needs the user is a row as any session that does, unless its bot's page
    /// shows what it needs ([`Snapshot::carried_by`]).
    pub fn kept_by_routine(&self, session: &Session) -> bool {
        session.routine
            && (session.mark != Some(AgentState::NeedsYou)
                || session.needs != Some(A_QUESTION) && self.carried_by(session).is_some())
    }

    /// The bot whose page shows what `session`, a run of its routine, asks leave for (#2767): none
    /// while the bot's machine is off, which cannot say it.
    fn carried_by(&self, session: &Session) -> Option<&Bot> {
        let bot = session.bot.as_deref().filter(|_| session.routine)?;
        self.bot(bot).filter(|bot| bot.state != "offline")
    }

    /// The bot that launched `session`, while it is one of the user's bots: the session is a line of
    /// its page and none of the list. Those of a removed bot, or of one no list says yet, are the
    /// user's.
    pub fn bot_that_launched(&self, session: &Session) -> Option<&Bot> {
        self.bot(session.bot.as_deref()?)
    }

    /// The sessions the bot `id` launched, on any machine: those that live, the one whose last
    /// exchange is the latest first, and those that ended, the most recent end first.
    pub fn sessions_of_bot(&self, id: &str) -> (Vec<&Session>, Vec<&Session>) {
        let its = |s: &&Session| s.bot.as_deref() == Some(id);
        let mut live: Vec<&Session> = (self.sessions.iter())
            .chain(&self.elsewhere)
            .filter(|s| its(s) && !s.ended && !self.launched(s) && !self.kept_by_routine(s))
            .collect();
        live.sort_by(|a, b| by_last_exchange(a, b));
        let ended = self.ended().into_iter().filter(its).collect();
        (live, ended)
    }

    /// The projects where one of the user's own sessions waits for them: the session, or one it
    /// launched, which its launcher's row says. What a bot launched is its bot's to say.
    pub fn projects_that_need_the_user(&self) -> HashSet<String> {
        (self.sessions.iter().chain(&self.elsewhere))
            .filter(|session| session.mark == Some(AgentState::NeedsYou) && !session.ended)
            .filter(|session| !self.launched(session) && self.bot_that_launched(session).is_none())
            .map(|session| session.project.clone())
            .collect()
    }

    /// The session an agent belongs to: its tree's root, itself when it is not known.
    pub fn root_of(&self, agent: &str) -> String {
        self.roots
            .get(agent)
            .cloned()
            .unwrap_or_else(|| agent.to_owned())
    }

    /// The sessions of one place, newest first.
    pub fn sessions_in<'a>(
        &'a self,
        project: &'a str,
        place: &'a Place,
    ) -> impl Iterator<Item = &'a Session> + 'a {
        self.sessions
            .iter()
            .filter(move |s| s.project == project && &s.place == place)
    }

    /// The sessions of a project that have not ended, whatever their place, as the tree lists
    /// them (those on other machines included): the one whose last exchange is the latest first,
    /// then the newest.
    pub fn live_sessions_of(&self, project: &str) -> Vec<&Session> {
        let mut live: Vec<&Session> = self
            .sessions
            .iter()
            .chain(&self.elsewhere)
            .filter(|s| {
                s.project == project && !s.ended && !self.launched(s) && !self.kept_by_routine(s)
            })
            .collect();
        live.sort_by(|a, b| by_last_exchange(a, b));
        live
    }

    /// The user's own sessions that live, of every project and every machine but the projects
    /// `hidden`, the one whose last exchange is the latest first: those they started, and those of a
    /// bot that is no more.
    pub fn own_sessions(&self, hidden: &[String]) -> Vec<&Session> {
        let mut own: Vec<&Session> = (self.sessions.iter())
            .chain(&self.elsewhere)
            .filter(|s| !s.ended && !hidden.contains(&s.project))
            .filter(|s| !self.launched(s) && !self.kept_by_routine(s))
            .filter(|s| self.bot_that_launched(s).is_none())
            .collect();
        own.sort_by(|a, b| by_last_exchange(a, b));
        own
    }

    /// The user's own sessions that ended, whatever their project and their machine, the most recent
    /// end first: those a bot launched are in its page.
    pub fn ended_sessions(&self) -> Vec<&Session> {
        let mut ended = self.ended();
        ended.retain(|s| self.bot_that_launched(s).is_none());
        ended
    }

    fn ended(&self) -> Vec<&Session> {
        let mut ended: Vec<&Session> = self
            .sessions
            .iter()
            .chain(&self.elsewhere)
            .filter(|s| s.ended && !self.launched(s) && !self.kept_by_routine(s))
            .collect();
        ended.sort_by(|a, b| b.ended_at.cmp(&a.ended_at).then(a.id.cmp(&b.id)));
        ended
    }

    /// The sessions that ended in this read of the machine `machine`, as rows of this machine's
    /// "Ended" (#1280): each one's id is that machine's, and it is under no row, as nothing that
    /// machine says describes another's sessions.
    pub fn ended_of(&self, machine: &str, look: Option<String>) -> Vec<Session> {
        self.sessions
            .iter()
            .filter(|session| session.ended)
            .map(|session| Session {
                id: elsewhere_id(machine, &session.id),
                resumable: false,
                started_by: None,
                led_by: None,
                pilot: None,
                led_from_elsewhere: false,
                elsewhere: Some(Elsewhere {
                    machine: machine.to_owned(),
                    agent: session.id.clone(),
                    state: "ended".to_owned(),
                    listed: false,
                    offline: false,
                    look: look.clone(),
                    here: false,
                }),
                tag: Some(machine.to_owned()),
                child_of: None,
                blocked: None,
                quota: None,
                places: Vec::new(),
                subject: None,
                run_red: false,
                ..session.clone()
            })
            .collect()
    }

    /// Whether an agent launched `session`: a child, or a session whose launcher's row is known,
    /// on any machine. It belongs to that launcher's Agents panel, never to the sidebar, which
    /// holds the user's sessions only (#1537, `docs/remote.md`, "Machines are one"); a session
    /// handed to the user is theirs. One whose launcher is no row, its machine's list not read
    /// yet, keeps its own until it is.
    pub fn launched(&self, session: &Session) -> bool {
        session.child || self.launcher_row(session).is_some()
    }

    /// The row of the sidebar of the session that launched `session`, once it is known: its pilot's,
    /// or its launcher's on its machine. Open, the launch has the sidebar highlight it (#1635).
    pub fn launcher_row(&self, session: &Session) -> Option<String> {
        let known = |id: &str| {
            self.sessions
                .iter()
                .chain(&self.elsewhere)
                .any(|row| row.id == id)
        };
        if let Some(pilot) = session.pilot.as_deref().filter(|pilot| known(pilot)) {
            return Some(pilot.to_owned());
        }
        let launcher = session.launcher.as_ref()?;
        let (machine, root) = (&launcher.machine, &launcher.session);
        let elsewhere = elsewhere_id(machine, root);
        if known(&elsewhere) {
            Some(elsewhere)
        } else if self.this_machine.as_deref() == Some(machine.as_str()) && known(root) {
            Some(root.clone())
        } else {
            None
        }
    }

    pub fn session(&self, id: &str) -> Option<&Session> {
        self.sessions.iter().find(|s| s.id == id)
    }

    /// This snapshot with the sessions this machine's agents started on other machines, each
    /// under the live session whose tree started it: a child or a led session, while it lives. A
    /// session handed to the user is theirs, on its machine only.
    pub fn with_elsewhere(mut self, machines: &crate::machines::Machines) -> Snapshot {
        let mut added = Vec::new();
        for launched in &machines.launches {
            // A child that reported is an ended child: no live row of the list, as one of this
            // machine is none, but its parent's rail keeps it among the ended.
            if !under_its_pilot(launched) || reported(launched) {
                continue;
            }
            let root = self.root_of(&launched.caller);
            let Some(pilot) = self.session(&root).filter(|pilot| !pilot.ended) else {
                continue;
            };
            let listed = machines.listed(launched);
            let mut there = carried(listed);
            let (state, mark) = last_known(
                launched,
                machines.machine(&launched.machine),
                listed,
                &there,
            );
            let said = |words: &str| {
                format!(
                    "{}{} on {}",
                    words[..1].to_uppercase(),
                    &words[1..],
                    launched.machine
                )
            };
            let online = machines
                .machine(&launched.machine)
                .is_none_or(crate::machines::Machine::online);
            let (mark, mark_said, waits, blocked) =
                there.mark(online, mark, mark.map(|_| said(&state)).unwrap_or_default());
            added.push(Session {
                id: elsewhere_id(&launched.machine, &launched.agent),
                project: pilot.project.clone(),
                place: there.place,
                title: match launched.title.is_empty() {
                    true => format!("agent {}", launched.agent),
                    false => launched.title.clone(),
                },
                mark,
                mark_said,
                waits,
                needs: None,
                agents: 1,
                live: 1,
                resumable: false,
                pinned: listed.is_some_and(|listed| listed.line["pinned"] == true),
                ended: false,
                active_at: launched.heard_at.unwrap_or(launched.at),
                exchanged_at: launched.at,
                ended_at: launched.heard_at.unwrap_or(launched.at),
                created_at: launched.at,
                commands: 0,
                browsers: there.browsers,
                started_by: None,
                led_by: Some(pilot.title.clone()),
                runs: there.runs,
                pilot: Some(root),
                led_from_elsewhere: false,
                elsewhere: Some(Elsewhere {
                    machine: launched.machine.clone(),
                    agent: launched.agent.clone(),
                    offline: machines
                        .machine(&launched.machine)
                        .is_some_and(|machine| !machine.online()),
                    state,
                    listed: false,
                    here: false,
                    look: machines
                        .members
                        .iter()
                        .find(|member| member.name == launched.machine)
                        .map(crate::machines::Member::look_words),
                }),
                tag: None,
                child_of: None,
                child: launched.kind == "child",
                blocked,
                quota: there.quota.filter(|_| online),
                places: if online { there.places } else { Vec::new() },
                subject: there.subject,
                run_red: there.run_red,
                renamed: there.renamed,
                held: 0,
                own_mark: None,
                launcher: None,
                routine: false,
                bot: None,
            });
        }
        self.elsewhere = added;
        self
    }

    /// This snapshot, of the machine in front (`front`, `None` for this one), with the sessions
    /// of every other machine as their lists say them (`docs/remote.md`, "One list of every
    /// machine"), each carrying its machine's name, greyed while that machine is off; this
    /// machine's own, carrying none, while another is in front. A project of another machine
    /// only is a group of its own; one of the same name on several is one group. A session an
    /// agent of this machine started there keeps its row under its pilot instead.
    pub fn with_lists(
        mut self,
        machines: &crate::machines::Machines,
        front: Option<&str>,
    ) -> Snapshot {
        let launched: HashSet<(&str, &str)> = self
            .elsewhere
            .iter()
            .filter_map(|session| session.elsewhere.as_ref())
            .map(|there| (there.machine.as_str(), there.agent.as_str()))
            .collect();
        if let Some(front) = front {
            for session in &mut self.sessions {
                session.tag = Some(front.to_owned());
            }
        }
        let this = std::iter::once((None, &machines.lists.this)).filter(|_| front.is_some());
        let others = machines
            .lists
            .machines
            .iter()
            .filter(|(name, _)| Some(name.as_str()) != front)
            .map(|(name, listed)| (Some(name.as_str()), listed));
        // The ids each other machine lists, by its name: a pilot of another machine is a row only
        // when its machine lists it.
        let listing: HashMap<&str, HashSet<&str>> = machines
            .lists
            .machines
            .iter()
            .map(|(name, listed)| {
                (
                    name.as_str(),
                    listed.iter().map(|session| session.id.as_str()).collect(),
                )
            })
            .collect();
        let fronted: HashSet<&str> = self.sessions.iter().map(|s| s.id.as_str()).collect();
        let mut added = Vec::new();
        for (machine, listed) in this.chain(others) {
            let name =
                machine.unwrap_or_else(|| machines.this.as_deref().unwrap_or("this-machine"));
            let off = machine
                .and_then(|machine| machines.machine(machine))
                .filter(|machine| !machine.online());
            let ids: HashSet<&str> = listed.iter().map(|session| session.id.as_str()).collect();
            for session in listed {
                if launched.contains(&(name, session.id.as_str())) {
                    continue;
                }
                let mark = off.map_or_else(|| listed_mark(&session.state), |_| None);
                let state = match off {
                    Some(machine) => machine.state_words(),
                    None => session.state.clone(),
                };
                let mut there = carried(Some(session));
                let said = mark
                    .map(|_| {
                        let mut said = session.state.clone();
                        said[..1].make_ascii_uppercase();
                        said
                    })
                    .unwrap_or_default();
                let (mark, mark_said, waits, blocked) = there.mark(off.is_none(), mark, said);
                added.push(
                    Session {
                        id: elsewhere_id(name, &session.id),
                        project: session.project.clone(),
                        place: there.place,
                        title: match session.title.is_empty() {
                            true => format!("agent {}", session.id),
                            false => session.title.clone(),
                        },
                        mark,
                        mark_said,
                        waits,
                        needs: None,
                        agents: 1,
                        live: 1,
                        resumable: false,
                        pinned: session.line["pinned"] == true,
                        ended: false,
                        active_at: session.exchanged_at,
                        exchanged_at: session.exchanged_at,
                        ended_at: session.exchanged_at,
                        created_at: session.created_at,
                        commands: 0,
                        browsers: there.browsers,
                        started_by: None,
                        led_by: None,
                        runs: there.runs,
                        pilot: session
                            .pilot
                            .as_deref()
                            .filter(|pilot| ids.contains(pilot))
                            .map(|pilot| elsewhere_id(name, pilot))
                            .or_else(|| {
                                // Led from a third machine: under its pilot's row, a row of that
                                // machine. A list never puts a row under this machine's session: an
                                // agent of this machine's sessions there are its launches, above.
                                let (by, pilot) = session.pilot_elsewhere.as_ref()?;
                                if by == name || Some(by.as_str()) == machines.this.as_deref() {
                                    return None;
                                }
                                match Some(by.as_str()) == front {
                                    true => fronted.contains(pilot.as_str()).then(|| pilot.clone()),
                                    false => listing
                                        .get(by.as_str())
                                        .is_some_and(|ids| ids.contains(pilot.as_str()))
                                        .then(|| elsewhere_id(by, pilot)),
                                }
                            }),
                        led_from_elsewhere: false,
                        elsewhere: Some(Elsewhere {
                            machine: name.to_owned(),
                            agent: session.id.clone(),
                            state,
                            listed: true,
                            offline: off.is_some(),
                            here: machine.is_none(),
                            look: machines
                                .members
                                .iter()
                                .find(|member| member.name == name)
                                .map(crate::machines::Member::look_words),
                        }),
                        tag: machine.map(str::to_owned),
                        child_of: None,
                        child: false,
                        blocked,
                        quota: there.quota.filter(|_| off.is_none()),
                        places: match off {
                            None => there.places,
                            Some(_) => Vec::new(),
                        },
                        subject: there.subject,
                        run_red: there.run_red,
                        renamed: there.renamed,
                        held: 0,
                        own_mark: None,
                        launcher: None,
                        routine: session.routine,
                        bot: session.line["bot"].as_str().map(str::to_owned),
                    }
                    .led_by_bot(),
                );
                if !self
                    .projects
                    .iter()
                    .any(|project| project.name == session.project)
                {
                    self.projects.push(Project {
                        name: session.project.clone(),
                        folder: String::new(),
                        repositories: Vec::new(),
                        default_repositories: None,
                        setup: Vec::new(),
                        workspaces: Vec::new(),
                        provider: None,
                        model: None,
                        commands: 0,
                        tracked: false,
                        homes: Vec::new(),
                        apart: None,
                    });
                }
            }
        }
        self.elsewhere.extend(added);
        // What the routines of every other machine hold, as their lists say it: this machine's
        // own too while another is in front.
        let this =
            std::iter::once((None, &machines.lists.this_routines)).filter(|_| front.is_some());
        let others = machines
            .lists
            .routines
            .iter()
            .filter(|(name, _)| Some(name.as_str()) != front)
            .map(|(name, held)| (Some(name.as_str()), held));
        for (machine, held) in this.chain(others) {
            let name =
                machine.unwrap_or_else(|| machines.this.as_deref().unwrap_or("this-machine"));
            self.routines
                .extend(held.iter().map(|(project, waiting)| Routines {
                    machine: Some(name.to_owned()),
                    project: project.clone(),
                    waiting: *waiting,
                }));
        }
        self.arrange(machines, front);
        self.drop_pilot_loops();
        self.tie_across();
        self.carry_launched();
        self.projects.sort_by(|a, b| a.name.cmp(&b.name));
        self
    }

    /// Each launcher's row carries the most urgent mark of its whole launched tree, at any depth
    /// and on any machine (#1537): a launch that needs the user, else one that runs. Its tooltip
    /// names that launch (`Needs you: a request of bench`).
    pub fn carry_launched(&mut self) {
        for session in self.sessions.iter_mut().chain(self.elsewhere.iter_mut()) {
            if let Some((mark, said)) = session.own_mark.take() {
                session.mark = mark;
                session.mark_said = said;
            }
        }
        let all: Vec<MarkOf> = self
            .sessions
            .iter()
            .chain(&self.elsewhere)
            .map(|s| {
                (
                    s.id.clone(),
                    s.pilot.clone(),
                    s.mark,
                    s.needs,
                    s.title.clone(),
                )
            })
            .collect();
        let rank = |mark: Option<AgentState>| match mark {
            Some(AgentState::NeedsYou) => 2,
            Some(AgentState::Running) => 1,
            _ => 0,
        };
        for session in self.sessions.iter_mut().chain(self.elsewhere.iter_mut()) {
            // The launches under it, depth first, each once.
            let mut found: Option<(AgentState, Option<&'static str>, &str)> = None;
            let mut seen: HashSet<&str> = HashSet::from([session.id.as_str()]);
            let mut below: Vec<&str> = vec![session.id.as_str()];
            while let Some(launcher) = below.pop() {
                for (id, pilot, mark, needs, title) in &all {
                    if pilot.as_deref() != Some(launcher) || !seen.insert(id) {
                        continue;
                    }
                    below.push(id);
                    if rank(*mark) > found.map_or(0, |(mark, _, _)| rank(Some(mark))) {
                        found = Some((mark.unwrap_or(AgentState::Idle), *needs, title));
                    }
                }
            }
            let Some((mark, needs, title)) = found else {
                continue;
            };
            // Its own need, said by its own words, stays; a need only a launch knows of is said
            // with that launch's name.
            let own_said = rank(session.mark) > rank(Some(mark))
                || (rank(session.mark) == rank(Some(mark)) && session.needs.is_some())
                || (mark == AgentState::Running && session.mark == Some(AgentState::Running));
            if own_said {
                continue;
            }
            session.own_mark = Some((session.mark, session.mark_said.clone()));
            session.mark = Some(mark);
            session.mark_said = match mark {
                AgentState::NeedsYou => {
                    format!("Needs you: {} of {title}", needs.unwrap_or("a request"))
                }
                _ => format!("Running: {title}"),
            };
        }
    }

    /// Drops the pilot of a row that would close a loop, of any length, among the rows' pilots:
    /// a machine of the list is untrusted, and two machines that disagree on who leads whom
    /// would otherwise leave every row of the loop under another, with none to start from, so
    /// none drawn. A row whose pilot is itself loses it too. The rows keep their order, and the
    /// first edge of a loop to be read stays.
    fn drop_pilot_loops(&mut self) {
        let mut kept: HashMap<String, String> = HashMap::new();
        for row in self.sessions.iter_mut().chain(&mut self.elsewhere) {
            let Some(pilot) = row.pilot.clone() else {
                continue;
            };
            // `kept` has no loop, so the walk ends.
            let mut at = pilot.as_str();
            let closes = loop {
                if at == row.id {
                    break true;
                }
                match kept.get(at) {
                    Some(next) => at = next,
                    None => break false,
                }
            };
            match closes {
                true => row.pilot = None,
                false => {
                    kept.insert(row.id.clone(), pilot);
                }
            }
        }
    }

    /// The rows led by a session of another machine: one in its pilot's project row sits under
    /// it, says its pilot's title, and a row of this machine there carries this machine's mark,
    /// as it sits among another machine's rows. One whose pilot is in another project row, or is
    /// no row, stays among its own project's and says who leads it, as a session led from another
    /// project does.
    fn tie_across(&mut self) {
        let rows: HashMap<String, (String, String, String)> = self
            .sessions
            .iter()
            .chain(&self.elsewhere)
            .map(|row| {
                (
                    row.id.clone(),
                    (
                        row.project.clone(),
                        row.title.clone(),
                        self.machine_of(row).to_owned(),
                    ),
                )
            })
            .collect();
        let this = self.this_machine.clone();
        for (row, here) in self
            .sessions
            .iter_mut()
            .map(|row| (row, true))
            .chain(self.elsewhere.iter_mut().map(|row| (row, false)))
        {
            let Some(pilot) = row.pilot.as_deref() else {
                continue;
            };
            let machine = row
                .elsewhere
                .as_ref()
                .map(|there| there.machine.clone())
                .or_else(|| row.tag.clone())
                .or_else(|| this.clone())
                .unwrap_or_default();
            match rows.get(pilot) {
                Some((_, _, by)) if *by == machine => {}
                Some((project, title, _)) if *project == row.project => {
                    row.led_by = Some(title.clone());
                    if here && row.tag.is_none() {
                        row.tag = this.clone();
                    }
                }
                // Its pilot's row is in another project row, or is no row: a session of this
                // machine says who leads it, as one led from another project does.
                Some(_) => row.led_from_elsewhere = here,
                None if here && pilot.contains('@') => row.led_from_elsewhere = true,
                None => {}
            }
        }
    }

    /// Makes one row of a project that several machines have (`docs/remote.md`, "One list of
    /// every machine"): the same repositories, whatever the name, are the same project; the same
    /// name with other repositories is another row, told apart by its machine. Each row says the
    /// machines that have it, and each session of another machine moves to its row. With no
    /// other machine, nothing is marked and the rows are the names.
    fn arrange(&mut self, machines: &crate::machines::Machines, front: Option<&str>) {
        let Some(this) = machines.this.as_deref() else {
            return;
        };
        if machines.machines.is_empty() {
            return;
        }
        let own = front.unwrap_or(this);
        let mut order = vec![own];
        order.extend([this].into_iter().filter(|name| *name != own));
        let rest: Vec<&str> = machines
            .machines
            .iter()
            .map(|machine| machine.name.as_str())
            .filter(|name| !order.contains(name))
            .collect();
        order.extend(rest);
        let held = |machine: &str| held_by(machines, this, machine);
        let listed = |machine: &str| listed_by(machines, this, machine);
        let real: Vec<String> = self
            .projects
            .iter()
            .filter(|project| !project.folder.is_empty())
            .map(|project| project.name.clone())
            .collect();
        let mut groups: Vec<Group> = Vec::new();
        let mut at: HashMap<(String, String), usize> = HashMap::new();
        for &machine in &order {
            let mut names: Vec<&str> = match machine == own {
                true => real.iter().map(String::as_str).collect(),
                false => held(machine).iter().map(|h| h.name.as_str()).collect(),
            };
            if machine != own {
                names.extend(listed(machine));
            }
            let mut seen = HashSet::new();
            names.retain(|name| seen.insert(*name));
            for name in names {
                let identity = machines.identity(Some(machine), name);
                // A machine has a project once in a row: two of its own with the same
                // repositories stay two rows.
                let found = groups.iter().position(|group| {
                    !group.machines.iter().any(|(m, _)| m == machine)
                        && crate::machines::same((&group.identity, &group.key), (&identity, name))
                });
                let index = match found {
                    Some(index) => {
                        groups[index]
                            .machines
                            .push((machine.to_owned(), name.to_owned()));
                        if machine == own {
                            groups[index].own = Some(name.to_owned());
                        }
                        index
                    }
                    None => {
                        let taken = groups.iter().any(|group| group.key == name);
                        groups.push(Group {
                            key: match taken {
                                true => format!("{name}@{machine}"),
                                false => name.to_owned(),
                            },
                            identity,
                            machines: vec![(machine.to_owned(), name.to_owned())],
                            own: (machine == own).then(|| name.to_owned()),
                            apart: taken.then(|| machine.to_owned()),
                        });
                        groups.len() - 1
                    }
                };
                at.insert((machine.to_owned(), name.to_owned()), index);
            }
        }
        // A device that runs nothing (a phone, a viewer) holds no project: it is no home.
        let homes: Vec<Home> = std::iter::once(this)
            .chain(machines.runners().map(|m| m.name.as_str()))
            .map(|name| Home::of(machines, name, name == this))
            .collect();
        let mut records: HashMap<String, Project> = std::mem::take(&mut self.projects)
            .into_iter()
            .filter(|project| !project.folder.is_empty())
            .map(|project| (project.name.clone(), project))
            .collect();
        self.projects = groups
            .iter()
            .map(|group| {
                let mut project = group
                    .own
                    .as_ref()
                    .and_then(|name| records.remove(name))
                    .unwrap_or_else(|| Project {
                        name: group.key.clone(),
                        folder: String::new(),
                        repositories: Vec::new(),
                        default_repositories: None,
                        setup: Vec::new(),
                        workspaces: Vec::new(),
                        provider: None,
                        model: None,
                        commands: 0,
                        tracked: false,
                        homes: Vec::new(),
                        apart: None,
                    });
                project.name = group.key.clone();
                project.apart = group.apart.clone();
                project.homes = group
                    .machines
                    .iter()
                    .filter_map(|(machine, name)| {
                        let home = homes.iter().find(|home| &home.machine == machine)?;
                        Some(Home {
                            project: name.clone(),
                            ..home.clone()
                        })
                    })
                    .collect();
                project
            })
            .collect();
        for session in &mut self.elsewhere {
            let Some(there) = session.elsewhere.as_ref().filter(|there| there.listed) else {
                continue;
            };
            if let Some(index) = at.get(&(there.machine.clone(), session.project.clone())) {
                session.project = groups[*index].key.clone();
            }
        }
        self.homes = homes;
        self.this_machine = Some(own.to_owned());
    }

    /// The machine a session runs on, by name.
    pub fn machine_of<'a>(&'a self, session: &'a Session) -> &'a str {
        session
            .elsewhere
            .as_ref()
            .map(|there| there.machine.as_str())
            .or(session.tag.as_deref())
            .or(self.this_machine.as_deref())
            .unwrap_or_default()
    }

    /// A row of another machine's session, by its id in the tree.
    pub fn elsewhere(&self, id: &str) -> Option<&Session> {
        self.elsewhere.iter().find(|session| session.id == id)
    }

    pub fn workspace(&self, project: &str, name: &str) -> Option<&Workspace> {
        self.workspaces
            .iter()
            .find(|w| w.project == project && w.name == name)
    }
}

/// How long ago, said short: `now`, `4m`, `1h`, `2d`, `3w`.
pub fn ago(now_ms: u64, then_ms: u64) -> String {
    let s = now_ms.saturating_sub(then_ms) / 1000;
    match s {
        0..60 => "now".into(),
        60..3_600 => format!("{}m", s / 60),
        3_600..86_400 => format!("{}h", s / 3_600),
        86_400..1_209_600 => format!("{}d", s / 86_400),
        _ => format!("{}w", s / 604_800),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn bot_in(state: &str, machine: Option<&str>) -> Bot {
        let mut bot = Bot::of(&json!({"id": "b1", "name": "Ada", "state": state})).unwrap();
        bot.machine = machine.map(str::to_owned);
        bot
    }

    #[test]
    fn a_bot_of_a_machine_of_before_with_an_open_question_asks_as_the_bell_counts_it() {
        use crate::bots::face_of;
        use crate::face::Expression;
        // Its machine says no face: its state gives it, and what waits for the user makes it ask.
        let before = bot_in("at_rest", Some("server"));
        assert_eq!(before.expression, None);
        assert_eq!(face_of(&before, true), Expression::Asking);
        assert_eq!(face_of(&before, false), Expression::Awake);
        assert_eq!(
            face_of(&bot_in("working", Some("server")), false),
            Expression::Busy
        );
        // A face its machine says is the one shown, whatever waits.
        let said = Bot::of(&json!({"id": "b1", "name": "Ada", "state": "at_rest",
            "expression": "busy"}))
        .unwrap();
        assert_eq!(face_of(&said, false), Expression::Busy);
    }

    #[test]
    fn a_busy_bot_with_a_message_not_seen_draws_the_busy_face() {
        use crate::bots::face_of;
        use crate::face::Expression;
        // Its daemon says the message at once, in the middle of a turn: the face is not unread
        // for it, only for the expression its daemon says.
        let told = Bot::of(&json!({"id": "b1", "name": "Ada", "state": "working",
            "expression": "busy", "unread_since": 29}))
        .unwrap();
        assert_eq!(told.unread_since, Some(29));
        assert_eq!(face_of(&told, false), Expression::Busy);
        assert_eq!(told.status(false, Launched::default()), BotStatus::Working);
        // The turn over, the same message is the unread face.
        let over = Bot::of(&json!({"id": "b1", "name": "Ada", "state": "at_rest",
            "expression": "unread", "unread_since": 29}))
        .unwrap();
        assert_eq!(face_of(&over, false), Expression::Unread);
    }

    #[test]
    fn a_bot_s_status_follows_its_state_and_what_waits_for_the_user() {
        let none = Launched::default();
        assert_eq!(bot_in("at_rest", None).status(false, none), BotStatus::Idle);
        assert_eq!(
            bot_in("working", None).status(false, none),
            BotStatus::Working
        );
        assert_eq!(
            bot_in("at_rest", None).status(true, none),
            BotStatus::NeedsYou
        );
        assert_eq!(
            bot_in("offline", Some("Server")).status(true, none),
            BotStatus::Off(Some("Server".into())),
            "its machine's name as it is"
        );
    }

    #[test]
    fn a_bot_is_working_while_a_session_it_launched_works() {
        let launched = Launched {
            open: 1,
            working: true,
            needs_you: false,
        };
        assert_eq!(
            bot_in("at_rest", None).status(false, launched),
            BotStatus::Working
        );
    }

    #[test]
    fn a_bot_needs_you_while_a_session_it_launched_does() {
        let launched = Launched {
            open: 2,
            working: true,
            needs_you: true,
        };
        let status = bot_in("working", None).status(false, launched);
        assert_eq!(status, BotStatus::NeedsYou);
    }

    #[test]
    fn a_bot_s_line_says_only_how_many_of_its_sessions_are_open() {
        let open = |open| Launched {
            open,
            ..Launched::default()
        };
        assert_eq!(open(0).said(), None);
        assert_eq!(open(1).said().as_deref(), Some("1 session"));
        assert_eq!(open(2).said().as_deref(), Some("2 sessions"));
    }

    #[test]
    fn a_wait_on_a_pull_request_reads_its_repository() {
        let said = |on: Value| {
            Blocked::of(&json!({"by": ["Maya"], "why": "review of #12", "on": on, "since": 1}))
                .unwrap()
                .on
        };
        assert_eq!(
            said(json!({"kind": "pull_request", "repository": "web", "number": 12})),
            Some(WaitOn::PullRequest {
                repository: Some("web".into()),
                number: 12
            })
        );
        // From a daemon of before: the number alone.
        assert_eq!(
            said(json!({"kind": "pull_request", "number": 12})),
            Some(WaitOn::PullRequest {
                repository: None,
                number: 12
            })
        );
    }

    fn agent(id: &str, parent: Option<&str>, state: &str, workspace: Option<&str>) -> Value {
        json!({"id": id, "parent": parent, "state": state, "project": "app",
            "workspace": workspace, "created_at": 10, "active_at": 20})
    }

    fn build(agents: Value, approvals: Value, needs_user: &[&str]) -> Snapshot {
        Snapshot::build(Answers {
            projects: &json!({"projects": [{"name": "app", "folder": "/work/app"}]}),
            workspaces: &json!({"workspaces": [{"project": "app", "name": "login"}]}),
            agents: &agents,
            approvals: &approvals,
            vault_asks: &json!({"asks": []}),
            needs_user: &needs_user.iter().map(|id| id.to_string()).collect(),
            briefs: &HashMap::from([("r1".into(), "\n  Fix the login\nmore".into())]),
            commands: &json!({"commands": []}),
            subscriptions: &json!({"subscriptions": []}),
        })
    }

    fn listed(id: &str, project: &str, exchanged_at: u64) -> crate::machines::Listed {
        crate::machines::Listed {
            id: id.to_owned(),
            title: format!("Work {id}"),
            project: project.to_owned(),
            state: "idle".to_owned(),
            exchanged_at,
            created_at: 1,
            pilot: None,
            pilot_elsewhere: None,
            line: Value::Null,
            subscriptions: Value::Null,
            sub_agents: Value::Null,
            routine: false,
        }
    }

    #[test]
    fn a_usage_limit_is_said_once_for_its_sessions_and_bots_of_every_machine() {
        let clock = Clock {
            now: 0,
            offset: &|_| 0,
            twelve: false,
        };
        let quota = json!({"reset_at": 46_800_000, "resume": true, "limited_at": 0,
            "limit": "Weekly", "account": "Claude"});
        let agent = |id: &str| json!({"id": id, "parent": null, "project": "app", "state": "idle", "quota": quota});
        let mut machines = two_machines("online");
        let there = &mut machines.lists.machines[0].1[0];
        // Its line there, as its machine's ghost carries it: with no state.
        there.line = json!({"id": there.id, "quota": quota});
        let row = elsewhere_id("server", &there.id);
        let read = || build(json!({"agents": [agent("r1")]}), json!({}), &[]);

        // Alone, its row says it.
        let mut alone = read();
        alone.gather_limits(&clock);
        assert_eq!(alone.session("r1").unwrap().waits, "resumes at 13:00");
        assert!(alone.limits.is_empty());

        let mut all = read().with_lists(&machines, None);
        all.set_bots(
            &json!({"bots": [{"id": "b1", "name": "Ada", "state": "at_rest",
            "quota": quota}]}),
        );
        all.gather_limits(&clock);
        assert_eq!(all.limits.len(), 1);
        assert_eq!(all.limits[0].who, "2 sessions and Ada resume");
        assert_eq!(all.session("r1").unwrap().waits, "");
        let there = all.elsewhere(&row).unwrap();
        assert_eq!(
            (there.mark, there.waits.as_str()),
            (Some(AgentState::Waiting), "")
        );
        assert_eq!(all.bot_waits(&all.bots[0], &clock), None);
    }

    /// `server`, in `state`, listing a session in `app` and one in `site`; this machine's own
    /// list holding `r1`.
    fn two_machines(state: &str) -> crate::machines::Machines {
        crate::machines::Machines {
            this: Some("pc".to_owned()),
            machines: vec![crate::machines::Machine {
                name: "server".to_owned(),
                fingerprint: String::new(),
                state: state.to_owned(),
                since: Some(0),
                reason: None,
                role: Some("runner".to_owned()),
                linked: false,
                projects: None,
                version: None,
                behind: None,
            }],
            lists: crate::machines::Lists {
                this: vec![listed("r1", "app", 5)],
                machines: vec![(
                    "server".to_owned(),
                    vec![listed("s1", "app", 9_000_000), listed("s2", "site", 3)],
                )],
                ..crate::machines::Lists::default()
            },
            ..crate::machines::Machines::default()
        }
    }

    /// This machine `this`, with the other machines `lists` and their lists.
    fn machines_listing(
        this: &str,
        lists: Vec<(&str, Vec<crate::machines::Listed>)>,
    ) -> crate::machines::Machines {
        crate::machines::Machines {
            this: Some(this.to_owned()),
            machines: lists
                .iter()
                .map(|(name, _)| crate::machines::Machine {
                    name: (*name).to_owned(),
                    fingerprint: String::new(),
                    state: "online".to_owned(),
                    since: Some(0),
                    reason: None,
                    role: Some("runner".to_owned()),
                    linked: true,
                    projects: None,
                    version: None,
                    behind: None,
                })
                .collect(),
            lists: crate::machines::Lists {
                machines: lists
                    .into_iter()
                    .map(|(name, listed)| (name.to_owned(), listed))
                    .collect(),
                ..crate::machines::Lists::default()
            },
            ..crate::machines::Machines::default()
        }
    }

    /// `a1` of this machine, led by `r1` of `pc` stood in for here.
    fn led_from_pc() -> Value {
        let mut led = agent("a1", None, "idle", None);
        led["led_by"] = json!("r1@00aa");
        led["launched_by"] = json!("r1@00aa");
        led["launched_from"] = json!({"machine": "pc", "agent": "r1", "kind": "led"});
        json!({"agents": [led]})
    }

    #[test]
    fn a_session_led_from_another_machine_is_under_its_pilot_s_row() {
        let snapshot = build(led_from_pc(), json!({}), &[]).with_lists(
            &machines_listing("server", vec![("pc", vec![listed("r1", "app", 5)])]),
            None,
        );

        let led = snapshot.session("a1").unwrap();
        assert_eq!(led.pilot.as_deref(), Some("r1@pc"));
        assert_eq!(led.project, "app", "in its pilot's project row");
        assert_eq!(led.led_by.as_deref(), Some("Work r1"));
        assert!(!led.led_from_elsewhere);
        assert_eq!(
            led.tag.as_deref(),
            Some("server"),
            "with its machine's mark"
        );
        let app: Vec<&str> = snapshot
            .live_sessions_of("app")
            .iter()
            .map(|s| s.id.as_str())
            .collect();
        // Led from another machine, it is in its pilot's panel as a local one is: no row of the
        // sidebar (#1537).
        assert!(app.contains(&"r1@pc") && !app.contains(&"a1"), "{app:?}");
        let lines = crate::leads::led_lines_of(&snapshot, "r1@pc");
        let keys: Vec<&str> = lines.iter().map(|line| line.key.as_str()).collect();
        assert_eq!(keys, ["a1"]);
    }

    #[test]
    fn a_session_led_on_another_machine_is_in_its_pilot_s_panel_and_not_in_the_sidebar() {
        let mut led = listed("s2", "app", 4);
        led.pilot = Some("r1".to_owned());
        let snapshot = build(json!({"agents": []}), json!({}), &[]).with_lists(
            &machines_listing("server", vec![("pc", vec![listed("r1", "app", 5), led])]),
            None,
        );

        let app: Vec<&str> = snapshot
            .live_sessions_of("app")
            .iter()
            .map(|s| s.id.as_str())
            .collect();
        assert_eq!(app, ["r1@pc"]);
        // Its pilot's page is that machine's: its tree holds it by its id there, and its title
        // comes from its line.
        let lines = crate::leads::led_lines_of(&snapshot, "r1@pc");
        let keys: Vec<(&str, &str)> = lines
            .iter()
            .map(|line| (line.key.as_str(), line.title.as_str()))
            .collect();
        assert_eq!(keys, [("s2", "Work s2")]);
    }

    /// The row of `s1` of `pc`, a session holding the ticket #5, as `server` lists it, its line
    /// saying it was titled by `titled_by`.
    fn row_of_pc_titled_by(titled_by: Value) -> Session {
        let mut line = agent("s1", None, "idle", None);
        line["subject"] = json!({"kind": "ticket", "key": "#5", "title": "The login fails"});
        line["title"] = json!("Move the site to Astro");
        line["titled_by"] = titled_by;
        let mut session = listed("s1", "app", 5);
        session.title = "Move the site to Astro".to_owned();
        session.line = line;
        let machines = machines_listing("server", vec![("pc", vec![session])]);
        let snapshot = build(json!({"agents": []}), json!({}), &[]).with_lists(&machines, None);
        let row = snapshot.elsewhere.iter().find(|s| s.id == "s1@pc");
        row.expect("its row, of the list of pc").clone()
    }

    #[test]
    fn a_title_an_agent_of_another_machine_gave_in_its_first_turn_leaves_the_ticket_s_title() {
        let row = row_of_pc_titled_by(json!("agent"));
        assert!(!row.renamed);
        assert_eq!(
            first_line(row.subject.as_ref(), row.renamed, false, &row.title),
            "The login fails"
        );
    }

    #[test]
    fn a_session_on_another_machine_renamed_by_its_agent_after_its_first_turn_shows_the_new_title()
    {
        // Its machine stores that title `by` `user`, as Rename… does.
        let row = row_of_pc_titled_by(json!("user"));
        assert!(row.renamed);
        assert_eq!(
            first_line(row.subject.as_ref(), row.renamed, false, &row.title),
            "Move the site to Astro"
        );
    }

    /// `c1` of this machine, a child `b1` of `pc` launched here, whose tree's root there is `b0`.
    fn child_from_pc() -> Value {
        let mut child = agent("c1", None, "working", None);
        child["depth"] = json!(1);
        child["launched_from"] =
            json!({"machine": "pc", "agent": "b1", "kind": "child", "session": "b0"});
        json!({"agents": [agent("r1", None, "idle", None), child]})
    }

    #[test]
    fn a_child_launched_from_another_machine_leaves_the_sidebar_once_its_launcher_is_a_row() {
        // `pc` does not list its launcher's session yet: the child keeps a row, as any session
        // whose launcher is no row does.
        let machines = machines_listing("server", vec![("pc", vec![])]);
        let snapshot = build(child_from_pc(), json!({}), &[])
            .with_elsewhere(&machines)
            .with_lists(&machines, None);
        assert_eq!(in_the_sidebar(&snapshot), ["c1", "r1"]);

        let machines = machines_listing("server", vec![("pc", vec![listed("b0", "app", 5)])]);
        let snapshot = build(child_from_pc(), json!({}), &[])
            .with_elsewhere(&machines)
            .with_lists(&machines, None);
        assert_eq!(in_the_sidebar(&snapshot), ["b0@pc", "r1"]);
        assert!(snapshot.session("c1").is_some(), "still known");
    }

    #[test]
    fn a_child_launched_on_another_machine_is_in_its_launcher_s_panel_and_not_in_the_sidebar() {
        // On `pc`, its launcher's machine: the launch of `r1` on `server` is its child.
        let mut machines = two_machines("online");
        machines.launches = vec![crate::machines::Launched {
            machine: "server".into(),
            caller: "r1".into(),
            kind: "child".into(),
            title: "Render the year".into(),
            agent: "c1".into(),
            state: "started".into(),
            heard: None,
            heard_at: None,
            at: 1,
            making: None,
        }];
        let snapshot = build(
            json!({"agents": [agent("r1", None, "idle", None)]}),
            json!({"requests": []}),
            &[],
        )
        .with_elsewhere(&machines)
        .with_lists(&machines, None);

        assert!(!in_the_sidebar(&snapshot).contains(&"c1@server".to_owned()));
        let agents = remote_agents(&machines);
        assert!(
            agents
                .iter()
                .any(|found| found.agent == "c1" && found.caller == "r1"),
            "{agents:?}"
        );
    }

    #[test]
    fn an_ended_launch_is_in_no_panel_on_any_machine() {
        // On its launcher's machine: a child that ended with its report is no row of the panel.
        let mut machines = two_machines("online");
        let launch = |agent: &str, state: &str, heard: Option<&str>| crate::machines::Launched {
            machine: "server".into(),
            caller: "r1".into(),
            kind: "child".into(),
            title: "Render the year".into(),
            agent: agent.into(),
            state: state.into(),
            heard: heard.map(str::to_owned),
            heard_at: None,
            at: 1,
            making: None,
        };
        machines.launches = vec![
            launch("c1", "ended", Some("child-report")),
            launch("c2", "started", None),
        ];
        let live: Vec<String> = remote_agents(&machines)
            .into_iter()
            .map(|found| found.agent)
            .collect();
        assert_eq!(live, ["c2"]);

        // On the machine it runs on: the same child, ended, is none either.
        let mut ended = agent("c3", None, "ended", None);
        ended["launched_from"] =
            json!({"machine": "pc", "agent": "b1", "session": "s9", "kind": "child"});
        let mut live = agent("c4", None, "idle", None);
        live["launched_from"] =
            json!({"machine": "pc", "agent": "b1", "session": "s9", "kind": "child"});
        let snapshot = build(json!({"agents": [ended, live]}), json!({}), &[]);
        let mut here = two_machines("online");
        here.this = Some("server".into());
        let there: Vec<String> = launched_here(&snapshot, &here)
            .into_iter()
            .map(|found| found.agent)
            .collect();
        assert_eq!(there, ["c4"]);
    }

    #[test]
    fn a_session_led_from_a_machine_that_does_not_list_its_pilot_says_who_leads_it() {
        let snapshot = build(led_from_pc(), json!({}), &[])
            .with_lists(&machines_listing("server", vec![("pc", vec![])]), None);

        let led = snapshot.session("a1").unwrap();
        assert!(led.led_from_elsewhere, "a root that says who leads it");
        assert_eq!(led.led_by.as_deref(), Some("agent r1 of pc"));
        assert_eq!(led.tag, None);
    }

    #[test]
    fn a_detached_session_of_another_machine_s_pilot_is_under_no_row() {
        let mut detached = agent("a1", None, "idle", None);
        detached["launched_by"] = json!("r1@00aa");
        detached["launched_from"] = json!({"machine": "pc", "agent": "r1", "kind": "handed"});
        let snapshot = build(json!({"agents": [detached]}), json!({}), &[]).with_lists(
            &machines_listing("server", vec![("pc", vec![listed("r1", "app", 5)])]),
            None,
        );

        let led = snapshot.session("a1").unwrap();
        assert_eq!(led.pilot, None);
        assert!(!led.led_from_elsewhere);
    }

    #[test]
    fn a_session_led_from_a_third_machine_is_under_its_pilot_s_row() {
        let mut led = listed("s1", "app", 9);
        led.pilot_elsewhere = Some(("pc".to_owned(), "r1".to_owned()));
        let snapshot = build(json!({"agents": []}), json!({}), &[]).with_lists(
            &machines_listing(
                "lab",
                vec![("server", vec![led]), ("pc", vec![listed("r1", "app", 5)])],
            ),
            None,
        );

        let row = snapshot.elsewhere("s1@server").unwrap();
        assert_eq!(row.pilot.as_deref(), Some("r1@pc"));
        assert_eq!(row.led_by.as_deref(), Some("Work r1"));
        assert_eq!(row.tag.as_deref(), Some("server"));
    }

    #[test]
    fn a_list_never_puts_a_row_under_a_session_it_does_not_hold() {
        // Under a session of this machine: its own launches say that, never another's list.
        let mut here = listed("s1", "app", 9);
        here.pilot_elsewhere = Some(("pc".to_owned(), "r1".to_owned()));
        // Under a session its pilot's machine does not list.
        let mut unknown = listed("s2", "app", 9);
        unknown.pilot_elsewhere = Some(("lab".to_owned(), "r9".to_owned()));
        // Under a session of its own machine's, said as another machine's.
        let mut itself = listed("s3", "app", 9);
        itself.pilot_elsewhere = Some(("server".to_owned(), "s1".to_owned()));
        let snapshot = build(
            json!({"agents": [agent("r1", None, "idle", None)]}),
            json!({}),
            &[],
        )
        .with_lists(
            &machines_listing(
                "pc",
                vec![
                    ("server", vec![here, unknown, itself]),
                    ("lab", vec![listed("r1", "app", 5)]),
                ],
            ),
            None,
        );

        for id in ["s1@server", "s2@server", "s3@server"] {
            assert_eq!(snapshot.elsewhere(id).unwrap().pilot, None, "{id}");
        }
    }

    /// A listed session `id`, said to be led by the session `by.1` of the machine `by.0`.
    fn led_by(id: &str, by: (&str, &str)) -> crate::machines::Listed {
        let mut led = listed(id, "app", 9);
        led.pilot_elsewhere = Some((by.0.to_owned(), by.1.to_owned()));
        led
    }

    /// How many steps each row of the snapshot's rows takes up its pilots to a root, `None` for
    /// a row whose pilots never end: a loop no row of which is a root.
    fn depths(snapshot: &Snapshot) -> Vec<(String, Option<usize>)> {
        let rows: Vec<&Session> = snapshot
            .sessions
            .iter()
            .chain(&snapshot.elsewhere)
            .collect();
        rows.iter()
            .map(|row| {
                let mut at = *row;
                let mut steps = 0;
                while let Some(pilot) = at.pilot.as_deref() {
                    steps += 1;
                    if steps > rows.len() {
                        return (row.id.clone(), None);
                    }
                    match rows.iter().find(|other| other.id == pilot) {
                        Some(next) => at = next,
                        None => break,
                    }
                }
                (row.id.clone(), Some(steps))
            })
            .collect()
    }

    #[test]
    fn a_pilot_loop_across_machines_hides_no_row() {
        // server's list says its s1 is led by lab's r1; lab's says its r1 is led by s1 of server.
        // One of them lies: neither row may leave the sidebar of a third machine.
        let snapshot = build(json!({"agents": []}), json!({}), &[]).with_lists(
            &machines_listing(
                "pc",
                vec![
                    ("server", vec![led_by("s1", ("lab", "r1"))]),
                    ("lab", vec![led_by("r1", ("server", "s1"))]),
                ],
            ),
            None,
        );

        let depths = depths(&snapshot);
        assert!(
            depths.iter().all(|(_, depth)| depth.is_some()),
            "every row ends at a root: {depths:?}"
        );
        assert!(
            depths.iter().any(|(_, depth)| *depth == Some(0)),
            "{depths:?}"
        );
        let tied = ["s1@server", "r1@lab"]
            .into_iter()
            .filter(|id| snapshot.elsewhere(id).unwrap().pilot.is_some())
            .count();
        assert_eq!(
            tied, 1,
            "the edge that closes the loop is dropped, not both"
        );
    }

    #[test]
    fn a_pilot_loop_of_three_machines_hides_no_row() {
        let snapshot = build(json!({"agents": []}), json!({}), &[]).with_lists(
            &machines_listing(
                "pc",
                vec![
                    ("server", vec![led_by("s1", ("lab", "r1"))]),
                    ("lab", vec![led_by("r1", ("dock", "d1"))]),
                    ("dock", vec![led_by("d1", ("server", "s1"))]),
                ],
            ),
            None,
        );

        let depths = depths(&snapshot);
        assert!(
            depths.iter().all(|(_, depth)| depth.is_some()),
            "every row ends at a root: {depths:?}"
        );
        assert!(
            depths.iter().any(|(_, depth)| *depth == Some(0)),
            "{depths:?}"
        );
        let tied = ["s1@server", "r1@lab", "d1@dock"]
            .into_iter()
            .filter(|id| snapshot.elsewhere(id).unwrap().pilot.is_some())
            .count();
        assert_eq!(tied, 2, "one edge of the three is dropped");
    }

    #[test]
    fn the_sessions_of_every_machine_are_one_list_by_project() {
        let snapshot = build(
            json!({"agents": [agent("r1", None, "idle", None)]}),
            json!({}),
            &[],
        )
        .with_lists(&two_machines("online"), None);

        let names: Vec<&str> = snapshot.projects.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(
            names,
            ["app", "site"],
            "a project of the server only is a group"
        );
        let app: Vec<&str> = snapshot
            .live_sessions_of("app")
            .iter()
            .map(|s| s.id.as_str())
            .collect();
        assert_eq!(app, ["s1@server", "r1"], "by last exchange");
        let there = snapshot.elsewhere("s1@server").unwrap();
        assert_eq!(there.tag.as_deref(), Some("server"));
        assert!(!there.elsewhere.as_ref().unwrap().offline);
        assert_eq!(snapshot.session("r1").unwrap().tag, None);
    }

    #[test]
    fn a_session_of_a_machine_that_is_off_is_greyed_with_since_when() {
        let snapshot =
            build(json!({"agents": []}), json!({}), &[]).with_lists(&two_machines("offline"), None);

        let there = snapshot.elsewhere("s1@server").unwrap();
        let said = there.elsewhere.as_ref().unwrap();
        assert!(said.offline);
        assert!(said.state.starts_with("offline since "), "{}", said.state);
        assert_eq!(there.mark, None);
    }

    #[test]
    fn with_another_machine_in_front_its_rows_carry_its_name_and_this_one_s_are_listed() {
        let snapshot = build(
            json!({"agents": [agent("s1", None, "idle", None)]}),
            json!({}),
            &[],
        )
        .with_lists(&two_machines("online"), Some("server"));

        assert_eq!(
            snapshot.session("s1").unwrap().tag.as_deref(),
            Some("server")
        );
        let here = snapshot.elsewhere("r1@pc").unwrap();
        assert_eq!(here.tag, None);
        assert!(here.elsewhere.as_ref().unwrap().here);
        // The machine in front is read whole: its list is not added again.
        assert!(snapshot.elsewhere("s1@server").is_none());
    }

    fn held(name: &str, remotes: &[&str]) -> crate::machines::MachineProject {
        crate::machines::MachineProject {
            name: name.to_owned(),
            remotes: remotes.iter().map(|r| (*r).to_owned()).collect(),
        }
    }

    /// `pc` holding `app` and `server` holding `held_there`, each one session of its project.
    fn with_projects(
        state: &str,
        this: Vec<crate::machines::MachineProject>,
        there: Vec<crate::machines::MachineProject>,
    ) -> Snapshot {
        let mut machines = two_machines(state);
        machines.lists.this_projects = this;
        machines.lists.projects = vec![("server".to_owned(), there)];
        build(
            json!({"agents": [agent("r1", None, "idle", None)]}),
            json!({}),
            &[],
        )
        .with_lists(&machines, None)
    }

    fn homes_of(snapshot: &Snapshot, row: &str) -> Vec<String> {
        snapshot
            .projects
            .iter()
            .find(|project| project.name == row)
            .map(|project| project.homes.iter().map(|h| h.machine.clone()).collect())
            .unwrap_or_default()
    }

    #[test]
    fn one_project_on_two_machines_is_one_row_with_both_machines() {
        // Another name there, the same repositories: one project.
        let snapshot = with_projects(
            "online",
            vec![held("app", &["git.example/acme/app"])],
            vec![
                held("app", &["git.example/acme/app"]),
                held("site", &["git.example/acme/site"]),
            ],
        );
        let names: Vec<&str> = snapshot.projects.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["app", "site"]);
        assert_eq!(
            homes_of(&snapshot, "app"),
            ["pc", "server"],
            "this one first"
        );
        assert_eq!(homes_of(&snapshot, "site"), ["server"]);
        let app = &snapshot.projects[0];
        assert!(
            !app.folder.is_empty(),
            "the row is this machine's own project"
        );
        assert!(!app.offline());
        // The server's session sits in the one row.
        let rows: Vec<&str> = snapshot
            .live_sessions_of("app")
            .iter()
            .map(|s| s.id.as_str())
            .collect();
        assert_eq!(rows, ["s1@server", "r1"]);
        assert_eq!(snapshot.machine_of(snapshot.session("r1").unwrap()), "pc");
        assert_eq!(
            snapshot.machine_of(snapshot.elsewhere("s1@server").unwrap()),
            "server"
        );
    }

    #[test]
    fn the_same_repositories_under_another_name_are_one_project() {
        let snapshot = with_projects(
            "online",
            vec![held("app", &["git.example/acme/app"])],
            vec![held("ledgerly", &["git.example/acme/app"])],
        );
        // The server's list names its project `ledgerly`; its session says `app`, which that list
        // does not hold, so it is a row of its own, not the project's.
        assert_eq!(homes_of(&snapshot, "app"), ["pc", "server"]);
    }

    #[test]
    fn two_projects_of_one_name_but_other_repositories_are_told_apart() {
        let snapshot = with_projects(
            "online",
            vec![held("app", &["git.example/acme/app"])],
            vec![held("app", &["git.example/other/app"])],
        );
        let rows: Vec<(&str, &str)> = snapshot
            .projects
            .iter()
            .map(|p| (p.name.as_str(), p.title()))
            .collect();
        // `site` is the server's second session's project, which its list does not hold.
        assert_eq!(
            rows,
            [("app", "app"), ("app@server", "app"), ("site", "site")]
        );
        assert_eq!(homes_of(&snapshot, "app"), ["pc"]);
        assert_eq!(homes_of(&snapshot, "app@server"), ["server"]);
        assert_eq!(snapshot.projects[1].apart.as_deref(), Some("server"));
        // The server's session goes to the server's row.
        let there: Vec<&str> = snapshot
            .live_sessions_of("app@server")
            .iter()
            .map(|s| s.id.as_str())
            .collect();
        assert_eq!(there, ["s1@server"]);
    }

    #[test]
    fn a_project_with_no_remote_is_the_same_as_none_other() {
        let snapshot = with_projects("online", vec![held("app", &[])], vec![held("app", &[])]);
        assert_eq!(homes_of(&snapshot, "app"), ["pc"]);
        assert_eq!(homes_of(&snapshot, "app@server"), ["server"]);
    }

    #[test]
    fn a_machine_that_lists_no_projects_is_matched_by_name() {
        let snapshot = with_projects(
            "online",
            vec![held("app", &["git.example/acme/app"])],
            vec![],
        );
        assert_eq!(homes_of(&snapshot, "app"), ["pc", "server"]);
    }

    #[test]
    fn a_project_of_an_offline_machine_is_greyed_with_since_when() {
        let snapshot = with_projects(
            "offline",
            vec![held("app", &["git.example/acme/app"])],
            vec![
                held("app", &["git.example/acme/app"]),
                held("site", &["git.example/acme/site"]),
            ],
        );
        let find = |name: &str| snapshot.projects.iter().find(|p| p.name == name).unwrap();
        // `site` is the server's alone: greyed. `app` is this machine's too: not.
        assert!(find("site").offline());
        assert!(!find("app").offline());
        let server = snapshot
            .homes
            .iter()
            .find(|h| h.machine == "server")
            .unwrap();
        assert!(server.offline);
        assert!(
            server.said().starts_with("server · offline since "),
            "{}",
            server.said()
        );
    }

    #[test]
    fn with_no_other_machine_no_row_is_marked() {
        let machines = crate::machines::Machines {
            this: Some("pc".to_owned()),
            ..crate::machines::Machines::default()
        };
        let snapshot = build(json!({"agents": []}), json!({}), &[]).with_lists(&machines, None);
        assert!(snapshot.homes.is_empty());
        assert!(snapshot.projects.iter().all(|p| p.homes.is_empty()));
    }

    #[test]
    fn the_bell_is_the_notifications_the_daemon_kept_with_their_counts() {
        let mut snapshot = Snapshot::default();
        snapshot.set_notifications(&json!({"unread": {"needs_you": 2, "new": 5},
            "notifications": [
            {"id": 7, "at": 30, "kind": "request", "session": "r1", "project": "app",
                "workspace": null, "title": "Request #3 waits for you",
                "excerpt": "Read .env", "read_at": null, "resolved": false,
                "needs_you": true},
            {"id": 8, "at": 40, "kind": "report", "session": null, "project": null,
                "workspace": null, "title": "Reported", "excerpt": "", "read_at": 41,
                "resolved": false, "needs_you": false}]}));
        assert_eq!(snapshot.unread, (2, 5));
        assert_eq!(snapshot.bell.len(), 2);
        let first = &snapshot.bell[0];
        assert_eq!(first.key, "n-7");
        assert_eq!(first.session.as_deref(), Some("r1"));
        assert_eq!(first.label, "Request #3 waits for you");
        assert_eq!(first.detail, "Read .env");
        assert!(first.waits() && !first.read && !first.resolved);
        let second = &snapshot.bell[1];
        assert!(second.read && second.session.is_none() && !second.waits());
    }

    #[test]
    fn a_session_whose_root_ended_or_failed_is_ended() {
        let snapshot = build(
            json!({"agents": [agent("r1", None, "ended", Some("login")),
                agent("r2", None, "failed", None), agent("r3", None, "idle", None),
                agent("c1", Some("r3"), "ended", None)]}),
            json!({"requests": []}),
            &[],
        );
        let ended: Vec<(&str, bool)> = snapshot
            .sessions
            .iter()
            .map(|s| (s.id.as_str(), s.ended))
            .collect();
        assert_eq!(ended, [("r1", true), ("r2", true), ("r3", false)]);
    }

    #[test]
    fn a_request_of_a_child_marks_its_root_and_says_what_it_waits_on() {
        let snapshot = build(
            json!({"agents": [agent("r1", None, "idle", Some("login")),
                agent("c1", Some("r1"), "idle", Some("login"))]}),
            json!({"requests": [{"number": 3, "agent": "c1", "tool": "fs_read",
                "call": {"path": ".env"},
                "reasons": [".env is a sensitive place (.env)"], "created_at": 30}]}),
            &["r1"],
        );
        assert_eq!(snapshot.sessions.len(), 1, "a child is not a session");
        assert_eq!(snapshot.sessions[0].mark, Some(AgentState::NeedsYou));
        assert_eq!(snapshot.sessions[0].title, "Fix the login");
        assert_eq!(snapshot.sessions[0].mark_said, "Needs you: a permission");
        assert_eq!(snapshot.root_of("c1"), "r1");
    }

    #[test]
    fn a_held_web_call_says_the_url_it_reads_or_the_words_it_searches() {
        let asked = |call: Value| {
            crate::session_link::Request::of(&json!({"number": 1, "agent": "r1", "tool": "web",
                "call": call, "reasons": [], "created_at": 1}))
            .asked()
        };
        assert_eq!(
            asked(json!({"action": "read", "url": "https://docs.example/a?d=1"})),
            "Read https://docs.example/a?d=1"
        );
        assert_eq!(
            asked(json!({"action": "search", "query": "tokio select"})),
            "Search the web for tokio select"
        );
    }

    #[test]
    fn a_held_connection_call_names_the_connection_the_action_and_its_arguments() {
        let request = crate::session_link::Request::of(&json!({"number": 1, "agent": "r1",
            "tool": "conn_almanac", "call": {"action": "write",
                "arguments": {"text": "the login decision"}},
            "reasons": [], "created_at": 1}));
        assert_eq!(request.asked(), "Call write on the connection almanac");
        assert_eq!(
            request.call_line(),
            r#"almanac write {"text":"the login decision"}"#
        );
    }

    fn rang(data: Value) -> Rang {
        Rang::of(&flottille_protocol::Event {
            seq: 3,
            at: 30,
            name: "notification.rang".into(),
            data,
        })
        .unwrap()
    }

    #[test]
    fn the_first_toast_after_the_quiet_says_how_many_waited() {
        let toast = rang(json!({"id": 4, "in": "window", "title": "Reported",
            "excerpt": "Login fixed.", "waited": 3}));
        assert_eq!(toast.waited, 3);
        assert_eq!(
            toast.detail().as_deref(),
            Some("Login fixed.\n3 new while quiet")
        );
        let bare = rang(
            json!({"id": 5, "in": "window", "title": "Reported", "excerpt": "",
            "waited": 1}),
        );
        assert_eq!(bare.detail().as_deref(), Some("1 new while quiet"));
    }

    #[test]
    fn a_toast_that_followed_no_quiet_says_only_what_it_is_about() {
        let toast = rang(json!({"id": 4, "in": "window", "title": "Reported",
            "excerpt": "Login fixed.", "waited": 0}));
        assert_eq!(toast.detail().as_deref(), Some("Login fixed."));
        let empty = rang(json!({"id": 4, "in": "window", "title": "Reported"}));
        assert_eq!(empty.detail(), None);
    }

    fn served(tool: &str, arguments: Value, outcome: &str) -> flottille_protocol::Event {
        flottille_protocol::Event {
            seq: 9,
            at: 90,
            name: "agent.tool_served".into(),
            data: json!({"agent": "c1", "tool": tool, "arguments": arguments,
                "outcome": outcome}),
        }
    }

    #[test]
    fn a_ticket_or_a_pull_request_written_is_said_with_an_excerpt() {
        let said = |tool: &str, arguments: Value| {
            Forged::of(&served(tool, arguments, "ok")).map(|f| (f.said, f.excerpt, f.ticket))
        };
        assert_eq!(
            said(
                "forge",
                json!({"action": "create", "title": "Add the login page"})
            ),
            Some((
                "Opened a pull request".into(),
                "Add the login page".into(),
                false
            ))
        );
        assert_eq!(
            said(
                "forge",
                json!({"action": "comment", "number": 12, "body": "Fixed\n  the  test"})
            ),
            Some((
                "Commented on a pull request".into(),
                "#12: Fixed the test".into(),
                false
            ))
        );
        assert_eq!(
            said(
                "forge",
                json!({"action": "run", "pipeline": "custom: deploy-preview"})
            ),
            Some((
                "Ran a pipeline".into(),
                "custom: deploy-preview".into(),
                false
            ))
        );
        assert_eq!(
            said("tickets", json!({"action": "close"})),
            Some(("Closed a ticket".into(), "its ticket".into(), true))
        );
        assert_eq!(
            said(
                "tickets",
                json!({"action": "status", "ticket": "ABC-1", "status": "In Progress"})
            ),
            Some(("Moved a ticket".into(), "ABC-1: In Progress".into(), true))
        );
        assert_eq!(
            said(
                "tickets",
                json!({"action": "comment", "ticket": "#4", "body": ""})
            ),
            Some(("Commented on a ticket".into(), "#4".into(), true))
        );
        let long = "word ".repeat(60);
        let (_, excerpt, _) = said("tickets", json!({"action": "create", "title": long})).unwrap();
        assert!(
            excerpt.ends_with('…') && excerpt.chars().count() == 121,
            "{excerpt}"
        );
    }

    #[test]
    fn an_agent_s_reply_to_a_thread_rings_the_bell() {
        let said = |arguments: Value, outcome: &str| {
            Forged::of(&served("forge", arguments, outcome)).map(|f| (f.said, f.excerpt, f.ticket))
        };
        assert_eq!(
            said(
                json!({"action": "reply", "number": 12, "thread": "PRRT_1", "body": "Renamed."}),
                "ok"
            ),
            Some((
                "Replied in a review thread".into(),
                "#12: Renamed.".into(),
                false
            ))
        );
        assert_eq!(
            said(
                json!({"action": "resolve", "number": 12, "thread": "PRRT_1", "resolved": true}),
                "ok"
            ),
            Some(("Resolved a review thread".into(), "#12".into(), false))
        );
        assert_eq!(
            said(
                json!({"action": "resolve", "number": 12, "thread": "PRRT_1", "resolved": false}),
                "ok"
            ),
            Some(("Opened a review thread again".into(), "#12".into(), false))
        );
        // Held or refused, it changed nothing.
        for outcome in ["held", "refused"] {
            assert_eq!(
                said(
                    json!({"action": "reply", "number": 12, "body": "x"}),
                    outcome
                ),
                None
            );
        }
    }

    #[test]
    fn the_window_links_a_pipeline_run_and_shows_stop_and_step() {
        let mut ran = served(
            "forge",
            json!({"action": "run", "pipeline": "custom: deploy-preview"}),
            "ok",
        );
        ran.data["link"] = json!("https://bitbucket.org/acme/api/pipelines/results/43");
        let ran = Forged::of(&ran).unwrap();
        assert_eq!(ran.said, "Ran a pipeline");
        assert_eq!(
            ran.excerpt,
            "custom: deploy-preview https://bitbucket.org/acme/api/pipelines/results/43"
        );
        let said = |arguments: Value| {
            Forged::of(&served("forge", arguments, "ok")).map(|f| (f.said, f.excerpt, f.ticket))
        };
        assert_eq!(
            said(json!({"action": "stop", "repository": "api", "run": 7})),
            Some(("Stopped a pipeline".into(), "run 7: api".into(), false))
        );
        assert_eq!(
            said(json!({"action": "step", "run": 77, "step": "e2e", "do": "rerun"})),
            Some(("Ran a job again".into(), "run 77: e2e".into(), false))
        );
        // A step that waits is started by nobody: that call is refused, and says nothing.
        assert_eq!(
            said(json!({"action": "step", "run": 77, "step": "e2e", "do": "start"})),
            None
        );
    }

    #[test]
    fn a_read_a_held_call_and_a_re_run_of_checks_are_no_change() {
        let none = |tool: &str, action: &str, outcome: &str| {
            Forged::of(&served(tool, json!({"action": action}), outcome)).is_none()
        };
        assert!(none("forge", "show", "ok"));
        assert!(none("tickets", "list", "ok"));
        assert!(none("forge", "create", "held"));
        assert!(none("forge", "create", "refused"));
        assert!(none("forge", "checks", "ok"));
        assert!(none("fs_write", "", "ok"));
    }

    #[test]
    fn a_working_child_makes_its_session_run() {
        let snapshot = build(
            json!({"agents": [agent("r1", None, "idle", None),
                agent("c1", Some("r1"), "working", None)]}),
            json!({"requests": []}),
            &[],
        );
        assert_eq!(snapshot.sessions[0].mark, Some(AgentState::Running));
        assert_eq!(snapshot.sessions[0].place, None);
    }

    #[test]
    fn a_child_that_ended_after_reporting_does_not_make_its_session_run() {
        let mut child = agent("c1", Some("r1"), "ended", None);
        child["state_reason"] = json!("it reported");
        let snapshot = build(
            json!({"agents": [agent("r1", None, "idle", None), child]}),
            json!({"requests": []}),
            &[],
        );
        assert_eq!(snapshot.sessions[0].mark, None);
    }

    #[test]
    fn an_ended_session_has_no_mark_whatever_its_tree_still_says() {
        let snapshot = build(
            json!({"agents": [agent("r1", None, "ended", None),
                agent("c1", Some("r1"), "working", None)]}),
            json!({"requests": []}),
            &["r1"],
        );
        assert!(snapshot.sessions[0].ended);
        assert_eq!(snapshot.sessions[0].mark, None);
    }

    #[test]
    fn a_session_needs_the_user_when_the_daemon_says_its_root_does() {
        let agents = json!({"agents": [agent("r1", None, "idle", None)]});
        let said = build(agents.clone(), json!({"requests": []}), &["r1"]);
        assert_eq!(said.sessions[0].mark, Some(AgentState::NeedsYou));
        assert!(
            said.bell.is_empty(),
            "the notifications are the centre's, set apart"
        );
        let not_said = build(agents, json!({"requests": []}), &[]);
        assert_eq!(not_said.sessions[0].mark, None);
    }

    #[test]
    fn a_root_started_with_a_greeting_is_named_by_its_id_as_one_without_a_brief_is() {
        let snapshot = Snapshot::build(Answers {
            projects: &json!({"projects": []}),
            workspaces: &json!({"workspaces": []}),
            agents: &json!({"agents": [agent("r2", None, "idle", None)]}),
            approvals: &json!({"requests": []}),
            vault_asks: &json!({"asks": []}),
            needs_user: &HashSet::new(),
            briefs: &HashMap::from([("r2".into(), "Hello".into())]),
            commands: &json!({"commands": []}),
            subscriptions: &json!({"subscriptions": []}),
        });
        assert_eq!(snapshot.sessions[0].title, "agent r2");
    }

    #[test]
    fn the_title_the_daemon_says_is_the_one_shown() {
        let mut root = agent("r1", None, "idle", None);
        root["title"] = json!("Login");
        root["launched_by"] = json!("r0");
        root["shown_title"] = json!("Rework the login page");
        let mut silent = agent("r2", None, "idle", None);
        silent["shown_title"] = json!("");
        let snapshot = build(json!({"agents": [root, silent]}), json!({}), &[]);
        let title = |id: &str| snapshot.session(id).unwrap().title.clone();
        assert_eq!(title("r1"), "Rework the login page");
        assert_eq!(title("r2"), "agent r2", "it has none yet");
    }

    #[test]
    fn until_titled_a_session_keeps_the_first_line_of_its_message() {
        let mut titled = agent("r1", None, "idle", None);
        let untitled = build(
            json!({"agents": [titled.clone()]}),
            json!({"requests": []}),
            &[],
        );
        assert_eq!(untitled.sessions[0].title, "Fix the login");
        titled["title"] = json!("Rework the login");
        titled["titled_by"] = json!("agent");
        let snapshot = build(
            json!({"agents": [titled.clone()]}),
            json!({"requests": []}),
            &[],
        );
        assert_eq!(snapshot.sessions[0].title, "Rework the login");
        titled["title"] = json!("Login, again");
        titled["titled_by"] = json!("user");
        let snapshot = build(json!({"agents": [titled]}), json!({"requests": []}), &[]);
        assert_eq!(snapshot.sessions[0].title, "Login, again");
    }

    #[test]
    fn a_root_without_a_brief_is_named_by_its_id() {
        let snapshot = build(
            json!({"agents": [agent("r2", None, "idle", None)]}),
            json!({"requests": []}),
            &[],
        );
        assert_eq!(snapshot.sessions[0].title, "agent r2");
        assert_eq!(snapshot.projects[0].workspaces, ["login"]);
    }

    #[test]
    fn a_session_an_agent_started_keeps_its_title_and_names_the_agent_that_started_it() {
        let mut started = agent("r2", None, "idle", None);
        started["launched_by"] = json!("r1");
        let mut child = agent("c1", Some("r1"), "idle", None);
        child["title"] = json!("planner");
        let mut by_child = agent("r3", None, "idle", None);
        by_child["launched_by"] = json!("c1");
        let snapshot = Snapshot::build(Answers {
            projects: &json!({"projects": []}),
            workspaces: &json!({"workspaces": []}),
            agents: &json!({"agents": [agent("r1", None, "idle", None), started, child, by_child]}),
            approvals: &json!({"requests": []}),
            vault_asks: &json!({"asks": []}),
            needs_user: &HashSet::new(),
            briefs: &HashMap::from([
                ("r1".into(), "Lead the work".into()),
                ("r2".into(), "Write the docs\nwith care".into()),
            ]),
            commands: &json!({"commands": []}),
            subscriptions: &json!({"subscriptions": []}),
        });
        let by = |id: &str| snapshot.session(id).unwrap().started_by.clone();
        assert_eq!(snapshot.session("r2").unwrap().title, "Write the docs");
        assert_eq!(by("r2").as_deref(), Some("Lead the work"));
        assert_eq!(by("r3").as_deref(), Some("planner"));
        assert_eq!(by("r1"), None, "a session the user started names nobody");
    }

    #[test]
    fn a_child_of_another_machine_s_agent_is_said_as_its_child() {
        let mut child = agent("r1", None, "working", None);
        child["depth"] = json!(1);
        child["launched_from"] = json!({"machine": "pc", "agent": "b1", "kind": "child"});
        let mut led = agent("r2", None, "idle", None);
        led["launched_from"] = json!({"machine": "pc", "agent": "b1", "kind": "led"});
        // Made, its launch not yet naming it: a child all the same, by its depth.
        let mut new = agent("r3", None, "starting", None);
        new["depth"] = json!(1);
        let snapshot = build(
            json!({"agents": [child, led, new]}),
            json!({"requests": []}),
            &[],
        );
        let child_of = |id: &str| snapshot.session(id).unwrap().child_of.clone();
        assert_eq!(child_of("r1").as_deref(), Some("agent b1 of pc"));
        assert_eq!(
            child_of("r2"),
            None,
            "a led session is the user's to write to"
        );
        assert_eq!(
            child_of("r3").as_deref(),
            Some("an agent of another machine")
        );
    }

    #[test]
    fn a_session_led_from_another_project_names_its_pilot_s_project() {
        let mut pilot = agent("r1", None, "idle", None);
        pilot["title"] = json!("Release the fonts");
        let mut led = agent("r2", None, "idle", None);
        led["project"] = json!("kit");
        led["launched_by"] = json!("r1");
        led["led_by"] = json!("r1");
        let mut near = agent("r3", None, "idle", None);
        near["launched_by"] = json!("r1");
        near["led_by"] = json!("r1");
        let snapshot = build(
            json!({"agents": [pilot, led, near]}),
            json!({"requests": []}),
            &[],
        );
        let led = snapshot.session("r2").unwrap();
        assert_eq!(led.project, "kit");
        assert_eq!(led.led_by.as_deref(), Some("Release the fonts in app"));
        assert_eq!(led.started_by.as_deref(), Some("Release the fonts in app"));
        assert!(led.led_from_elsewhere);
        let near = snapshot.session("r3").unwrap();
        assert_eq!(near.led_by.as_deref(), Some("Release the fonts"));
        assert!(!near.led_from_elsewhere);
    }

    fn workspace_json(steps: Value) -> Value {
        json!({"project": "app", "name": "login", "branch": "app/login",
            "folder": "/work/app-work/login", "project_folder": "/work/app", "created_at": 1,
            "variables": {}, "state": "preparing",
            "repositories": [
                {"path": "api", "base": {"branch": "develop", "remote": "origin",
                    "ref": "refs/remotes/origin/develop", "commit": "abc", "fetched_now": true,
                    "fetched_at": null}},
                {"path": "web", "base": {"branch": "develop", "remote": "origin",
                    "ref": "refs/remotes/origin/develop", "commit": "def", "fetched_now": true,
                    "fetched_at": null}}],
            "steps": steps})
    }

    fn preparation_of(steps: Value) -> Workspace {
        let snapshot = Snapshot::build(Answers {
            projects: &json!({"projects": []}),
            workspaces: &json!({"workspaces": [workspace_json(steps)]}),
            agents: &json!({"agents": []}),
            approvals: &json!({"requests": []}),
            vault_asks: &json!({"asks": []}),
            needs_user: &HashSet::new(),
            briefs: &HashMap::new(),
            commands: &json!({"commands": []}),
            subscriptions: &json!({"subscriptions": []}),
        });
        snapshot.workspaces[0].clone()
    }

    #[test]
    fn a_workspace_says_how_far_its_preparation_is_or_what_failed() {
        let preparing = preparation_of(json!([
            {"position": 0, "repository": "api", "kind": "worktree", "state": "done"},
            {"position": 1, "repository": "api", "kind": "run", "line": "npm install",
                "time_limit": 60, "state": "running"}]));
        assert_eq!(preparing.bases, ["develop"], "each base once");
        assert_eq!(preparing.repositories, ["api", "web"]);
        assert_eq!(
            preparing.preparation,
            Preparation::Preparing {
                done: 1,
                total: 2,
                doing: "npm install (in api)".into()
            }
        );
        let failed = preparation_of(json!([
            {"position": 0, "repository": "api", "kind": "run", "line": "npm install",
                "time_limit": 60, "state": "failed",
                "failure": {"doing": "npm install (in api)", "output": "npm ERR! made up"}}]));
        assert_eq!(
            failed.preparation,
            Preparation::Failed {
                doing: "npm install (in api)".into(),
                output: "npm ERR! made up".into()
            }
        );
    }

    #[test]
    fn a_workspace_lists_its_setup_steps_with_their_states_and_times() {
        let workspace = preparation_of(json!([
            {"position": 0, "repository": "api", "kind": "worktree", "state": "done",
                "started_at": 1_000, "ended_at": 1_400},
            {"position": 1, "kind": "copy", "globs": [".env", ".env.*"], "state": "done",
                "started_at": 1_400, "ended_at": 1_500},
            {"position": 2, "repository": "api", "kind": "run", "line": "pnpm install",
                "time_limit": 60, "state": "running", "started_at": 1_500},
            {"position": 3, "repository": "api", "kind": "run", "line": "pnpm build",
                "task": "build", "time_limit": 60, "state": "pending"}]));
        let said: Vec<_> = workspace
            .steps
            .iter()
            .map(|step| (step.verb.as_str(), step.object.as_deref(), step.state))
            .collect();
        assert_eq!(
            said,
            // The checkouts, once done, are not the setup the project declares.
            [
                ("Copy", Some(".env .env.*"), StepState::Done),
                ("Run", Some("pnpm install"), StepState::Running),
                ("Run task", Some("build"), StepState::Pending),
            ]
        );
        assert_eq!(
            (workspace.steps[0].started_at, workspace.steps[0].ended_at),
            (Some(1_400), Some(1_500))
        );
        assert_eq!(workspace.steps[1].ended_at, None);
        assert_eq!(workspace.steps[2].started_at, None);
    }

    #[test]
    fn a_step_keeps_the_duration_the_daemon_measured_and_a_ready_workspace_its_total() {
        let steps = json!([
            {"position": 0, "repository": "api", "kind": "worktree", "state": "done",
                "started_at": 1_000, "ended_at": 1_400, "duration_ms": 380},
            {"position": 1, "kind": "copy", "globs": [".env"], "state": "done",
                "started_at": 1_400, "ended_at": 1_500, "duration_ms": 90},
            {"position": 2, "repository": "api", "kind": "run", "line": "pnpm install",
                "time_limit": 60, "state": "done", "started_at": 1_500, "ended_at": 8_500,
                "duration_ms": 6_900}]);
        let mut shown = workspace_json(steps.clone());
        shown["state"] = "ready".into();
        let snapshot = Snapshot::build(Answers {
            projects: &json!({"projects": []}),
            workspaces: &json!({"workspaces": [shown]}),
            agents: &json!({"agents": []}),
            approvals: &json!({"requests": []}),
            vault_asks: &json!({"asks": []}),
            needs_user: &HashSet::new(),
            briefs: &HashMap::new(),
            commands: &json!({"commands": []}),
            subscriptions: &json!({"subscriptions": []}),
        });
        let ready = &snapshot.workspaces[0];
        let durations: Vec<_> = ready.steps.iter().map(|step| step.duration_ms).collect();

        assert_eq!(durations, [Some(90), Some(6_900)]);
        // From its creation (at 1 ms) to the end of its last step.
        assert_eq!(ready.total_ms, Some(8_499));
        let preparing = preparation_of(json!([
            {"position": 0, "kind": "copy", "globs": [".env"], "state": "done",
                "started_at": 1_400, "ended_at": 1_500, "duration_ms": 90},
            {"position": 1, "kind": "run", "line": "pnpm install", "time_limit": 60,
                "state": "running", "started_at": 1_500}]));
        assert_eq!(
            preparing.total_ms, None,
            "a workspace being prepared has no total"
        );
    }

    #[test]
    fn a_ready_workspace_lists_each_fetch_and_every_step_with_its_time_the_checkouts_too() {
        let mut shown = workspace_json(json!([
            {"position": 0, "repository": "api", "kind": "worktree", "state": "done",
                "started_at": 1_000, "ended_at": 1_400, "duration_ms": 380},
            {"position": 1, "repository": "web", "kind": "worktree", "state": "done",
                "started_at": 1_400, "ended_at": 1_500, "duration_ms": 90},
            {"position": 2, "repository": "api", "kind": "run", "line": "pnpm install",
                "time_limit": 60, "state": "done", "started_at": 1_500, "ended_at": 8_500,
                "duration_ms": 6_900}]));
        shown["state"] = "ready".into();
        shown["repositories"][0]["base"]["fetch"] =
            json!({"started_at": 900, "duration_ms": 1_250, "outcome": "fetched"});
        shown["repositories"][1]["base"]["fetch"] =
            json!({"started_at": 900, "duration_ms": 3_000, "outcome": "failed"});
        let snapshot = Snapshot::build(Answers {
            projects: &json!({"projects": []}),
            workspaces: &json!({"workspaces": [shown]}),
            agents: &json!({"agents": []}),
            approvals: &json!({"requests": []}),
            vault_asks: &json!({"asks": []}),
            needs_user: &HashSet::new(),
            briefs: &HashMap::new(),
            commands: &json!({"commands": []}),
            subscriptions: &json!({"subscriptions": []}),
        });
        let ready = &snapshot.workspaces[0];
        let made: Vec<_> = ready
            .made
            .iter()
            .map(|line| {
                (
                    line.verb.as_str(),
                    line.object.as_deref().unwrap_or(""),
                    line.state,
                    line.duration_ms,
                )
            })
            .collect();

        assert_eq!(
            made,
            [
                ("Fetch", "api", StepState::Done, Some(1_250)),
                ("Fetch failed", "web", StepState::Failed, Some(3_000)),
                ("Check out", "api", StepState::Done, Some(380)),
                ("Check out", "web", StepState::Done, Some(90)),
                ("Run", "pnpm install", StepState::Done, Some(6_900)),
            ],
            "the setup's list drops a checkout done, this one keeps it"
        );
        assert_eq!(ready.steps.len(), 1, "the setup block is unchanged");
    }

    #[test]
    fn a_session_whose_agents_wait_on_a_subscription_is_waiting_unless_it_runs_or_needs_the_user() {
        let agents = json!({"agents": [agent("r1", None, "idle", None),
            agent("c1", Some("r1"), "idle", None), agent("r2", None, "working", None),
            agent("r3", None, "idle", None)]});
        let subscriptions = json!({"subscriptions": [{"agent": "c1"}, {"agent": "r2"}]});
        let build = |needs_user: &HashSet<String>| {
            Snapshot::build(Answers {
                projects: &json!({"projects": [{"name": "app", "folder": "/work/app"}]}),
                workspaces: &json!({"workspaces": []}),
                agents: &agents,
                approvals: &json!({"requests": []}),
                vault_asks: &json!({"asks": []}),
                needs_user,
                briefs: &HashMap::new(),
                commands: &json!({"commands": []}),
                subscriptions: &subscriptions,
            })
        };

        let snapshot = build(&HashSet::new());
        let mark = |id: &str| snapshot.session(id).unwrap().mark;
        assert_eq!(mark("r1"), Some(AgentState::Waiting), "a child's counts");
        assert_eq!(
            mark("r2"),
            Some(AgentState::Running),
            "a turn that runs wins"
        );
        assert_eq!(mark("r3"), None, "nothing is awaited");
        let asking = build(&HashSet::from(["r1".to_owned()]));
        assert_eq!(
            asking.session("r1").unwrap().mark,
            Some(AgentState::NeedsYou)
        );
    }

    #[test]
    fn a_session_s_mark_says_in_words_why_it_is_there() {
        let agents = json!({"agents": [agent("r1", None, "idle", None),
            json!({"id": "r2", "parent": null, "state": "idle", "project": "app",
                "waiting_on_answer": true, "created_at": 10, "active_at": 20}),
            agent("r3", None, "working", None),
            agent("r4", None, "idle", None), agent("c4", Some("r4"), "idle", None),
            agent("r5", None, "idle", None), agent("r6", None, "idle", None),
            agent("r7", None, "idle", None)]});
        let approvals = json!({"requests": [{"number": 3, "agent": "r1", "tool": "fs_read",
            "call": {"path": ".env"}, "created_at": 30}]});
        let subscriptions = json!({"subscriptions": [{"agent": "c4", "events": ["checks"],
            "target": {"project": "app", "repository": ".", "number": 1}},
            {"agent": "r6", "source": "timer", "events": ["wake"], "target": {"why": "later"},
            "expires_at": 600_000},
            {"agent": "r7", "source": "run", "events": ["ended"],
            "target": {"project": "app", "repository": "api", "forge": "bitbucket", "run": 43}}]});
        let asking = HashSet::from(["r1".to_owned(), "r2".to_owned()]);
        let snapshot = Snapshot::build(Answers {
            projects: &json!({"projects": [{"name": "app", "folder": "/work/app"}]}),
            workspaces: &json!({"workspaces": []}),
            agents: &agents,
            approvals: &approvals,
            vault_asks: &json!({"asks": []}),
            needs_user: &asking,
            briefs: &HashMap::new(),
            commands: &json!({"commands": []}),
            subscriptions: &subscriptions,
        });
        let said = |id: &str| snapshot.session(id).unwrap().mark_said.as_str();
        assert_eq!(said("r1"), "Needs you: a permission");
        assert_eq!(said("r2"), "Needs you: a question");
        assert_eq!(said("r3"), "Running");
        assert_eq!(said("r4"), "Waiting: checks of #1");
        assert_eq!(
            said("r6"),
            format!("Waiting: wake at {}", crate::session::clock(600_000))
        );
        assert_eq!(said("r5"), "", "no mark, no words");
        assert_eq!(said("r7"), "Waiting: run #43");

        // The row's line says the same words, shorter, and only while it waits.
        let waits = |id: &str| snapshot.session(id).unwrap().waits.as_str();
        assert_eq!(waits("r4"), "waits for checks of #1");
        assert_eq!(
            waits("r6"),
            format!("wakes at {}", crate::session::clock(600_000))
        );
        assert_eq!(waits("r7"), "waits for run #43");
        for quiet in ["r1", "r2", "r3", "r5"] {
            assert_eq!(waits(quiet), "", "{quiet} does not wait");
        }
    }

    #[test]
    fn a_pilot_s_words_follow_the_led_session_s_current_title() {
        let agents = json!({"agents": [agent("r1", None, "idle", None),
            json!({"id": "r2", "parent": null, "state": "idle", "project": "app",
                "title": "Renamed", "created_at": 10, "active_at": 20}),
            agent("r3", None, "idle", None),
            json!({"id": "r4", "parent": null, "state": "idle", "project": "app",
                "created_at": 10, "active_at": 20})]});
        let subscriptions = json!({"subscriptions": [
            {"agent": "r1", "source": "session", "events": [],
             "target": {"session": "r2", "title": "Docs"}},
            {"agent": "r3", "source": "session", "events": [],
             "target": {"session": "r4", "title": ""}}]});
        let snapshot = Snapshot::build(Answers {
            projects: &json!({"projects": [{"name": "app", "folder": "/work/app"}]}),
            workspaces: &json!({"workspaces": []}),
            agents: &agents,
            approvals: &json!({"requests": []}),
            vault_asks: &json!({"asks": []}),
            needs_user: &HashSet::new(),
            briefs: &HashMap::new(),
            commands: &json!({"commands": []}),
            subscriptions: &subscriptions,
        });
        let session = |id: &str| snapshot.session(id).unwrap();
        // The title it has now, not the one it had when the pilot launched it.
        assert_eq!(session("r1").waits, "waits for Renamed");
        assert_eq!(session("r1").mark_said, "Waiting: Renamed");
        // Launched without a title, it is still named: never a bare `waits`.
        assert_eq!(session("r3").waits, "waits for agent r4");
    }

    #[test]
    fn a_paused_following_does_not_say_it_waits_for_the_session() {
        let agents = json!({"agents": [agent("r1", None, "idle", None),
            agent("r2", None, "idle", None)]});
        let subscriptions = json!({"subscriptions": [
            {"agent": "r1", "source": "session", "events": [], "paused": true,
             "target": {"session": "r2", "title": "Docs"}}]});
        let snapshot = Snapshot::build(Answers {
            projects: &json!({"projects": [{"name": "app", "folder": "/work/app"}]}),
            workspaces: &json!({"workspaces": []}),
            agents: &agents,
            approvals: &json!({"requests": []}),
            vault_asks: &json!({"asks": []}),
            needs_user: &HashSet::new(),
            briefs: &HashMap::new(),
            commands: &json!({"commands": []}),
            subscriptions: &subscriptions,
        });
        let session = snapshot.session("r1").unwrap();
        assert_eq!(session.waits, "paused, resumes when you write");
        assert_eq!(session.mark_said, "Waiting: paused, resumes when you write");
    }

    #[test]
    fn a_project_and_a_session_count_the_commands_running_in_them() {
        let agents = json!({"agents": [agent("r1", None, "idle", Some("login")),
            agent("c1", Some("r1"), "idle", Some("login")), agent("r2", None, "idle", None)]});
        let commands = json!({"commands": [
            {"run": "a", "agent": "c1", "root": "r1", "project": "app"},
            {"run": "b", "agent": "r1", "root": "r1", "project": "app"},
            {"run": "c", "agent": "r2", "root": "r2", "project": "app"}]});

        let snapshot = Snapshot::build(Answers {
            projects: &json!({"projects": [{"name": "app", "folder": "/work/app"},
                {"name": "other", "folder": "/work/other"}]}),
            workspaces: &json!({"workspaces": []}),
            agents: &agents,
            approvals: &json!({"requests": []}),
            vault_asks: &json!({"asks": []}),
            needs_user: &HashSet::new(),
            briefs: &HashMap::new(),
            commands: &commands,
            subscriptions: &json!({"subscriptions": []}),
        });

        let of = |id: &str| snapshot.session(id).unwrap().commands;
        assert_eq!(
            (of("r1"), of("r2")),
            (2, 1),
            "a child's command is its root's"
        );
        let project = |name: &str| {
            snapshot
                .projects
                .iter()
                .find(|p| p.name == name)
                .unwrap()
                .commands
        };
        assert_eq!((project("app"), project("other")), (3, 0));
    }

    #[test]
    fn a_time_ago_is_short() {
        let now = 100 * 86_400_000;
        assert_eq!(ago(now, now - 20_000), "now");
        assert_eq!(ago(now, now - 4 * 60_000), "4m");
        assert_eq!(ago(now, now - 3_600_000), "1h");
        assert_eq!(ago(now, now - 2 * 86_400_000), "2d");
        assert_eq!(ago(now, now - 21 * 86_400_000), "3w");
    }

    #[test]
    fn a_session_on_another_machine_says_its_state_as_last_known() {
        let launched = |state: &str, heard: Option<&str>| crate::machines::Launched {
            machine: "server".into(),
            caller: "r1".into(),
            kind: "led".into(),
            title: "Finish the export".into(),
            agent: "a1".into(),
            state: state.into(),
            heard: heard.map(str::to_owned),
            heard_at: None,
            at: 1,
            making: None,
        };
        let machine = |state: &str| crate::machines::Machine {
            name: "server".into(),
            fingerprint: "f".into(),
            state: state.into(),
            since: Some(0),
            reason: None,
            role: Some("runner".into()),
            linked: false,
            projects: None,
            version: None,
            behind: None,
        };
        let online = machine("online");
        let words = |l, m| last_known(&l, m, None, &Carried::default()).0;
        assert_eq!(words(launched("started", None), Some(&online)), "running");
        assert_eq!(words(launched("held", None), Some(&online)), "needs you");
        // Allowed there, it sends nothing back but what it does: what is heard wins over the hold.
        let report = Some("child-report");
        assert_eq!(words(launched("held", report), Some(&online)), "reported");
        assert_eq!(
            words(launched("held", Some("child-failed")), Some(&online)),
            "failed"
        );
        let turn = Some("session-turn-ended");
        assert_eq!(words(launched("started", turn), Some(&online)), "waiting");
        assert_eq!(words(launched("ended", report), Some(&online)), "reported");
        let off = machine("offline");
        assert!(words(launched("started", None), Some(&off)).starts_with("offline since "));
        assert_eq!(
            last_known(
                &launched("started", None),
                Some(&off),
                None,
                &Carried::default()
            )
            .1,
            None
        );
    }

    /// `server` online, with a session `a1` led by `r1` of this machine, in `state` and having
    /// sent `heard` here; `server` listing it as `listed_as`, when it lists it.
    fn led_on_server(
        state: &str,
        heard: Option<&str>,
        listed_as: Option<&str>,
    ) -> crate::machines::Machines {
        let mut machines = two_machines("online");
        machines.launches = vec![crate::machines::Launched {
            machine: "server".into(),
            caller: "r1".into(),
            kind: "led".into(),
            title: "Finish the export".into(),
            agent: "a1".into(),
            state: state.into(),
            heard: heard.map(str::to_owned),
            heard_at: None,
            at: 1,
            making: None,
        }];
        if let Some(state) = listed_as {
            machines.lists.machines[0].1.push(crate::machines::Listed {
                state: state.to_owned(),
                ..listed("a1", "app", 7)
            });
        }
        machines
    }

    /// The ids of the sessions the list holds, of every project, live and ended.
    fn in_the_sidebar(snapshot: &Snapshot) -> Vec<String> {
        let mut ids: Vec<String> = snapshot
            .own_sessions(&[])
            .into_iter()
            .chain(snapshot.ended_sessions())
            .map(|session| session.id.clone())
            .collect();
        ids.sort();
        ids
    }

    /// A session the user started in `project`, at rest.
    fn own_session(id: &str, project: &str) -> Session {
        let agents = json!({"agents": [agent(id, None, "idle", None)]});
        let read = build(agents, json!({"requests": []}), &[]);
        Session {
            project: project.to_owned(),
            ..read.sessions[0].clone()
        }
    }

    fn bots(listed: Value) -> Vec<Bot> {
        list(&listed, "bots").iter().filter_map(Bot::of).collect()
    }

    /// #2679: what a bot launched is its bot's, live or ended, and the user's again once the bot is
    /// no more.
    #[test]
    fn a_session_a_bot_launched_is_its_bot_s_and_no_line_of_the_list() {
        let mut snapshot = Snapshot {
            sessions: vec![
                own_session("s1", "app"),
                own_session("s2", "site"),
                own_session("s3", "app"),
                own_session("s4", "app"),
            ],
            bots: bots(json!({"bots": [{"id": "b1", "name": "Ada", "look": {}}]})),
            ..Snapshot::default()
        };
        for at in [1, 2] {
            snapshot.sessions[at].bot = Some("b1".to_owned());
            snapshot.sessions[at].mark = Some(AgentState::NeedsYou);
        }
        snapshot.sessions[2].ended = true;
        snapshot.sessions[3].ended = true;
        assert_eq!(in_the_sidebar(&snapshot), ["s1", "s4"]);
        let ids = |sessions: Vec<&Session>| -> Vec<String> {
            sessions.iter().map(|session| session.id.clone()).collect()
        };
        let (live, ended) = snapshot.sessions_of_bot("b1");
        assert_eq!(
            (ids(live), ids(ended)),
            (vec!["s2".into()], vec!["s3".into()])
        );
        // Its bot says that it waits: its project has nothing to say, hidden or not.
        assert!(snapshot.projects_that_need_the_user().is_empty());

        // The bot is removed: they are the user's, found where theirs are.
        snapshot.bots.clear();
        assert_eq!(in_the_sidebar(&snapshot), ["s1", "s2", "s3", "s4"]);
        assert_eq!(
            snapshot.projects_that_need_the_user(),
            HashSet::from(["site".to_owned()])
        );
    }

    /// The sessions of a hidden project are hidden with it.
    #[test]
    fn a_hidden_project_takes_its_sessions_out_of_the_list() {
        let snapshot = Snapshot {
            sessions: vec![own_session("s1", "app"), own_session("s2", "site")],
            ..Snapshot::default()
        };
        let shown = snapshot.own_sessions(&["site".to_owned()]);
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].id, "s1");
    }

    /// #1893: a routine's run lives in its project's Routines tab: no row of the sidebar, live
    /// or ended, unless it needs the user; one the user wrote to (`routine` null) is theirs.
    #[test]
    fn a_routine_s_run_is_no_row_of_the_sidebar_unless_it_needs_the_user() {
        let mut running = agent("r2", None, "running", None);
        running["routine"] = json!("rt1");
        let mut ended = agent("r3", None, "ended", None);
        ended["routine"] = json!("rt1");
        let mut asks = agent("r4", None, "idle", None);
        asks["routine"] = json!("rt2");
        // Written to by the user: theirs.
        let claimed = agent("r5", None, "idle", None);
        let snapshot = build(
            json!({"agents": [agent("r1", None, "idle", None), running, ended, asks, claimed]}),
            json!({"requests": []}),
            &["r4"],
        );

        assert_eq!(in_the_sidebar(&snapshot), ["r1", "r4", "r5"]);
        // Still known, for its page opened from the Routines tab or a notification.
        assert!(snapshot.session("r2").is_some());
    }

    /// #2767: a run a bot leads has no line even when it needs the user: its bot's page says it.
    /// When that page's cards cannot, the bot's machine being off, or for its own question, it is
    /// one of the sessions of its bot there.
    #[test]
    fn a_run_of_a_bot_s_routine_is_no_row_even_when_it_needs_the_user() {
        let mut run = agent("r4", None, "idle", None);
        run["routine"] = json!("rt2");
        run["bot"] = json!("b1");
        let mut snapshot = build(
            json!({"agents": [agent("r1", None, "idle", None), run]}),
            json!({"requests": []}),
            &["r4"],
        );
        assert_eq!(
            in_the_sidebar(&snapshot),
            ["r1", "r4"],
            "its bot is not read"
        );
        let bot = |state: &str, machine: Option<&str>| {
            let mut bot = Bot::of(&json!({"id": "b1", "name": "Ada", "state": state})).unwrap();
            bot.machine = machine.map(str::to_owned);
            bot
        };

        snapshot.bots = vec![bot("working", None)];
        assert_eq!(in_the_sidebar(&snapshot), ["r1"]);
        let told = |kind: &str, snapshot: &Snapshot| {
            snapshot
                .bot_told_of(None, "r4", kind)
                .map(|bot| bot.id.clone())
        };
        assert_eq!(told("request", &snapshot).as_deref(), Some("b1"));
        assert_eq!(told("question", &snapshot), None);

        let of_its_bot = |snapshot: &Snapshot| {
            let (live, _) = snapshot.sessions_of_bot("b1");
            live.iter().map(|s| s.id.clone()).collect::<Vec<_>>()
        };
        assert!(of_its_bot(&snapshot).is_empty());

        snapshot.bots = vec![bot("offline", Some("Server"))];
        assert_eq!(in_the_sidebar(&snapshot), ["r1"]);
        assert_eq!(of_its_bot(&snapshot), ["r4"]);
        assert_eq!(told("request", &snapshot), None);

        snapshot.bots = vec![bot("working", None)];
        for session in &mut snapshot.sessions {
            session.needs = (session.id == "r4").then_some(A_QUESTION);
        }
        assert_eq!(in_the_sidebar(&snapshot), ["r1"]);
        assert_eq!(of_its_bot(&snapshot), ["r4"]);
    }

    /// #1893: a run of another machine is no row on this one either (Machines are one), and
    /// what each machine's routines hold makes one group of the project.
    #[test]
    fn a_routine_s_run_of_another_machine_is_no_row_and_its_routines_are_counted() {
        let mut machines = two_machines("online");
        machines.lists.machines[0].1[0].routine = true;
        machines.lists.routines = vec![(
            "server".to_owned(),
            vec![(
                "app".to_owned(),
                flottille_core::routine::Waiting {
                    running: 1,
                    results: 0,
                },
            )],
        )];
        let mut snapshot = build(
            json!({"agents": [agent("r1", None, "idle", None)]}),
            json!({"requests": []}),
            &[],
        );
        snapshot.set_routines(&json!({"routines": [
            {"project": "app", "unread": 1, "last": {"outcome": "something"}}]}));
        let snapshot = snapshot.with_lists(&machines, None);

        assert_eq!(in_the_sidebar(&snapshot), ["r1", "s2@server"]);
        assert_eq!(
            snapshot.routines_said("app", None).as_deref(),
            Some("Routines · 1 running · 1 result")
        );
        assert_eq!(
            snapshot.routines_said("app", Some("server")).as_deref(),
            Some("Routines · 1 running"),
            "a machine's section says its own"
        );
        assert_eq!(snapshot.routines_said("site", None), None, "no group");
    }

    #[test]
    fn a_session_an_agent_launched_is_not_in_the_sidebar() {
        let mut led = agent("r2", None, "idle", None);
        led["led_by"] = json!("r1");
        led["launched_by"] = json!("r1");
        let mut led_ended = agent("r4", None, "ended", None);
        led_ended["led_by"] = json!("r1");
        led_ended["launched_by"] = json!("r1");
        // Handed to the user: theirs.
        let mut handed = agent("r3", None, "idle", None);
        handed["launched_by"] = json!("r1");
        let machines = led_on_server("started", None, Some("running"));
        let snapshot = build(
            json!({"agents": [agent("r1", None, "idle", None), led, led_ended, handed]}),
            json!({"requests": []}),
            &[],
        )
        .with_elsewhere(&machines)
        .with_lists(&machines, None);

        // r1 and r3 here, and the user's own sessions on server.
        assert_eq!(
            in_the_sidebar(&snapshot),
            ["r1", "r3", "s1@server", "s2@server"]
        );
        // Still known, for its launcher's Agents panel.
        assert!(snapshot.session("r2").is_some());
        assert!(snapshot.elsewhere.iter().any(|s| s.id == "a1@server"));
    }

    #[test]
    fn a_launcher_s_row_carries_the_most_urgent_mark_of_its_tree() {
        // r1 leads r2, which leads r3, which holds a request for the user.
        let mut led = agent("r2", None, "idle", None);
        led["led_by"] = json!("r1");
        let mut deeper = agent("r3", None, "idle", None);
        deeper["led_by"] = json!("r2");
        deeper["title"] = json!("bench");
        let snapshot = build(
            json!({"agents": [agent("r1", None, "idle", None), led, deeper]}),
            json!({"requests": [{"agent": "r3", "tool": "fs_write", "number": 1}]}),
            &["r3"],
        );

        let session = |id: &str| snapshot.session(id).unwrap();
        assert_eq!(session("r1").mark, Some(AgentState::NeedsYou));
        assert_eq!(session("r1").mark_said, "Needs you: a permission of bench");
        assert_eq!(session("r2").mark, Some(AgentState::NeedsYou));
        assert_eq!(session("r3").mark_said, "Needs you: a permission");

        // On another machine too: a launch that runs there marks its launcher here.
        let machines = led_on_server("started", Some("session-turn-ended"), Some("running"));
        let snapshot = build(
            json!({"agents": [agent("r1", None, "idle", None)]}),
            json!({"requests": []}),
            &[],
        )
        .with_elsewhere(&machines)
        .with_lists(&machines, None);
        let launcher = snapshot.session("r1").unwrap();
        assert_eq!(launcher.mark, Some(AgentState::Running));
        assert_eq!(launcher.mark_said, "Running: Finish the export");
    }

    #[test]
    fn a_launcher_s_tooltip_names_the_launch_that_needs_the_user_through_both_passes() {
        // r1 leads r2, which leads bench, which holds a permission: the lists of the machines,
        // read again, carry the marks a second time.
        let mut led = agent("r2", None, "idle", None);
        led["led_by"] = json!("r1");
        let mut deeper = agent("r3", None, "idle", None);
        deeper["led_by"] = json!("r2");
        deeper["title"] = json!("bench");
        let machines = two_machines("online");
        let snapshot = build(
            json!({"agents": [agent("r1", None, "idle", None), led, deeper]}),
            json!({"requests": [{"agent": "r3", "tool": "fs_write", "number": 1}]}),
            &["r3"],
        )
        .with_elsewhere(&machines)
        .with_lists(&machines, None);

        let session = |id: &str| snapshot.session(id).unwrap();
        assert_eq!(session("r1").mark_said, "Needs you: a permission of bench");
        assert_eq!(session("r2").mark_said, "Needs you: a permission of bench");
        assert_eq!(session("r3").mark_said, "Needs you: a permission");
    }

    /// The row of `a1` under its pilot `r1`, as the tree shows it with `machines`.
    fn the_led_row(machines: &crate::machines::Machines) -> Session {
        let snapshot = build(
            json!({"agents": [agent("r1", None, "idle", None)]}),
            json!({}),
            &[],
        )
        .with_elsewhere(machines)
        .with_lists(machines, None);
        let rows: Vec<&Session> = snapshot
            .elsewhere
            .iter()
            .filter(|session| session.id == "a1@server")
            .collect();
        assert_eq!(rows.len(), 1, "one row of it");
        assert_eq!(rows[0].pilot.as_deref(), Some("r1"), "under its pilot");
        rows[0].clone()
    }

    #[test]
    fn a_row_under_its_pilot_needs_you_when_its_session_does_on_another_machine() {
        // It sent a turn's end here: what its machine lists says, never a guess from it.
        let turn = Some("session-turn-ended");
        let row = the_led_row(&led_on_server("started", turn, Some("needs you")));
        assert_eq!(row.mark, Some(AgentState::NeedsYou));
        assert_eq!(row.mark_said, "Needs you on server");
        assert_eq!(row.elsewhere.as_ref().unwrap().state, "needs you");

        let row = the_led_row(&led_on_server("started", turn, Some("running")));
        assert_eq!(row.mark, Some(AgentState::Running));
        assert_eq!(row.mark_said, "Running on server");
        let row = the_led_row(&led_on_server("started", turn, Some("idle")));
        assert_eq!(row.mark, None);
        assert_eq!(row.elsewhere.as_ref().unwrap().state, "idle");

        // The agents of its pilot's page say the same.
        let agents = remote_agents(&led_on_server("started", turn, Some("needs you")));
        assert_eq!(agents[0].mark, AgentState::NeedsYou);
        assert_eq!(agents[0].state, "needs you");
    }

    #[test]
    fn a_row_under_its_pilot_says_its_wait_in_the_words_of_this_machine() {
        // Idle in its machine's list, its ghost says it waits for a wake.
        let line = agent("a1", None, "idle", None);
        let wake = json!([{"agent": "a1", "source": "timer", "events": ["wake"],
            "target": {"why": "later"}, "expires_at": 600_000}]);
        let mut machines = led_on_server("started", Some("session-turn-ended"), Some("idle"));
        let listed = machines.lists.machines[0]
            .1
            .iter_mut()
            .find(|l| l.id == "a1")
            .unwrap();
        listed.line = line.clone();
        listed.subscriptions = wake.clone();
        let row = the_led_row(&machines);

        // The same session on this machine.
        let here = Snapshot::build(Answers {
            projects: &json!({"projects": [{"name": "app", "folder": "/work/app"}]}),
            workspaces: &json!({"workspaces": []}),
            agents: &json!({"agents": [line]}),
            approvals: &json!({}),
            vault_asks: &json!({"asks": []}),
            needs_user: &HashSet::new(),
            briefs: &HashMap::new(),
            commands: &json!({"commands": []}),
            subscriptions: &json!({"subscriptions": wake}),
        });
        let here = here.sessions.iter().find(|s| s.id == "a1").unwrap();
        assert_eq!(here.mark, Some(AgentState::Waiting));
        assert_eq!(row.mark, here.mark);
        assert_eq!(row.mark_said, here.mark_said);
        assert_eq!(row.waits, here.waits);
        assert_eq!(row.elsewhere.as_ref().unwrap().state, "waiting");
    }

    #[test]
    fn a_held_launch_needs_you_before_its_machine_lists_it() {
        let row = the_led_row(&led_on_server("held", None, None));
        assert_eq!(row.mark, Some(AgentState::NeedsYou));
        assert_eq!(row.mark_said, "Needs you on server");
        // A project made for it there, which that machine prepares while it lists it idle.
        let mut machines = led_on_server("started", None, Some("idle"));
        machines.launches[0].making = Some("app".into());
        let row = the_led_row(&machines);
        assert_eq!(row.mark, Some(AgentState::Running));
        assert_eq!(row.mark_said, "Preparing app on server");
        // Allowed there, its machine lists it as it runs now.
        let row = the_led_row(&led_on_server("held", None, Some("running")));
        assert_eq!(row.mark, Some(AgentState::Running));
    }

    #[test]
    fn a_project_made_for_a_launch_is_preparing_until_its_machine_says_something() {
        // Its machine lists the session `running` as soon as its first turn starts, which the row
        // cannot tell from the setup's end: it says `preparing` until the first delivery here.
        for listed in ["running", "idle"] {
            let mut machines = led_on_server("started", None, Some(listed));
            machines.launches[0].making = Some("app".into());
            let row = the_led_row(&machines);
            assert_eq!(row.mark, Some(AgentState::Running), "listed {listed}");
            assert_eq!(row.mark_said, "Preparing app on server", "listed {listed}");
            assert_eq!(row.elsewhere.as_ref().unwrap().state, "preparing app");
        }
        // It asks the user: that says more than the setup does.
        let mut machines = led_on_server("started", None, Some("needs you"));
        machines.launches[0].making = Some("app".into());
        let row = the_led_row(&machines);
        assert_eq!(row.mark, Some(AgentState::NeedsYou));
        // It said something here: its list says the rest.
        let mut machines = led_on_server("started", Some("session-turn-ended"), Some("running"));
        machines.launches[0].making = Some("app".into());
        let row = the_led_row(&machines);
        assert_eq!(row.mark_said, "Running on server");
        // The agents of its pilot's page say the same.
        let mut machines = led_on_server("started", None, Some("running"));
        machines.launches[0].making = Some("app".into());
        assert_eq!(remote_agents(&machines)[0].state, "preparing app");
    }

    #[test]
    fn a_session_its_launch_titled_keeps_that_title_rather_than_its_brief() {
        // Launched by another machine's agent: no agent of this one launched it.
        let mut launched = agent("r1", None, "idle", None);
        launched["title"] = json!("Rework the login");
        let snapshot = build(json!({"agents": [launched.clone()]}), json!({}), &[]);
        assert_eq!(snapshot.sessions[0].title, "Rework the login");
        // Launched by an agent of this machine, it keeps its brief's first line until named.
        launched["launched_by"] = json!("r0");
        let snapshot = build(json!({"agents": [launched.clone()]}), json!({}), &[]);
        assert_eq!(snapshot.sessions[0].title, "Fix the login");
        // Detached from that agent, which clears who launched it, it still keeps its brief's.
        launched["launched_by"] = Value::Null;
        launched["detached_from"] = json!("r0");
        let snapshot = build(json!({"agents": [launched]}), json!({}), &[]);
        assert_eq!(snapshot.sessions[0].title, "Fix the login");
    }

    #[test]
    fn a_session_launched_by_an_agent_of_another_machine_keeps_its_launch_title() {
        // Its launch records its caller as a stand-in `<caller>@<machine>` here, not as an
        // agent of this machine: that is still another machine's launch.
        let mut launched = agent("r1", None, "idle", None);
        launched["title"] = json!("Rework the login");
        launched["launched_by"] = json!("0123abcd4567@a1b2c3d4");
        launched["led"] = json!(true);
        let snapshot = build(json!({"agents": [launched]}), json!({}), &[]);
        assert_eq!(snapshot.sessions[0].title, "Rework the login");
    }

    #[test]
    fn an_ended_session_of_another_machine_is_keyed_by_it_and_under_no_row() {
        // What another machine answers names its own sessions: a pilot it claims is no row here.
        let mut ended = agent("r1", None, "ended", None);
        ended["launched_by"] = json!("r0");
        let read = build(
            json!({"agents": [ended, agent("r2", None, "idle", None)]}),
            json!({}),
            &[],
        );
        let rows = read.ended_of("server", Some("server in teal".into()));
        assert_eq!(rows.len(), 1, "the ended root only");
        assert_eq!(rows[0].id, "r1@server");
        assert_eq!(rows[0].pilot, None);
        assert_eq!(rows[0].led_by, None);
        assert!(!rows[0].resumable);
        let there = rows[0].elsewhere.as_ref().unwrap();
        assert_eq!(
            (there.machine.as_str(), there.agent.as_str()),
            ("server", "r1")
        );
        assert!(!there.listed && !there.here);
        // Among this machine's ended sessions, in "Ended".
        let mut here = build(json!({"agents": []}), json!({}), &[]);
        here.elsewhere.extend(rows);
        let listed: Vec<&str> = here
            .ended_sessions()
            .iter()
            .map(|s| s.id.as_str())
            .collect();
        assert_eq!(listed, ["r1@server"]);
    }

    #[test]
    fn a_held_launch_an_older_machine_lists_idle_still_needs_you() {
        // A machine before the list said `needs you` for a held launch lists it idle.
        let row = the_led_row(&led_on_server("held", None, Some("idle")));
        assert_eq!(row.mark, Some(AgentState::NeedsYou));
        assert_eq!(row.mark_said, "Needs you on server");
        assert_eq!(row.elsewhere.as_ref().unwrap().state, "needs you");
    }

    /// `r1` of this machine leading `a1`, `a1` asking for a permission when `asks`, and following
    /// `follows`.
    fn leading(asks: bool, follows: Value) -> Snapshot {
        let mut led = agent("a1", None, "idle", Some("login"));
        led["led_by"] = json!("r1");
        let approvals = match asks {
            true => json!({"requests": [{"agent": "a1", "number": 1, "tool": "run", "call": {}}]}),
            false => json!({}),
        };
        let agents = json!({"agents": [agent("r1", None, "idle", None), led]});
        let needs: &[&str] = if asks { &["a1"] } else { &[] };
        Snapshot::build(Answers {
            projects: &json!({"projects": [{"name": "app", "folder": "/work/app"}]}),
            workspaces: &json!({"workspaces": [{"project": "app", "name": "login"}]}),
            agents: &agents,
            approvals: &approvals,
            vault_asks: &json!({"asks": []}),
            needs_user: &needs.iter().map(|id| id.to_string()).collect(),
            briefs: &HashMap::new(),
            commands: &json!({"commands": []}),
            subscriptions: &json!({ "subscriptions": follows }),
        })
    }

    #[test]
    fn a_led_row_says_what_the_session_needs_of_the_user() {
        let snapshot = leading(true, json!([]));
        let lines = crate::leads::led_lines("r1", &snapshot.sessions);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].waits.as_deref(), Some("needs you: a permission"));
    }

    #[test]
    fn a_led_row_with_nothing_said_of_what_it_needs_says_no_words() {
        let mut snapshot = leading(true, json!([]));
        let led = snapshot.sessions.iter_mut().find(|s| s.id == "a1").unwrap();
        led.needs = None;
        let lines = crate::leads::led_lines("r1", &snapshot.sessions);
        assert_eq!(lines[0].mark, Some(AgentState::NeedsYou));
        assert_eq!(lines[0].waits, None);
    }

    #[test]
    fn a_led_row_says_a_following_paused_until_the_user_writes() {
        let follows = json!([{"agent": "a1", "source": "session", "paused": true,
            "target": {"session": "r1", "title": "Release"}}]);
        let lines = crate::leads::led_lines("r1", &leading(false, follows).sessions);
        assert_eq!(
            lines[0].waits.as_deref(),
            Some("paused, resumes when you write")
        );
    }

    #[test]
    fn a_led_row_says_no_wait_on_a_run() {
        let follows = json!([{"agent": "a1", "source": "run",
            "target": {"forge": "github", "run": 900}}]);
        let snapshot = leading(false, follows);
        assert_eq!(snapshot.session("a1").unwrap().waits, "waits for run 900");
        let lines = crate::leads::led_lines("r1", &snapshot.sessions);
        assert_eq!(lines[0].waits, None);
    }

    #[test]
    fn a_led_row_of_another_machine_says_what_its_ghost_says() {
        let turn = Some("session-turn-ended");
        let mut machines = led_on_server("started", turn, Some("needs you"));
        // Before its ghost: nothing is known of a pull request.
        let lines = crate::leads::led_lines("r1", [&the_led_row(&machines)]);
        assert_eq!(lines.len(), 1);
        let pull_mark = |row: &Session| {
            row.subject
                .as_ref()
                .and_then(|subject| subject.pull.as_ref())
                .and_then(|pull| pull.mark.clone())
        };
        assert_eq!(pull_mark(&the_led_row(&machines)), None);
        // Nothing says here what it needs: its mark says it, and no words say it again.
        assert_eq!(lines[0].mark, Some(AgentState::NeedsYou));
        assert_eq!(lines[0].waits, None);
        // Its ghost holds its line, as on its machine.
        let listed = machines.lists.machines[0]
            .1
            .iter_mut()
            .find(|listed| listed.id == "a1")
            .unwrap();
        listed.line = json!({"id": "a1", "workspace": "export",
            "subject": {"kind": "pull_request", "key": "#12", "title": "Export the report",
                "from": "the workspace's branch",
                "pull_request": {"key": "#12", "state": "open", "checks": "failing",
                    "url": "https://git.example/acme/app/pull/12"}}});
        // Its pull request's checks, which its pilot's summary counts (no row says them).
        assert_eq!(
            pull_mark(&the_led_row(&machines)).as_deref(),
            Some("failing")
        );
    }

    #[test]
    fn a_child_launched_on_another_machine_is_no_session_its_pilot_leads() {
        let mut machines = led_on_server("started", None, Some("running"));
        machines.launches[0].kind = "child".into();
        let snapshot = build(
            json!({"agents": [agent("r1", None, "idle", None)]}),
            json!({}),
            &[],
        )
        .with_elsewhere(&machines);
        assert_eq!(snapshot.elsewhere.len(), 1, "its row under its pilot");
        assert!(crate::leads::led_lines("r1", &snapshot.elsewhere).is_empty());
        assert!(
            !crate::leads::summaries(snapshot.sessions.iter().chain(&snapshot.elsewhere))
                .contains_key("r1"),
            "its pilot sums up nothing"
        );
    }

    #[test]
    fn a_pilot_counts_a_red_check_from_the_tree_s_line() {
        let mut snapshot = leading(false, json!([]));
        let led = snapshot
            .sessions
            .iter_mut()
            .find(|session| session.id == "a1")
            .unwrap();
        led.subject = Subject::of(&json!({"kind": "ticket", "key": "#5",
            "pull_request": {"key": "#12", "checks": "failing"}}));
        let summaries = crate::leads::summaries(snapshot.sessions.iter());
        assert_eq!(
            flottille_core::leads::words(&summaries["r1"]),
            "1 child session · 1 red check"
        );
    }
}

//! An agent: one agent session run over ACP, in a place, with what it was started with frozen
//! (`docs/agents.md`). What the store keeps and the protocol shows.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// The `quiet_turns` of a session that said, with its report, that it waits for its lead's own act
/// (`report`'s `waits_for`): neither reminded nor said idle until new work reaches it.
pub const WAITS_FOR_ITS_LEAD: u32 = 4;

/// An agent as the store keeps it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Agent {
    /// Opaque, given by the daemon.
    pub id: String,
    /// The agent CLI behind the adapter: `claude`.
    pub provider: String,
    /// `lead` for an agent the user starts, `worker` by default for a child (`docs/agents.md`).
    pub role: String,
    /// The agent that launched it; `None` for a root, which the user started. An agent's id is
    /// its lineage: it stays the same across its replacements.
    pub parent: Option<String>,
    /// 0 for a root, its parent's depth plus one for a child.
    pub depth: u32,
    /// Grows with each replacement: a call of an earlier session is refused.
    pub epoch: u64,
    /// What its parent named its task; for a root, the title its agent or the user gave its
    /// session (`titled_by`), `None` while it keeps the first line of its first message.
    pub title: Option<String>,
    /// Who named the session: `"agent"` (`session_title`) or `"user"` (`agent.rename`), whose
    /// title always wins; `None` for a child and a session not named yet.
    #[serde(default)]
    pub titled_by: Option<String>,
    /// What a new session of it starts from: its parent's brief, or the user's first message.
    pub brief: Option<String>,
    /// When it called `report`.
    pub reported_at: Option<u64>,
    /// Turns it ended without reporting since its last delivery: 1 after the reminder.
    pub quiet_turns: u32,
    /// It asked a question not answered yet: a child its parent, a root the user.
    pub waiting_on_answer: bool,
    pub project: String,
    /// The workspace it works in; the project folder itself (`main`) when none.
    pub workspace: Option<String>,
    /// Where it works, absolute: the session's `cwd`.
    pub folder: PathBuf,
    pub state: AgentState,
    /// Why it is in its state, when that needs saying (a failure), masked.
    pub state_reason: Option<String>,
    /// Milliseconds since the Unix epoch.
    pub created_at: u64,
    pub updated_at: u64,
    /// Its last sign of activity: an update from the agent outside a replay.
    pub active_at: Option<u64>,
    /// Its last exchange: the later of the last message the user gave it and the end of its last
    /// turn. Work done during a turn never moves it.
    pub exchanged_at: Option<u64>,
    pub ended_at: Option<u64>,
    /// What the user chose; nothing means the agent's default.
    pub chosen: Choices,
    /// What the agent reported it took, at the last start of its process.
    pub taken: Choices,
    /// A model and an effort the user changed to, set on the agent's session before its next
    /// prompt (`docs/agents.md`, "The options"); `chosen` follows once the agent took them. Its
    /// `mode` is never set.
    #[serde(default)]
    pub pending: Choices,
    /// The ACP session id, once a session is open: what a restarted process resumes or loads.
    pub native_id: Option<String>,
    /// The adapter's name and version, from its `initialize` answer.
    pub agent_version: Option<String>,
    /// Its agent offered to resume or load a session when it last opened one: its session can be
    /// opened again once it ended (`agent.resume`). False once Flottille forgot it.
    pub reopens: bool,
    /// Its agent takes images in a prompt, as it said when it last started; `None` before it did.
    pub images: Option<bool>,
    /// Ask, Auto or Full: what becomes of a call the gate holds (`docs/design.md` §7). Only the
    /// user sets it.
    #[serde(default)]
    pub gate_mode: GateMode,
    /// The user pinned the root: the inactivity ending never ends it (`docs/design.md` §5.7).
    /// Only the user sets it, on a root; a child's stays false.
    #[serde(default)]
    pub pinned: bool,
    /// The agent that started this root for the user (`agent_launch` with `root`); `None` for a
    /// child or a root the user started.
    #[serde(default)]
    pub launched_by: Option<String>,
    /// The session is led by `launched_by`, which it asks and which is woken at each end of
    /// its turns; false for a session handed to the user (`docs/tools.md`, "Sessions an
    /// agent starts").
    #[serde(default)]
    pub led: bool,
    /// The agent the user detached this session from, kept for the record once `launched_by`
    /// is cleared; `None` for a session never detached.
    #[serde(default)]
    pub detached_from: Option<String>,
    /// The account its tree runs on with [`FIRST_WITH_ACCOUNTS`], by its name (`docs/agents.md`,
    /// "Accounts"): a root's is the account active when it started, a child's and a session an agent
    /// started their launcher's. `None` for an agent of before, which runs on the first account.
    /// Read by [`Agent::account_on`], which knows the other providers' too.
    #[serde(default)]
    pub account: Option<String>,
    /// The same with each other provider, by the provider's name, when it is not the first account.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub other_accounts: BTreeMap<String, String>,
    /// The routine whose run started this session, by its id, while the session is the
    /// routine's: it lives in its project's Routines tab, no row of the user's sessions. `None`
    /// for any other session, and for a run the user wrote to, which is theirs from then on
    /// (`docs/design.md`, "Routines").
    #[serde(default)]
    pub routine: Option<String>,
    /// The system prompt, frozen at creation, with its cache boundary.
    pub instructions: String,
    /// The exact names of its tools, frozen at creation (the prompt cache depends on it).
    pub tools: Vec<String>,
}

/// The provider whose account the store keeps in the agent's own row, `account`, as every Flottille
/// since the first accounts reads it, on an agent of any provider: its children on that one take it.
/// The other providers' are kept beside it.
pub const FIRST_WITH_ACCOUNTS: &str = "claude";

/// The accounts a tree runs on, one for each provider, by their names: what an agent takes from its
/// launcher's, whichever provider it runs on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TreeAccounts {
    pub account: Option<String>,
    pub others: BTreeMap<String, String>,
}

impl TreeAccounts {
    /// The one with `provider`: `None` when nothing says it, which is the first account.
    pub fn on(&self, provider: &str) -> Option<&str> {
        if provider == FIRST_WITH_ACCOUNTS {
            return self.account.as_deref();
        }
        self.others.get(provider).map(String::as_str)
    }

    /// `account` is the one with `provider` from now on.
    pub fn set(&mut self, provider: &str, account: &str) {
        if provider == FIRST_WITH_ACCOUNTS {
            self.account = Some(account.to_owned());
        } else if account.is_empty() || account == crate::provider::DEFAULT_ACCOUNT {
            self.others.remove(provider);
        } else {
            self.others.insert(provider.to_owned(), account.to_owned());
        }
    }
}

/// A session's mode (`docs/design.md` §7): in Ask a call to judge comes to the user; in Auto the
/// judge decides it; in Full every call the gate would hold passes, base ones too, and what the
/// gate refuses stays refused. A session the user starts starts in Auto unless the user names
/// another mode; one an agent starts takes its launcher's tree's mode, and a child runs in its
/// root's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GateMode {
    Ask,
    #[default]
    Auto,
    Full,
}

impl GateMode {
    pub fn as_str(self) -> &'static str {
        match self {
            GateMode::Ask => "ask",
            GateMode::Auto => "auto",
            GateMode::Full => "full",
        }
    }

    pub fn parse(text: &str) -> Option<GateMode> {
        match text {
            "ask" => Some(GateMode::Ask),
            "auto" => Some(GateMode::Auto),
            "full" => Some(GateMode::Full),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Choices {
    pub model: Option<String>,
    pub effort: Option<String>,
    pub mode: Option<String>,
}

/// What one model used in one turn, as the agent said it: a count it did not give is `None`,
/// never zero (`docs/reference/acp.md`, "What a turn used").
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Used {
    pub model: Option<String>,
    pub input: Option<u64>,
    pub output: Option<u64>,
    pub cache_read: Option<u64>,
    pub cache_write: Option<u64>,
    pub reasoning: Option<u64>,
    pub cost_usd: Option<f64>,
}

/// One row of the turns' usage: history, kept when the agent, its session, its workspace or its
/// project goes, so it names them by id and by name as they were.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TurnUsage {
    pub agent: String,
    /// The agent's title then; `None` for a root.
    pub title: Option<String>,
    /// The id of the session's root agent.
    pub session: String,
    pub project: String,
    pub workspace: Option<String>,
    /// The kind of agent: `claude`, `codex`, `opencode`…
    pub provider: String,
    pub role: String,
    pub started_at: u64,
    pub ended_at: u64,
    pub stop_reason: String,
    pub used: Used,
    /// The optimisations on during the turn, sorted and joined by commas
    /// (`crate::usage::tuning`); empty when none was.
    pub tuning: String,
    /// The effort its agent ran with (`low` … `max`), empty when it had none; `None` for a row
    /// recorded before the effort was.
    pub effort: Option<String>,
    /// What it was for (`crate::usage::Purpose`); `None` for a row recorded before.
    pub purpose: Option<String>,
    /// The pilot of the review a turn of `review` is of: one review's agents share it.
    pub review: Option<String>,
    /// What filled its agent's context at its end; `None` for a turn of the judge or the
    /// compactor, which have none of their own, and for a row recorded before.
    pub filled: Option<crate::usage::Filled>,
    /// The account it ran on, by its name; empty for a provider that has none; `None` for a row
    /// recorded before the account was.
    pub account: Option<String>,
    /// The bot it was for, by its id: itself, or the one at the top of what launched its agent;
    /// empty when it was for none; `None` when that is not known (`docs/usage.md`, "The bot").
    pub bot: Option<String>,
    /// That bot's name then: a bot removed since keeps it.
    pub bot_name: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentState {
    /// Its process is starting and its session opening.
    Starting,
    /// A turn runs.
    Working,
    /// Between turns, its process running or released.
    Idle,
    /// Final: stopped on purpose.
    Ended,
    /// Final: it cannot go on; `state_reason` says why.
    Failed,
}

impl AgentState {
    pub fn as_str(self) -> &'static str {
        match self {
            AgentState::Starting => "starting",
            AgentState::Working => "working",
            AgentState::Idle => "idle",
            AgentState::Ended => "ended",
            AgentState::Failed => "failed",
        }
    }

    pub fn parse(text: &str) -> Option<AgentState> {
        [
            AgentState::Starting,
            AgentState::Working,
            AgentState::Idle,
            AgentState::Ended,
            AgentState::Failed,
        ]
        .into_iter()
        .find(|state| state.as_str() == text)
    }

    /// A final state is never left, but for an ended root the user resumes (`agent.resume`).
    pub fn is_final(self) -> bool {
        matches!(self, AgentState::Ended | AgentState::Failed)
    }
}

impl Agent {
    /// Whether the agent is a child: it has a parent here, or it is one an agent of another
    /// machine launched, stored with no parent and below depth 0 (`docs/remote.md`, "A tree
    /// across machines"). Every check of a root reads this, never the parent alone.
    pub fn is_child(&self) -> bool {
        self.parent.is_some() || self.depth > 0
    }

    /// Its parent when that parent runs on this machine: none for a root, nor for a child an agent
    /// of another machine launched here, whose parent is that agent stood in for here
    /// (`<agent>@<machine's key>`, the only ids that hold an `@`). What this machine does for a root
    /// it does for such a child; its parent there is told what a parent here is.
    pub fn parent_here(&self) -> Option<&str> {
        self.parent
            .as_deref()
            .filter(|parent| !parent.contains('@'))
    }

    /// The accounts of its tree.
    pub fn accounts(&self) -> TreeAccounts {
        TreeAccounts {
            account: self.account.clone(),
            others: self.other_accounts.clone(),
        }
    }

    /// The account of its tree with `provider`, its own or another: `None` when nothing says it,
    /// which is the first account.
    pub fn account_on(&self, provider: &str) -> Option<&str> {
        if provider == FIRST_WITH_ACCOUNTS {
            return self.account.as_deref();
        }
        self.other_accounts.get(provider).map(String::as_str)
    }

    pub fn to_json(&self) -> serde_json::Value {
        serde_json::to_value(self).expect("an agent is always JSON")
    }
}

/// A new agent id: 12 hexadecimal digits from the system's random source.
pub fn new_id() -> std::io::Result<String> {
    let mut bytes = [0u8; 6];
    getrandom::fill(&mut bytes).map_err(|error| std::io::Error::other(error.to_string()))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_twelve_hexadecimal_digits_and_differ() {
        let (a, b) = (new_id().unwrap(), new_id().unwrap());
        assert_eq!(a.len(), 12);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
    }

    #[test]
    fn a_state_reads_back_from_its_name() {
        for state in [
            AgentState::Starting,
            AgentState::Working,
            AgentState::Idle,
            AgentState::Ended,
            AgentState::Failed,
        ] {
            assert_eq!(AgentState::parse(state.as_str()), Some(state));
        }
        assert!(AgentState::Failed.is_final() && !AgentState::Idle.is_final());
    }
}

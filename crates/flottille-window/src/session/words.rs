//! What a session says of itself: its state, its end, its hours.

use crate::state::AgentState;

use super::{SessionPage, THE_CONVERSATION};
use crate::session_link::TreeAgent;
use crate::shell::now_ms;

/// What the confirmation of ending a session says: how many agents end.
pub fn end_sentence(count: usize) -> String {
    match count {
        0 | 1 => format!("This ends {THE_CONVERSATION}. Its workspace stays."),
        n => format!(
            "This ends {n} agents: {THE_CONVERSATION} and the {} it launched. Workspaces stay.",
            n - 1
        ),
    }
}

/// The state an agent of the tree is drawn with, from what the daemon says of it: only a root can
/// need the user; a child waiting on its parent is waiting, in the colour of what waits outside.
pub fn state_of(agent: &TreeAgent) -> AgentState {
    match agent.state.as_str() {
        "failed" => AgentState::Failed,
        "ended" if agent.state_reason.as_deref() == Some("it reported") => AgentState::Completed,
        "ended" => AgentState::Stopped,
        // A lasting launch is its launcher's child in the tree, and a root of its own: what it
        // needs of the user is said (#1537).
        _ if (agent.parent.is_none() || agent.lasting) && agent.needs_user => AgentState::NeedsYou,
        // Not idle, nor waiting for what happens outside: it works on its conversation.
        _ if agent.compacting => AgentState::Running,
        _ if agent.parent.is_some() && agent.waiting_on.as_deref() == Some("parent") => {
            AgentState::Waiting
        }
        // A lasting launch waits on its launcher's answer as a child waits on its parent's.
        _ if agent.lasting && agent.waiting_on.as_deref() == Some("pilot") => AgentState::Waiting,
        // Between turns, for what happens outside: a pull request's checks, a review.
        _ if agent.waiting_on.as_deref() == Some("subscription") => AgentState::Waiting,
        // Between turns, for its quota's reset.
        "idle" if agent.quota.is_some() => AgentState::Waiting,
        "starting" | "working" => AgentState::Running,
        _ => AgentState::Idle,
    }
}

/// How the page names an agent: its role for the root, its task's title for a child.
pub fn name_of(agent: &TreeAgent) -> String {
    match (&agent.parent, &agent.title) {
        (None, _) => match agent.role.as_str() {
            "" => "root".into(),
            role => role.to_owned(),
        },
        (Some(_), Some(title)) if !title.trim().is_empty() => title.clone(),
        (Some(_), _) => format!("agent {}", agent.id),
    }
}

/// A duration as the page says it: `0.4s`, `38s`, `4m`.
pub fn seconds(ms: u64) -> String {
    match ms {
        0..10_000 => format!("{:.1}s", ms as f64 / 1000.0),
        10_000..120_000 => format!("{}s", ms / 1000),
        _ => format!("{}m", ms / 60_000),
    }
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// When a message was said, in the machine's local time: `31 Oct 2026, 14:05`.
pub fn said_at(ms: u64) -> String {
    said_at_offset(ms, local_offset(ms))
}

/// The time of day of `ms` on the machine's clock: `10:42`.
pub fn clock(ms: u64) -> String {
    let said = said_at(ms);
    said.rsplit(", ").next().unwrap_or(&said).to_owned()
}

/// [`said_at`] at `offset` seconds east of UTC.
pub fn said_at_offset(ms: u64, offset: i64) -> String {
    let seconds = (ms / 1000) as i64 + offset;
    let (days, time) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    // The civil date of a count of days since 1970 (Howard Hinnant's `civil_from_days`).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{day} {} {year}, {:02}:{:02}",
        MONTHS[(month - 1) as usize],
        time / 3600,
        time % 3600 / 60
    )
}

/// What the Workspace section's line of a session blocked by someone else says: `Waits for Maya ·
/// since 14:02`, the day said too when it is not today.
pub fn blocked_line(blocked: &crate::model::Blocked, what: bool) -> String {
    let since = since_at_offset(blocked.since, now_ms(), local_offset(blocked.since));
    match what {
        true => format!(
            "Waits for {}: {} · since {since}",
            blocked.who(),
            blocked.why
        ),
        false => format!("Waits for {} · since {since}", blocked.who()),
    }
}

/// The line's tooltip: it needs nothing of the user.
pub fn blocked_tip(blocked: &crate::model::Blocked) -> String {
    let answers = match blocked.by.len() {
        1 => format!("{} answers", blocked.who()),
        _ => "they answer".to_owned(),
    };
    format!("It comes back by itself when {answers}.")
}

/// When `ms` was, as a wait says it at `now`, `offset` seconds east of UTC: its time of day
/// when it is the same day, else its date too (`31 Oct 2026, 14:05`).
pub fn since_at_offset(ms: u64, now: u64, offset: i64) -> String {
    let said = said_at_offset(ms, offset);
    let today = said_at_offset(now, offset);
    let day = |at: &str| at.rsplit_once(", ").map(|(day, _)| day.to_owned());
    match day(&said) == day(&today) {
        true => said.rsplit(", ").next().unwrap_or(&said).to_owned(),
        false => said,
    }
}

/// How far east of UTC the machine's clock was at `ms`, in seconds.
pub(crate) fn local_offset(ms: u64) -> i64 {
    jiff::Timestamp::from_second((ms / 1000) as i64).map_or(0, |at| {
        let offset = jiff::tz::TimeZone::system().to_offset(at);
        i64::from(offset.seconds())
    })
}

impl SessionPage {
    /// What the line in place of the composer says once the session ended, and whether it offers
    /// Resume: `None` while the root runs.
    pub fn ended_line(&self) -> Option<(String, bool)> {
        let root = self.root()?;
        let reason = root
            .state_reason
            .as_deref()
            .unwrap_or_default()
            .trim_end_matches('.');
        let why = match (root.state.as_str(), reason) {
            ("ended", "stopped by the user") => "stopped by you".to_owned(),
            ("ended", "") => "stopped".to_owned(),
            ("ended", reason) => reason.to_owned(),
            ("failed", "") => "failed".to_owned(),
            ("failed", reason) => format!("failed: {reason}"),
            _ => return None,
        };
        Some((format!("This session ended: {why}."), root.resumable))
    }
}

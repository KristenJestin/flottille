//! `usage.stats` (`docs/usage.md`, `docs/protocol.md`): the weighted tokens the agents of this
//! machine used over a period, split by hour, day, model, provider, role, tuning, effort,
//! purpose, account, bot, project or session, or by two of them, and the tasks they went to, with the cost
//! per merged task and the cost of a review; and the bot each turn is for, as it is recorded.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use flottille_core::agent::TurnUsage;
use flottille_core::secrets::Secrets;
use flottille_core::store::{UnservedCall, now_ms};
use flottille_core::usage::{self, CACHE_READ, CACHE_WRITE, INPUT, OUTPUT, UNKNOWN};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::daemon::Daemon;
use crate::projects::Failure;

/// The period read when none is asked: the last 30 days.
const DEFAULT_SPAN: u64 = 30 * 24 * 3_600_000;

/// The costliest sessions a split by session names; the rest is summed in one part.
const SESSIONS: usize = 20;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum By {
    #[default]
    Day,
    Hour,
    Model,
    Provider,
    Role,
    Tuning,
    Effort,
    Purpose,
    Account,
    Bot,
    Project,
    Session,
}

const BYS: [By; 12] = [
    By::Day,
    By::Hour,
    By::Model,
    By::Provider,
    By::Role,
    By::Tuning,
    By::Effort,
    By::Purpose,
    By::Account,
    By::Bot,
    By::Project,
    By::Session,
];

/// A split: by one key, or each part of the first split again by a second (`purpose,effort`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
#[serde(try_from = "String")]
struct Split(By, Option<By>);

impl TryFrom<String> for Split {
    type Error = String;

    fn try_from(text: String) -> Result<Split, String> {
        let one = |name: &str| {
            BYS.into_iter()
                .find(|by| by_name(*by) == name)
                .ok_or_else(|| {
                    format!(
                        "no split `{name}`: day, hour, model, provider, role, tuning, effort, \
                         purpose, account, bot, project or session"
                    )
                })
        };
        match text.split_once(',') {
            None => Ok(Split(one(&text)?, None)),
            Some((first, second)) => {
                let (first, second) = (one(first.trim())?, one(second.trim())?);
                if first == second {
                    return Err(format!("`{text}` splits twice by the same"));
                }
                Ok(Split(first, Some(second)))
            }
        }
    }
}

impl Split {
    fn name(self) -> String {
        match self.1 {
            None => by_name(self.0).to_owned(),
            Some(second) => format!("{},{}", by_name(self.0), by_name(second)),
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    project: Option<String>,
    since: Option<u64>,
    until: Option<u64>,
    #[serde(default)]
    by: Split,
    /// Other splits of the same rows, answered beside `groups` (`also` in the answer).
    #[serde(default)]
    also: Vec<Split>,
}

/// How a task ended, as far as its project's forge says (`docs/usage.md`, "One task").
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Outcome {
    Merged,
    Failed,
    InProgress,
    /// Its project has no forge: no outcome is known.
    Unknown,
}

pub fn call(daemon: &Daemon, method: &str, params: Value) -> Result<Value, Failure> {
    match method {
        "usage.stats" => stats(
            daemon,
            match params {
                Value::Null => Asked::default(),
                params => serde_json::from_value(params)?,
            },
        ),
        method => Err(Failure::new(
            "unknown-method",
            format!("unknown method `{method}`"),
        )),
    }
}

fn stats(daemon: &Daemon, asked: Asked) -> Result<Value, Failure> {
    let until = asked.until.unwrap_or_else(now_ms);
    let since = asked
        .since
        .unwrap_or_else(|| until.saturating_sub(DEFAULT_SPAN));
    if since > until {
        return Err(Failure::new(
            "invalid-params",
            "the period starts after it ends",
        ));
    }
    // The turns, those of the period before, as long, and the models their agents recorded, in one
    // access.
    let since_before = since.saturating_sub(until - since);
    let (mut rows, before, models, first) = daemon.read(|store| {
        Ok((
            store.turn_usage_between(asked.project.as_deref(), since, until)?,
            store.turn_usage_between(asked.project.as_deref(), since_before, since)?,
            store.turn_models(ALIASED)?,
            store.first_turn_at()?,
        ))
    })?;
    let aliases = resolve_aliases(&models, &mut rows);
    let shared = shared_accounts(&rows);
    // The workspaces' branches and the merged pull requests are read once for the whole answer.
    let (branches, merged) = daemon.read(|store| {
        Ok((
            store.workspace_branches(asked.project.as_deref())?,
            store.merged_branches(asked.project.as_deref())?,
        ))
    })?;
    // Each project's forge is read once: whether it declares one.
    let mut forged: HashMap<&str, bool> = HashMap::new();
    let mut outcomes: HashMap<(String, String), Outcome> = HashMap::new();
    for row in &rows {
        let Some(workspace) = &row.workspace else {
            continue;
        };
        let task = (row.project.clone(), workspace.clone());
        if outcomes.contains_key(&task) {
            continue;
        }
        let has_forge = *forged.entry(&row.project).or_insert_with(|| {
            crate::projects::load_project(daemon, &row.project)
                .is_ok_and(|project| project.repositories.iter().any(|r| r.forge.is_some()))
        });
        let outcome = match (has_forge, branches.get(&task)) {
            (false, _) => Outcome::Unknown,
            (true, Some((branch, _)))
                if merged.contains(&(row.project.clone(), branch.clone())) =>
            {
                Outcome::Merged
            }
            (true, Some((_, true))) => Outcome::InProgress,
            (true, _) => Outcome::Failed,
        };
        outcomes.insert(task, outcome);
    }
    // The calls and the session each of their agents is in, in one access.
    let (unserved, roots) = daemon.read(|store| {
        let calls = store.unserved_calls_between(asked.project.as_deref(), since, until)?;
        let agents: BTreeSet<&str> = calls.iter().filter_map(|c| c.agent.as_deref()).collect();
        let roots: HashMap<String, String> = agents
            .into_iter()
            .map(|agent| (agent.to_owned(), crate::tree::root_in(store, agent)))
            .collect();
        Ok((calls, roots))
    })?;
    let all: Vec<&TurnUsage> = rows.iter().collect();
    let tasks = tasks(&all, &outcomes);
    // A session is named by its root's title now, or the title its turns were recorded under.
    let titles: HashMap<String, Option<String>> = {
        // One pass: each session's last title recorded on its root's own turns.
        let mut then: HashMap<&str, Option<&str>> = HashMap::new();
        for row in &rows {
            let title = then.entry(row.session.as_str()).or_default();
            if row.agent == row.session && row.title.is_some() {
                *title = row.title.as_deref();
            }
            // A bot by its name now, or the one its turns were recorded under.
            if let Some(bot) = row.bot.as_deref().filter(|bot| !bot.is_empty()) {
                let name = then.entry(bot).or_default();
                *name = row.bot_name.as_deref().or(*name);
            }
        }
        let sessions: Vec<String> = then.keys().map(|session| (*session).to_owned()).collect();
        // A bot is a part of its own, named by its name.
        let now = daemon.read(|store| store.agent_titles(&sessions))?;
        then.into_iter()
            .map(|(session, then)| {
                let now = now.get(session).cloned();
                (session.to_owned(), now.or(then.map(str::to_owned)))
            })
            .collect()
    };
    let read = Read {
        zone: TimeZone::system(),
        outcomes,
        titles,
        aliases,
        shared,
    };
    Ok(json!({
        "project": asked.project,
        "since": since,
        "until": until,
        "by": asked.by.name(),
        // What a client needs to say a day of this machine as this machine does.
        "zone": read.zone.iana_name(),
        "first": first,
        "weights": {"input": INPUT, "cache_write": CACHE_WRITE, "cache_read": CACHE_READ,
            "output": OUTPUT},
        "total": sum(&all),
        "before": {"since": since_before, "until": since,
            "total": sum(&before.iter().collect::<Vec<_>>())},
        "filled": filled(&all),
        "weeks": weeks(&all, &unserved, (since, until), &read),
        "costliest": costliest(&all, &unserved, &read),
        "reviews": reviews(&all, tasks["cost_per_merged_task"].as_f64()),
        "tasks": tasks,
        "groups": groups(&all, asked.by, &read),
        "also": asked.also.iter().map(|by| (by.name(), json!(groups(&all, *by, &read))))
            .collect::<serde_json::Map<_, _>>(),
        "calls": calls(&unserved, &roots, &read.zone),
    }))
}

/// The most frequent reasons a week lists.
const REASONS: usize = 10;

/// The longest reason said, in characters: the rest of a long first sentence is left out.
const REASON_CHARS: usize = 200;

/// The most of an answer, in bytes, read for its first sentence: a failed command's output may be
/// long, and only its start is kept.
const REASON_HEAD: usize = 8 * 1024;

/// A reason calls were refused or failed for: their tool and the first sentence of the answer.
type ReasonKey<'a> = (Option<&'a str>, Option<String>);

/// A week of calls refused and failed: their counts, and each reason by its tool and its first
/// sentence, with how many calls it was and the last of them.
#[derive(Default)]
struct Week<'a> {
    refused: u64,
    failed: u64,
    reasons: HashMap<ReasonKey<'a>, (u64, &'a UnservedCall)>,
}

/// The tool calls refused and failed, by week, the oldest first: a week is the Monday it starts
/// on, in the machine's time zone (`docs/protocol.md`, `usage.stats`), with its most frequent
/// reasons, each with the session of its last call (`roots`, by agent).
fn calls(
    unserved: &[UnservedCall],
    roots: &HashMap<String, String>,
    zone: &TimeZone,
) -> Vec<Value> {
    let secrets = Secrets::new(&std::env::vars_os().collect(), &[]);
    let mut weeks: BTreeMap<String, Week> = BTreeMap::new();
    for call in unserved {
        let Some(monday) = monday(call.at, zone) else {
            continue;
        };
        let week = weeks.entry(monday.to_string()).or_default();
        match call.outcome.as_str() {
            "refused" => week.refused += 1,
            _ => week.failed += 1,
        }
        let reason = call
            .answer
            .as_ref()
            .and_then(|answer| reason(answer, &secrets));
        let (count, last) = week
            .reasons
            .entry((call.tool.as_deref(), reason))
            .or_insert((0, call));
        *count += 1;
        if call.at >= last.at {
            *last = call;
        }
    }
    weeks
        .into_iter()
        .map(|(monday, week)| {
            let mut reasons: Vec<_> = week.reasons.into_iter().collect();
            reasons.sort_by(|((tool_a, a), (count_a, _)), ((tool_b, b), (count_b, _))| {
                count_b.cmp(count_a).then(tool_a.cmp(tool_b)).then(a.cmp(b))
            });
            let reasons: Vec<Value> = reasons
                .into_iter()
                .take(REASONS)
                .map(|((tool, reason), (count, last))| {
                    let session = last
                        .agent
                        .as_ref()
                        .map(|agent| roots.get(agent).cloned().unwrap_or_else(|| agent.clone()));
                    json!({"tool": tool, "reason": reason, "count": count,
                        "session": session, "agent": last.agent})
                })
                .collect();
            json!({"week": monday, "refused": week.refused, "failed": week.failed,
                "reasons": reasons})
        })
        .collect()
}

/// The Monday of the week `at` is in, in the machine's time zone.
fn monday(at: u64, zone: &TimeZone) -> Option<jiff::civil::Date> {
    let day = Timestamp::from_millisecond(at as i64)
        .ok()?
        .to_zoned(zone.clone())
        .date();
    Some(
        day.checked_sub(jiff::Span::new().days(day.weekday().to_monday_zero_offset()))
            .unwrap_or(day),
    )
}

/// The weighted tokens of `rows` by what filled their context (`usage::FILLED`).
fn filled(rows: &[&TurnUsage]) -> Value {
    let mut parts = [0.0; usage::FILLED.len()];
    for row in rows {
        let split = usage::split(&row.used, row.purpose.as_deref(), row.filled.as_ref());
        for (part, more) in parts.iter_mut().zip(split) {
            *part += more;
        }
    }
    usage::FILLED
        .iter()
        .zip(parts)
        .map(|(name, part)| ((*name).to_owned(), json!(part)))
        .collect::<serde_json::Map<_, _>>()
        .into()
}

/// The weekly trend (`docs/usage.md`, "The weekly trend"): each week of the period from the first
/// with a turn or a refused call, the oldest first, named by its Monday, with the cost per merged task, the share of the finished tasks that
/// failed, the cache reads' share of the cost and the calls refused; the sets of optimisations
/// on, marked when they are not those of the last week with turns before; and the change from
/// the week before when it had turns: the cost as a ratio, the shares as differences, the
/// refusals as a count.
fn weeks(
    rows: &[&TurnUsage],
    unserved: &[UnservedCall],
    (since, until): (u64, u64),
    read: &Read,
) -> Vec<Value> {
    let mut weeks: BTreeMap<jiff::civil::Date, (Vec<&TurnUsage>, u64)> = BTreeMap::new();
    for row in rows {
        if let Some(week) = monday(row.started_at, &read.zone) {
            weeks.entry(week).or_default().0.push(row);
        }
    }
    for call in unserved.iter().filter(|call| call.outcome == "refused") {
        if let Some(week) = monday(call.at, &read.zone) {
            weeks.entry(week).or_default().1 += 1;
        }
    }
    // From the first week with a turn or a refused call (a period from the start of time holds
    // thousands of empty weeks before it) to the period's last, the weeks between included.
    if let (Some(first), Some(last)) = (
        weeks.keys().next().copied(),
        monday(until.saturating_sub(1).max(since), &read.zone),
    ) {
        let mut week = first;
        while week <= last {
            weeks.entry(week).or_default();
            let Ok(next) = week.checked_add(jiff::Span::new().days(7)) else {
                break;
            };
            week = next;
        }
    }
    let mut said: Vec<Value> = Vec::new();
    let mut tuned_before: Option<BTreeSet<&str>> = None;
    for (week, (rows, refused)) in &weeks {
        let sums = sum(rows);
        let tasks = tasks(rows, &read.outcomes);
        let (merged, failed) = (
            tasks["merged"].as_u64().unwrap_or_default(),
            tasks["failed"].as_u64().unwrap_or_default(),
        );
        let tunings: BTreeSet<&str> = rows.iter().map(|row| row.tuning.as_str()).collect();
        let worked = !rows.is_empty();
        let changed = worked
            && tuned_before
                .as_ref()
                .is_some_and(|before| *before != tunings);
        let mut one = json!({
            "week": week.to_string(),
            "weighted": sums["weighted"],
            "merged": merged,
            "failed": failed,
            "cost_per_merged_task": tasks["cost_per_merged_task"],
            "failed_share": (merged + failed > 0).then(|| failed as f64 / (merged + failed) as f64),
            "cache_read_share": sums["cache_read_share"],
            "refused": refused,
            "tunings": tunings,
            "tuning_changed": changed,
            "change": Value::Null,
        });
        if let Some(before) = said.last().filter(|before| {
            before["weighted"]
                .as_f64()
                .is_some_and(|weighted| weighted > 0.0)
        }) {
            let ratio = |now: &Value, then: &Value| {
                now.as_f64()
                    .zip(then.as_f64().filter(|then| *then > 0.0))
                    .map(|(now, then)| now / then - 1.0)
            };
            let difference = |key: &str| {
                one[key]
                    .as_f64()
                    .zip(before[key].as_f64())
                    .map(|(now, then)| now - then)
            };
            one["change"] = json!({
                "cost_per_merged_task": ratio(&one["cost_per_merged_task"],
                    &before["cost_per_merged_task"]),
                "failed_share": difference("failed_share"),
                "cache_read_share": difference("cache_read_share"),
                "refused": *refused as i64 - before["refused"].as_i64().unwrap_or_default(),
            });
        }
        if worked {
            tuned_before = Some(tunings);
        }
        said.push(one);
    }
    said
}

/// The costliest tasks listed.
const COSTLIEST: usize = 10;

/// The [`COSTLIEST`] tasks that cost the most in the period, the costliest first, each with what
/// explains its cost: its turns, the calls of its agents refused, its compactions, the share of
/// its weighted tokens that tool outputs and files read filled (`null` when nothing of its context
/// was recorded), how it ended, its weighted tokens by what filled its context, the session that
/// cost it the most, with its title and the bot it was for, and when its last turn started.
fn costliest(rows: &[&TurnUsage], unserved: &[UnservedCall], read: &Read) -> Vec<Value> {
    #[derive(Default)]
    struct Task<'a> {
        rows: Vec<&'a TurnUsage>,
        turns: HashSet<(&'a str, u64)>,
        compactions: HashSet<(&'a str, u64)>,
        sessions: BTreeMap<&'a str, f64>,
        refused: u64,
    }
    let mut tasks: HashMap<(&str, &str), Task> = HashMap::new();
    let mut of_agent: HashMap<&str, (&str, &str)> = HashMap::new();
    for row in rows {
        let Some(workspace) = row.workspace.as_deref() else {
            continue;
        };
        let key = (row.project.as_str(), workspace);
        let task = tasks.entry(key).or_default();
        task.rows.push(row);
        task.turns.insert((row.agent.as_str(), row.started_at));
        if row.purpose.as_deref() == Some(usage::Purpose::Compaction.as_str()) {
            task.compactions
                .insert((row.agent.as_str(), row.started_at));
        }
        *task.sessions.entry(row.session.as_str()).or_default() += usage::weighted(&row.used);
        of_agent.entry(row.agent.as_str()).or_insert(key);
    }
    for call in unserved.iter().filter(|call| call.outcome == "refused") {
        if let Some(task) = call
            .agent
            .as_deref()
            .and_then(|agent| of_agent.get(agent))
            .and_then(|key| tasks.get_mut(key))
        {
            task.refused += 1;
        }
    }
    let mut tasks: Vec<((&str, &str), Task, f64)> = tasks
        .into_iter()
        .map(|(key, task)| {
            let cost = task.rows.iter().map(|row| usage::weighted(&row.used)).sum();
            (key, task, cost)
        })
        .collect();
    tasks.sort_by(|a, b| b.2.total_cmp(&a.2).then(a.0.cmp(&b.0)));
    tasks
        .into_iter()
        .take(COSTLIEST)
        .map(|((project, workspace), task, cost)| {
            let filled = filled(&task.rows);
            let known = filled[UNKNOWN].as_f64().unwrap_or_default() < cost;
            let outputs = filled["files"].as_f64().unwrap_or_default()
                + filled["tools"].as_f64().unwrap_or_default();
            let outcome = read
                .outcomes
                .get(&(project.to_owned(), workspace.to_owned()))
                .copied()
                .unwrap_or(Outcome::Unknown);
            let session = task
                .sessions
                .iter()
                .max_by(|a, b| a.1.total_cmp(b.1).then(b.0.cmp(a.0)))
                .map(|(session, _)| *session);
            let last = task.rows.iter().max_by_key(|row| row.started_at);
            let bot = task
                .rows
                .iter()
                .filter(|row| Some(row.session.as_str()) == session)
                .max_by_key(|row| row.started_at)
                .and_then(|row| row.bot.as_deref());
            json!({
                "project": project,
                "workspace": workspace,
                "weighted": cost,
                "outcome": outcome_name(outcome),
                "turns": task.turns.len(),
                "refused": task.refused,
                "compactions": task.compactions.len(),
                "tool_output_share": (known && cost > 0.0).then(|| outputs / cost),
                "filled": filled,
                "session": session,
                "title": session.and_then(|session| read.titles.get(session).cloned().flatten()),
                "bot": bot,
                "last": last.map(|row| row.started_at),
            })
        })
        .collect()
}

fn outcome_name(outcome: Outcome) -> &'static str {
    match outcome {
        Outcome::Merged => "merged",
        Outcome::Failed => "failed",
        Outcome::InProgress => "in_progress",
        Outcome::Unknown => "unknown",
    }
}

/// What the agent was told of a call, as its report holds it (the text of its content, else its
/// output when that is a text), masked, its first sentence: what calls refused by the same rule
/// share, whatever the rest says of each.
fn reason(answer: &Value, secrets: &Secrets) -> Option<String> {
    let mut texts: Vec<&str> = answer["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| item["content"]["text"].as_str())
        .collect();
    if texts.is_empty() {
        texts.extend(answer["raw_output"].as_str());
    }
    let text = masked_head(&texts.join("\n"), secrets);
    let text = text.trim();
    let mut end = text.len();
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        let next = chars.peek().map(|(_, next)| *next);
        if c == '\n' {
            end = at;
            break;
        }
        if matches!(c, '.' | '!' | '?') && next.is_none_or(char::is_whitespace) {
            end = at + c.len_utf8();
            break;
        }
    }
    let sentence = text[..end].trim_end();
    let sentence: String = match sentence.chars().count() > REASON_CHARS {
        true => sentence
            .chars()
            .take(REASON_CHARS - 1)
            .chain(['…'])
            .collect(),
        false => sentence.to_owned(),
    };
    (!sentence.is_empty()).then_some(sentence)
}

/// The start of `text`, masked: only its head, not a long output whole, and of the head the part
/// that masks alone as it does in the whole text (`Secrets::settled`), so that no secret the cut
/// crosses shows a part of itself.
fn masked_head(text: &str, secrets: &Secrets) -> String {
    if text.len() <= REASON_HEAD {
        return secrets.mask(text);
    }
    let mut at = REASON_HEAD;
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    let window = &text[..at];
    secrets.mask(&window[..secrets.settled(window)])
}

/// The most launchers read above an agent.
const LAUNCHERS: usize = 64;

/// The bot the turns of `agent` are for (`docs/usage.md`, "The bot"), as they are recorded: its id
/// and its name, an empty id when they are for none, nothing when it is not known. The bot is the
/// agent itself, or the first one above it among what launched it: its parent, the agent that
/// launched its session, and so on, on every machine alike. Of an agent of another machine, its
/// launch here says whether it is a bot, and the ghost of its session what launched it there.
pub fn bot_of(daemon: &Daemon, agent: &str) -> (Option<String>, Option<String>) {
    let of = |bot: &str| (Some(bot.to_owned()), bot_name(daemon, bot));
    let of_none = (Some(String::new()), None);
    let not_known = (None, None);
    let own_key = crate::link::remote_of(daemon).map(|remote| remote.own_key());
    let mut at = agent.to_owned();
    for _ in 0..LAUNCHERS {
        let Some((id, machine)) = at.split_once('@') else {
            if crate::bots::is_bot(daemon, &at) {
                return of(&at);
            }
            let Ok(Some(found)) = daemon.read(|store| store.agent(&at)) else {
                return not_known;
            };
            let Some(up) = crate::across::parent_of(daemon, &found).or(found.launched_by) else {
                return of_none;
            };
            at = match crate::across::launcher_there(daemon, &at, &up) {
                Some((bot, true)) => return of(bot.split('@').next().unwrap_or_default()),
                Some((session, false)) => session,
                None => up,
            };
            continue;
        };
        if own_key.as_ref().is_ok_and(|own| own == machine) {
            at = id.to_owned();
            continue;
        }
        if crate::link::bot_stood_in(daemon, &at).is_some() {
            return of(id);
        }
        let Ok(Some(line)) = daemon.read(|store| store.ghost_line(machine, id)) else {
            return not_known;
        };
        if let Some(bot) = line["bot"].as_str() {
            return of(bot);
        }
        at = match line["launched_by"].as_str() {
            None => return of_none,
            Some(up) if up.contains('@') => up.to_owned(),
            Some(up) => format!("{up}@{machine}"),
        };
    }
    not_known
}

/// The name of the bot `id`, of this machine or of another that lists it.
fn bot_name(daemon: &Daemon, id: &str) -> Option<String> {
    if let Some(bot) = crate::bots::of_record(daemon, id) {
        return Some(bot.name);
    }
    let kept = daemon.read(|store| store.machine_sessions()).ok()?;
    kept.iter()
        .flat_map(|(_, _, list, _)| list["bots"].as_array().into_iter().flatten())
        .find(|bot| bot["id"] == id)
        .and_then(|bot| Some(bot["name"].as_str()?.to_owned()))
}

/// What a split reads beside the rows: the machine's time zone, the tasks' outcomes, the
/// sessions' titles.
struct Read {
    zone: TimeZone,
    outcomes: HashMap<(String, String), Outcome>,
    titles: HashMap<String, Option<String>>,
    /// The aliases whose model is not known, kept apart in a split by model.
    aliases: HashSet<String>,
    /// The names of the accounts that several providers' rows have.
    shared: HashSet<String>,
}

/// The account of a row by its name. One recorded before its provider had several ran on the first
/// one. `None` before any was recorded.
fn account_of(row: &TurnUsage) -> Option<String> {
    let account = row.account.as_deref()?;
    Some(crate::accounts::counted(Some(account)))
}

/// The names of the accounts that the rows of several providers have.
fn shared_accounts(rows: &[TurnUsage]) -> HashSet<String> {
    let mut of: HashMap<String, &str> = HashMap::new();
    let mut shared = HashSet::new();
    for row in rows {
        let Some(account) = account_of(row) else {
            continue;
        };
        if *of.entry(account.clone()).or_insert(&row.provider) != row.provider {
            shared.insert(account);
        }
    }
    shared
}

/// The provider whose rows may hold an alias: its bridge recorded the one a session was started
/// on before it recorded the model that answered. Another provider's `o3` beside its `o3-mini`
/// is two models.
const ALIASED: &str = "claude";

/// What an alias a turn recorded stood for (`docs/usage.md`, "The model"): of [`ALIASED`]'s rows
/// alone, an alias is a model id of one word that is a word of another (`opus` of
/// `claude-opus-5-5`; Claude's own ids are never one word), and a row of it takes the one model of
/// its agent's turns it is a word of. With none or several, the row keeps the alias, and the alias
/// is in the set returned.
fn resolve_aliases(models: &[(String, String)], rows: &mut [TurnUsage]) -> HashSet<String> {
    let stands_for = |alias: &str, model: &str| {
        !alias.contains('-') && model != alias && model.split('-').any(|word| word == alias)
    };
    let aliases: HashSet<&str> = models
        .iter()
        .map(|(_, alias)| alias.as_str())
        .filter(|alias| models.iter().any(|(_, model)| stands_for(alias, model)))
        .collect();
    let mut kept = HashSet::new();
    for row in rows.iter_mut().filter(|row| row.provider == ALIASED) {
        let Some(alias) = row
            .used
            .model
            .clone()
            .filter(|model| aliases.contains(model.as_str()))
        else {
            continue;
        };
        let meant: BTreeSet<&str> = models
            .iter()
            .filter(|(agent, model)| *agent == row.agent && stands_for(&alias, model))
            .map(|(_, model)| model.as_str())
            .collect();
        match meant.len() {
            1 => row.used.model = meant.first().map(|model| (*model).to_owned()),
            _ => {
                kept.insert(alias);
            }
        }
    }
    kept
}

/// `rows` split `by`: each part with its sums and its tasks, in the order of its key, and, split
/// by two, its own parts by the second. Hours come as they passed. Bots and sessions come the
/// costliest first, of the sessions the first [`SESSIONS`] named and the rest summed in one part,
/// its key empty, which says how many it holds.
fn groups(rows: &[&TurnUsage], by: Split, read: &Read) -> Vec<Value> {
    let mut parts: BTreeMap<String, Vec<&TurnUsage>> = BTreeMap::new();
    for row in rows {
        parts.entry(key(row, by.0, read)).or_default().push(row);
    }
    let mut parts: Vec<(String, Vec<&TurnUsage>, Option<usize>)> = parts
        .into_iter()
        .map(|(key, rows)| (key, rows, None))
        .collect();
    if by.0 == By::Hour {
        // The names of an hour that comes twice are not in the order they passed.
        parts.sort_by_key(|(_, rows, _)| rows.iter().map(|row| row.started_at).min());
    }
    if matches!(by.0, By::Bot | By::Session) {
        let cost = |rows: &[&TurnUsage]| -> f64 {
            rows.iter().map(|row| usage::weighted(&row.used)).sum()
        };
        parts.sort_by(|a, b| cost(&b.1).total_cmp(&cost(&a.1)).then(a.0.cmp(&b.0)));
        if by.0 == By::Session && parts.len() > SESSIONS {
            let rest = parts.split_off(SESSIONS);
            let others = rest.len();
            let rows = rest.into_iter().flat_map(|(_, rows, _)| rows).collect();
            parts.push((String::new(), rows, Some(others)));
        }
    }
    parts
        .iter()
        .map(|(key, rows, others)| {
            let mut group = sum(rows);
            group["key"] = json!(key);
            group["tasks"] = tasks(rows, &read.outcomes);
            match others {
                Some(others) => group["others"] = json!(others),
                None if matches!(by.0, By::Bot | By::Session) => {
                    group["title"] = json!(read.titles.get(key).cloned().flatten())
                }
                None if by.0 == By::Model && read.aliases.contains(key) => {
                    group["alias"] = json!(true)
                }
                None => {}
            }
            if let Some(second) = by.1 {
                group["split"] = json!(groups(rows, Split(second, None), read));
            }
            group
        })
        .collect()
}

/// The cost of a review (`docs/usage.md`, "The cost of a review"): the turns of a review, its
/// agents' and the judgements and compactions done for them, how many reviews they were (a review
/// is its pilot), their agents and their efforts, the cost of one on average and its share of the
/// cost per merged task.
fn reviews(rows: &[&TurnUsage], per_task: Option<f64>) -> Value {
    let rows: Vec<&TurnUsage> = rows
        .iter()
        .copied()
        .filter(|row| row.review.is_some())
        .collect();
    let own: Vec<&TurnUsage> = rows
        .iter()
        .copied()
        .filter(|row| row.purpose.as_deref() == Some(usage::Purpose::Review.as_str()))
        .collect();
    let count = rows
        .iter()
        .filter_map(|row| row.review.as_deref())
        .collect::<HashSet<_>>()
        .len();
    let agents = own
        .iter()
        .map(|row| row.agent.as_str())
        .collect::<HashSet<_>>()
        .len();
    let efforts: BTreeSet<&str> = own
        .iter()
        .filter_map(|row| row.effort.as_deref())
        .filter(|effort| !effort.is_empty())
        .collect();
    let weighted: f64 = rows.iter().map(|row| usage::weighted(&row.used)).sum();
    let per_review = (count > 0).then(|| weighted / count as f64);
    json!({
        "count": count,
        "weighted": weighted,
        "per_review": per_review,
        "agents": agents,
        "agents_per_review": (count > 0).then(|| agents as f64 / count as f64),
        "efforts": efforts,
        "share_of_task": per_review.zip(per_task.filter(|cost| *cost > 0.0))
            .map(|(review, task)| review / task),
    })
}

fn by_name(by: By) -> &'static str {
    match by {
        By::Day => "day",
        By::Hour => "hour",
        By::Model => "model",
        By::Provider => "provider",
        By::Role => "role",
        By::Tuning => "tuning",
        By::Effort => "effort",
        By::Purpose => "purpose",
        By::Account => "account",
        By::Bot => "bot",
        By::Project => "project",
        By::Session => "session",
    }
}

/// The part of a split a row is in: a day is the machine's own (`docs/usage.md`).
fn key(row: &TurnUsage, by: By, read: &Read) -> String {
    match by {
        By::Day => Timestamp::from_millisecond(row.started_at as i64)
            .map(|at| at.to_zoned(read.zone.clone()).date().to_string())
            .unwrap_or_default(),
        // With its offset from UTC: the hour that comes twice as the clocks go back is two hours.
        By::Hour => Timestamp::from_millisecond(row.started_at as i64)
            .map(|at| {
                let at = at.to_zoned(read.zone.clone());
                at.strftime("%Y-%m-%dT%H:00%:z").to_string()
            })
            .unwrap_or_default(),
        By::Model => row.used.model.clone().unwrap_or_default(),
        By::Provider => row.provider.clone(),
        By::Role => row.role.clone(),
        By::Tuning => row.tuning.clone(),
        By::Effort => row.effort.clone().unwrap_or_else(|| UNKNOWN.to_owned()),
        // The turns of a session that wrote a spec, while Flottille had them, are a session's.
        By::Purpose => match row.purpose.as_deref() {
            Some("spec") => usage::Purpose::Session.as_str().to_owned(),
            purpose => purpose.unwrap_or(UNKNOWN).to_owned(),
        },
        By::Account => match account_of(row) {
            // Two programs may each have an account of that name: whose it is, then.
            Some(account) if read.shared.contains(&account) => {
                let title = crate::providers::get(&row.provider).map_or("", |p| p.title);
                format!("{title} · {account}")
            }
            account => account.unwrap_or_else(|| UNKNOWN.to_owned()),
        },
        By::Bot => row.bot.clone().unwrap_or_else(|| UNKNOWN.to_owned()),
        By::Project => row.project.clone(),
        By::Session => row.session.clone(),
    }
}

/// The weighted tokens of `rows`, with their parts, the rows that lacked a count, the share of the
/// weighted tokens that were cache reads (`null` when there are none), the share of the context
/// read from the cache (`null` with no context), and whether their prompts were too short to
/// cache: tokens used, every row Claude's with its cache writes and reads said, all 0
/// (`docs/usage.md`, "The small model and the cache").
fn sum(rows: &[&TurnUsage]) -> Value {
    let (mut input, mut output, mut cache_read, mut cache_write, mut missing) = (0, 0, 0, 0, 0);
    let mut weighted = 0.0;
    for row in rows {
        let used = &row.used;
        weighted += usage::weighted(used);
        input += used.input.unwrap_or(0);
        output += used.output.unwrap_or(0);
        cache_read += used.cache_read.unwrap_or(0);
        cache_write += used.cache_write.unwrap_or(0);
        missing += u64::from(usage::missing(used));
    }
    let share = (weighted > 0.0).then(|| CACHE_READ * cache_read as f64 / weighted);
    // Only Claude counts what it writes to the cache: OpenAI caches by itself and says no write,
    // so a 0 there tells nothing of a prompt's length.
    let said = rows.iter().all(|row| {
        row.provider == "claude" && row.used.cache_write.is_some() && row.used.cache_read.is_some()
    });
    let too_short = weighted > 0.0 && said && cache_read == 0 && cache_write == 0;
    let context = input + cache_read + cache_write;
    let hit = (context > 0).then(|| cache_read as f64 / context as f64);
    json!({
        "weighted": weighted,
        "input": input,
        "output": output,
        "cache_read": cache_read,
        "cache_write": cache_write,
        "missing": missing,
        "cache_read_share": share,
        "cache_hit": hit,
        "too_short_to_cache": too_short,
    })
}

/// The tasks `rows` went to, by outcome, and the cost per merged task: the cost of the finished
/// ones, merged and failed, over the number merged (`null` with none merged). A turn in `main`
/// is in no task.
fn tasks(rows: &[&TurnUsage], outcomes: &HashMap<(String, String), Outcome>) -> Value {
    let mut cost: HashMap<(&str, &str), f64> = HashMap::new();
    for row in rows {
        if let Some(workspace) = &row.workspace {
            *cost.entry((&row.project, workspace)).or_default() += usage::weighted(&row.used);
        }
    }
    let (mut merged, mut failed, mut in_progress, mut unknown) = (0u64, 0u64, 0u64, 0u64);
    let mut finished = 0.0;
    for ((project, workspace), spent) in &cost {
        let task = ((*project).to_owned(), (*workspace).to_owned());
        match outcomes.get(&task).copied().unwrap_or(Outcome::Unknown) {
            Outcome::Merged => {
                merged += 1;
                finished += spent;
            }
            Outcome::Failed => {
                failed += 1;
                finished += spent;
            }
            Outcome::InProgress => in_progress += 1,
            Outcome::Unknown => unknown += 1,
        }
    }
    json!({
        "merged": merged,
        "failed": failed,
        "in_progress": in_progress,
        "unknown": unknown,
        "finished_cost": finished,
        "cost_per_merged_task": (merged > 0).then(|| finished / merged as f64),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #1754: a failed run's long output is masked only where it is kept. Its first sentence
    /// comes out masked whatever follows, and a token across the end of the head shows no part of
    /// itself.
    #[test]
    fn a_reason_is_the_masked_first_sentence_of_an_answer_however_long() {
        let secrets = Secrets::new(&BTreeMap::new(), &[]);
        let token = format!("ghp_{}", "a1B2c3D4e5".repeat(4));
        let answer = |text: &str| json!({"content": [{"type": "content", "content": {"type": "text", "text": text}}]});
        let long = format!(
            "the call failed: curl sent {token}. {}",
            "a line of its output\n".repeat(50_000)
        );
        assert_eq!(
            reason(&answer(&long), &secrets).as_deref(),
            Some("the call failed: curl sent [masked].")
        );
        let crossing = format!("{}{token} and more", "word ".repeat(REASON_HEAD / 5 - 2));
        assert!(crossing.find("ghp_").unwrap() < REASON_HEAD);
        assert!(crossing.find("ghp_").unwrap() + token.len() > REASON_HEAD);
        let head = masked_head(&crossing, &secrets);
        assert!(!head.contains("ghp_") && !head.contains("a1B2"), "{head}");
        assert!(head.starts_with("word word"), "{head}");
    }
    use flottille_core::agent::{Agent, Used};
    use flottille_core::protocol::Event;

    /// #1745, #1754: a month asked of 10,000 tool calls, a tenth refused or failed, beside the
    /// turns of 200 sessions. Each call is followed by its agent's report of it, of a kilobyte,
    /// but for half of those refused or failed: their reason is looked for among the agent's next
    /// 50 reports, and not found. The reasons, the calls and the sessions' titles are read in a
    /// bounded number of store accesses (its time is printed, not asserted: a debug build).
    #[test]
    fn usage_stats_over_a_month_of_10000_calls_answers_within_a_bound() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = crate::daemon::tests::a_daemon(dir.path(), false);
        let session = |n: usize| format!("s{n:03}");
        let began_at = now_ms();
        daemon
            .write(|store| {
                for n in 0..200 {
                    let agent = Agent {
                        title: Some(format!("Session {n}")),
                        ..crate::daemon::tests::an_agent(&session(n))
                    };
                    store.create_agent(&agent, ("agent.created", json!({})))?;
                }
                let output = format!(
                    "refused: the path is outside the workspace. {}",
                    "detail ".repeat(150)
                );
                let calls: Vec<(String, String, Value, bool)> = (0..10_000)
                    .flat_map(|n| {
                        let outcome = match n % 20 {
                            0 => "refused",
                            1 => "failed",
                            _ => "ok",
                        };
                        let agent = session(n % 200);
                        let key = format!("k{n}");
                        let served = json!({"agent": agent, "tool": "fs_read", "call_key": key,
                            "outcome": outcome});
                        let report = json!({"agent": agent, "id": key, "update": true,
                            "status": "completed", "content": [{"type": "content",
                                "content": {"type": "text", "text": output}}]});
                        let reported = outcome == "ok" || (n / 20) % 2 == 1;
                        let mut events =
                            vec![(agent.clone(), "agent.tool_served".to_owned(), served, false)];
                        if reported {
                            events.push((agent, "agent.tool_call".to_owned(), report, false));
                        }
                        events
                    })
                    .collect();
                store.append_agent_events(&calls)?;
                let rows: Vec<TurnUsage> = (0..200)
                    .map(|n| TurnUsage {
                        agent: session(n),
                        session: session(n),
                        project: "app".into(),
                        provider: "claude".into(),
                        role: "lead".into(),
                        started_at: began_at,
                        ended_at: began_at + 1,
                        stop_reason: "end_turn".into(),
                        used: Used {
                            input: Some(100 + n as u64),
                            ..Used::default()
                        },
                        ..TurnUsage::default()
                    })
                    .collect();
                store.record_turn_usage(&rows)?;
                Ok(((), None::<Event>))
            })
            .unwrap();
        let until = now_ms() + 60_000;
        let asked: Asked = serde_json::from_value(
            json!({"since": until - 30 * 24 * 3_600_000, "until": until, "by": "session"}),
        )
        .unwrap();

        let began = std::time::Instant::now();
        let (answer, accesses) =
            crate::tree::tests::store_accesses(&daemon, || stats(&daemon, asked).ok().unwrap());
        let took = began.elapsed();
        println!("usage.stats: {accesses} store accesses, {took:?}");
        let unserved: u64 = answer["calls"]
            .as_array()
            .unwrap()
            .iter()
            .map(|week| week["refused"].as_u64().unwrap() + week["failed"].as_u64().unwrap())
            .sum();
        assert_eq!(unserved, 1_000, "{}", answer["calls"]);
        let reasons: Vec<&Value> = answer["calls"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|week| week["reasons"].as_array().unwrap())
            .collect();
        let count = |reason: Value| -> u64 {
            reasons
                .iter()
                .filter(|said| said["reason"] == reason)
                .map(|said| said["count"].as_u64().unwrap())
                .sum()
        };
        assert_eq!(
            count(json!("refused: the path is outside the workspace.")),
            500
        );
        assert_eq!(count(Value::Null), 500);
        assert_eq!(
            answer["groups"][0]["title"], "Session 199",
            "{}",
            answer["groups"]
        );
        assert!(accesses <= 4, "{accesses} store accesses");
    }
}

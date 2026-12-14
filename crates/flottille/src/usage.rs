//! `usage.stats` (`docs/usage.md`, `docs/protocol.md`): the weighted tokens the agents of this
//! machine used over a period, split by day, model, provider, role, tuning, effort, purpose,
//! account or session, or by two of them, and the tasks they went to, with the cost per merged task and the
//! cost of a review.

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
    Model,
    Provider,
    Role,
    Tuning,
    Effort,
    Purpose,
    Account,
    Session,
}

const BYS: [By; 9] = [
    By::Day,
    By::Model,
    By::Provider,
    By::Role,
    By::Tuning,
    By::Effort,
    By::Purpose,
    By::Account,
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
                        "no split `{name}`: day, model, provider, role, tuning, effort, purpose, \
                         account or session"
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
    // The turns and the models their agents recorded, in one access.
    let (mut rows, models) = daemon.read(|store| {
        Ok((
            store.turn_usage_between(asked.project.as_deref(), since, until)?,
            store.turn_models(ALIASED)?,
        ))
    })?;
    let aliases = resolve_aliases(&models, &mut rows);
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
        }
        let sessions: Vec<String> = then.keys().map(|session| (*session).to_owned()).collect();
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
    };
    Ok(json!({
        "project": asked.project,
        "since": since,
        "until": until,
        "by": asked.by.name(),
        "weights": {"input": INPUT, "cache_write": CACHE_WRITE, "cache_read": CACHE_READ,
            "output": OUTPUT},
        "total": sum(&all),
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
        let Ok(at) = Timestamp::from_millisecond(call.at as i64) else {
            continue;
        };
        let day = at.to_zoned(zone.clone()).date();
        let monday = day
            .checked_sub(jiff::Span::new().days(day.weekday().to_monday_zero_offset()))
            .unwrap_or(day);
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

/// What a split reads beside the rows: the machine's time zone, the tasks' outcomes, the
/// sessions' titles.
struct Read {
    zone: TimeZone,
    outcomes: HashMap<(String, String), Outcome>,
    titles: HashMap<String, Option<String>>,
    /// The aliases whose model is not known, kept apart in a split by model.
    aliases: HashSet<String>,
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
/// by two, its own parts by the second. Sessions come the costliest first, the first
/// [`SESSIONS`] named and the rest summed in one part, its key empty, which says how many it holds.
fn groups(rows: &[&TurnUsage], by: Split, read: &Read) -> Vec<Value> {
    let mut parts: BTreeMap<String, Vec<&TurnUsage>> = BTreeMap::new();
    for row in rows {
        parts
            .entry(key(row, by.0, &read.zone))
            .or_default()
            .push(row);
    }
    let mut parts: Vec<(String, Vec<&TurnUsage>, Option<usize>)> = parts
        .into_iter()
        .map(|(key, rows)| (key, rows, None))
        .collect();
    if by.0 == By::Session {
        let cost = |rows: &[&TurnUsage]| -> f64 {
            rows.iter().map(|row| usage::weighted(&row.used)).sum()
        };
        parts.sort_by(|a, b| cost(&b.1).total_cmp(&cost(&a.1)).then(a.0.cmp(&b.0)));
        if parts.len() > SESSIONS {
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
                None if by.0 == By::Session => {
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
        By::Model => "model",
        By::Provider => "provider",
        By::Role => "role",
        By::Tuning => "tuning",
        By::Effort => "effort",
        By::Purpose => "purpose",
        By::Account => "account",
        By::Session => "session",
    }
}

/// The part of a split a row is in: a day is the machine's own (`docs/usage.md`).
fn key(row: &TurnUsage, by: By, zone: &TimeZone) -> String {
    match by {
        By::Day => Timestamp::from_millisecond(row.started_at as i64)
            .map(|at| at.to_zoned(zone.clone()).date().to_string())
            .unwrap_or_default(),
        By::Model => row.used.model.clone().unwrap_or_default(),
        By::Provider => row.provider.clone(),
        By::Role => row.role.clone(),
        By::Tuning => row.tuning.clone(),
        By::Effort => row.effort.clone().unwrap_or_else(|| UNKNOWN.to_owned()),
        By::Purpose => row.purpose.clone().unwrap_or_else(|| UNKNOWN.to_owned()),
        By::Account => row.account.clone().unwrap_or_else(|| UNKNOWN.to_owned()),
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

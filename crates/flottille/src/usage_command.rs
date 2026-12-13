//! `flottille usage`: the weighted tokens the agents used, the cost per merged task and the cost
//! of a review (`docs/cli.md`, `docs/usage.md`).

use flottille_core::paths::Paths;
use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use serde_json::{Value, json};

use crate::client::Client;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const DAY: u64 = 24 * 3_600_000;

pub fn run(
    paths: &Paths,
    project: Option<String>,
    since: Option<String>,
    by: String,
    json: bool,
) -> Result<()> {
    let now = Timestamp::now();
    let since = since.map(|since| start_of(&since, now)).transpose()?;
    let stats = Client::connect_or_start(paths)?.request(
        "usage.stats",
        json!({"project": project, "since": since, "by": by}),
    )?;
    if json {
        println!("{stats}");
    } else {
        print!("{}", text(&stats));
    }
    Ok(())
}

/// `--since`: a number of days back (`7d`), or a day (`2026-11-01`), from its start on this
/// machine. In milliseconds.
fn start_of(since: &str, now: Timestamp) -> Result<u64> {
    if let Some(days) = since.strip_suffix('d').and_then(|n| n.parse::<u64>().ok()) {
        return Ok((now.as_millisecond() as u64).saturating_sub(days * DAY));
    }
    let day: Date = since.parse().map_err(|_| {
        format!("--since takes a number of days (7d) or a day (2026-11-01), not {since}")
    })?;
    let at = day.to_zoned(TimeZone::system())?.timestamp();
    Ok(at.as_millisecond().max(0) as u64)
}

/// A count of weighted tokens, rounded, its thousands apart.
fn tokens(value: &Value) -> String {
    let rounded = value.as_f64().unwrap_or_default().round() as u64;
    let digits = rounded.to_string();
    let mut out = String::new();
    for (n, digit) in digits.chars().enumerate() {
        if n > 0 && (digits.len() - n).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

fn share(value: &Value) -> String {
    if value["too_short_to_cache"] == true {
        return " (too short to cache)".to_owned();
    }
    match value["cache_read_share"].as_f64() {
        Some(share) => format!(" (cache reads {:.0}%)", share * 100.0),
        None => String::new(),
    }
}

fn text(stats: &Value) -> String {
    let day = |at: &Value| {
        Timestamp::from_millisecond(at.as_i64().unwrap_or_default())
            .map(|at| at.to_zoned(TimeZone::system()).date().to_string())
            .unwrap_or_default()
    };
    let mut out = format!(
        "Usage of {}, {} to {}\n",
        stats["project"]
            .as_str()
            .map_or("every project".to_owned(), |p| format!("project {p}")),
        day(&stats["since"]),
        day(&stats["until"]),
    );
    let total = &stats["total"];
    out.push_str(&format!(
        "Weighted tokens: {}{}\n",
        tokens(&total["weighted"]),
        share(total)
    ));
    let tasks = &stats["tasks"];
    let count = |key: &str| tasks[key].as_u64().unwrap_or_default();
    out.push_str(&format!(
        "Tasks: {} merged, {} failed, {} in progress",
        count("merged"),
        count("failed"),
        count("in_progress")
    ));
    match tasks["cost_per_merged_task"].is_null() {
        true => out.push_str(" · no task merged yet\n"),
        false => out.push_str(&format!(
            " · cost per merged task {}\n",
            tokens(&tasks["cost_per_merged_task"])
        )),
    }
    if count("unknown") > 0 {
        out.push_str(&format!(
            "{} task{} of projects with no forge: no known outcome, left out of the cost per \
             merged task.\n",
            count("unknown"),
            if count("unknown") == 1 { "" } else { "s" }
        ));
    }
    out.push_str(&reviews(&stats["reviews"]));
    let groups = stats["groups"].as_array().map_or(&[][..], Vec::as_slice);
    if !groups.is_empty() {
        let by = stats["by"].as_str().unwrap_or("day");
        out.push_str(&format!("By {}:\n", by.replace(',', ", ")));
        let session = by.starts_with("session");
        for group in groups {
            out.push_str(&format!("  {}\n", part(group, session)));
            for inner in group["split"].as_array().into_iter().flatten() {
                out.push_str(&format!("    {}\n", part(inner, by.ends_with(",session"))));
            }
        }
    }
    out
}

/// One part of a split: its name, its weighted tokens and its share of cache reads. A session is
/// named by its title and its id; the rest of the sessions by how many they are.
fn part(group: &Value, session: bool) -> String {
    let key = group["key"].as_str().unwrap_or_default();
    let name = match (group["others"].as_u64(), group["title"].as_str(), key) {
        (Some(1), _, _) => "1 other session".to_owned(),
        (Some(others), _, _) => format!("{others} other sessions"),
        (None, Some(title), _) if session => format!("{title} ({key})"),
        (None, _, "") => "(none)".to_owned(),
        (None, _, key) => key.to_owned(),
    };
    format!("{name}  {}{}", tokens(&group["weighted"]), share(group))
}

/// The cost of a review, beside the cost of a task: how many, what one cost, its agents and
/// efforts, and its share of a merged task.
fn reviews(reviews: &Value) -> String {
    let count = reviews["count"].as_u64().unwrap_or_default();
    if count == 0 {
        return "Reviews: none\n".to_owned();
    }
    let efforts: Vec<&str> = reviews["efforts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let agents = reviews["agents_per_review"].as_f64().unwrap_or_default();
    let agents = match agents.fract() == 0.0 {
        true => format!("{agents:.0}"),
        false => format!("{agents:.1}"),
    };
    let mut out = format!(
        "Reviews: {count}, {} each ({agents} agent{} each{})",
        tokens(&reviews["per_review"]),
        if agents == "1" { "" } else { "s" },
        match efforts.is_empty() {
            true => String::new(),
            false => format!(", at {}", efforts.join(", ")),
        }
    );
    if let Some(share) = reviews["share_of_task"].as_f64() {
        out.push_str(&format!(" · {:.0}% of a merged task", share * 100.0));
    }
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_usage_is_said_with_its_tasks_and_its_split() {
        let stats = json!({"project": null, "since": 0, "until": 0, "by": "tuning",
            "total": {"weighted": 12345.4, "cache_read_share": 0.4},
            "tasks": {"merged": 2, "failed": 1, "in_progress": 3, "unknown": 1,
                "cost_per_merged_task": 4567.0},
            "groups": [{"key": "", "weighted": 1000.0, "cache_read_share": null},
                {"key": "outline", "weighted": 11345.4, "cache_read_share": 0.5}]});
        let said = text(&stats);
        assert!(said.starts_with("Usage of every project, "), "{said}");
        assert!(
            said.contains("Weighted tokens: 12,345 (cache reads 40%)\n"),
            "{said}"
        );
        assert!(
            said.contains(
                "Tasks: 2 merged, 1 failed, 3 in progress · cost per merged task 4,567\n"
            ),
            "{said}"
        );
        assert!(said.contains("1 task of projects with no forge"), "{said}");
        assert!(
            said.contains("By tuning:\n  (none)  1,000\n  outline  11,345 (cache reads 50%)\n"),
            "{said}"
        );
    }

    #[test]
    fn a_model_whose_prompts_are_too_short_to_cache_is_said_so() {
        let stats = json!({"project": null, "since": 0, "until": 0, "by": "model",
            "total": {"weighted": 1100.0, "cache_read_share": 0.09},
            "tasks": {"merged": 0, "failed": 0, "in_progress": 0, "unknown": 0},
            "groups": [{"key": "fable", "weighted": 600.0, "cache_read_share": 0.17,
                    "too_short_to_cache": false},
                {"key": "haiku", "weighted": 500.0, "cache_read_share": 0.0,
                    "too_short_to_cache": true}]});
        let said = text(&stats);
        assert!(
            said.contains("  fable  600 (cache reads 17%)\n  haiku  500 (too short to cache)\n"),
            "{said}"
        );
    }

    #[test]
    fn usage_by_purpose_and_effort_is_said_as_a_table_with_the_cost_of_a_review() {
        let stats = json!({"project": null, "since": 0, "until": 0, "by": "purpose,effort",
            "total": {"weighted": 1600.0, "cache_read_share": null},
            "tasks": {"merged": 1, "failed": 0, "in_progress": 0, "unknown": 0,
                "cost_per_merged_task": 1200.0},
            "reviews": {"count": 2, "weighted": 600.0, "per_review": 300.0, "agents": 4,
                "agents_per_review": 2.0, "efforts": ["high", "xhigh"], "share_of_task": 0.25},
            "groups": [
                {"key": "review", "weighted": 600.0, "cache_read_share": null, "split": [
                    {"key": "high", "weighted": 200.0, "cache_read_share": null},
                    {"key": "xhigh", "weighted": 400.0, "cache_read_share": null}]},
                {"key": "unknown", "weighted": 1000.0, "cache_read_share": null, "split": [
                    {"key": "", "weighted": 1000.0, "cache_read_share": null}]}]});
        let said = text(&stats);
        assert!(
            said.contains(
                "Reviews: 2, 300 each (2 agents each, at high, xhigh) · 25% of a merged task\n"
            ),
            "{said}"
        );
        assert!(
            said.contains(
                "By purpose, effort:\n  review  600\n    high  200\n    xhigh  400\n  \
                 unknown  1,000\n    (none)  1,000\n"
            ),
            "{said}"
        );
    }

    #[test]
    fn usage_by_session_is_said_by_title_and_the_rest_in_one_line() {
        let stats = json!({"project": null, "since": 0, "until": 0, "by": "session",
            "total": {"weighted": 1000.0, "cache_read_share": null},
            "tasks": {"merged": 0, "failed": 0, "in_progress": 0, "unknown": 0,
                "cost_per_merged_task": null},
            "reviews": {"count": 0, "per_review": null},
            "groups": [
                {"key": "s2", "title": "Search", "weighted": 900.0, "cache_read_share": null},
                {"key": "", "others": 3, "weighted": 100.0, "cache_read_share": null}]});
        let said = text(&stats);
        assert!(
            said.contains("By session:\n  Search (s2)  900\n  3 other sessions  100\n"),
            "{said}"
        );
        assert!(said.contains("Reviews: none\n"), "{said}");
    }

    #[test]
    fn since_takes_days_or_a_day() {
        let now = Timestamp::from_millisecond(10 * DAY as i64).unwrap();
        assert_eq!(start_of("7d", now).unwrap(), 3 * DAY);
        assert!(start_of("2026-11-01", now).is_ok());
        assert!(start_of("soon", now).is_err());
    }
}

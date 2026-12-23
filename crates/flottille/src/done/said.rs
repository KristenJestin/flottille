//! What was done, in words (`docs/done.md`): Markdown, the same for an agent, the command line and
//! the window's Copy. The totals first, then what could not be read, then the lines.

use serde_json::Value;

use super::people::{People, Who};
use super::{Group, Kind, Line, NotRead, Period};
use crate::tickets::worklogs::span;

/// What the answer is of.
pub(super) struct Of<'a> {
    pub period: &'a Period,
    pub project: Option<&'a str>,
    pub bot: Option<&'a str>,
    /// The person it is kept to.
    pub person: Option<String>,
    /// What is said when there is no line.
    pub nothing: Option<&'a str>,
    /// More than one project is read: each line says its own.
    pub several: bool,
    /// The groups are tickets, not days: each line says its own day.
    pub by_ticket: bool,
    /// How long ago the forges and the trackers were read, in milliseconds.
    pub age: u64,
    pub people: &'a People,
}

/// `1 commit`, `3 commits`.
fn counted(count: u64, one: &str, many: &str) -> String {
    match count {
        1 => format!("1 {one}"),
        n => format!("{n} {many}"),
    }
}

/// How old what is said is, once it is a minute: `read 3 minutes ago`.
fn age_said(age: u64) -> Option<String> {
    let minutes = age / 60_000;
    (minutes > 0).then(|| format!("read {} ago", counted(minutes, "minute", "minutes")))
}

/// The totals as one sentence, those of nothing left out.
pub(super) fn totals_said(totals: &Value) -> String {
    let count = |key: &str| totals[key].as_u64().unwrap_or(0);
    let mut said: Vec<String> = [
        ("pulls", "pull request merged", "pull requests merged"),
        ("tickets_closed", "ticket closed", "tickets closed"),
        ("tickets_moved", "ticket moved", "tickets moved"),
        (
            "commits",
            "commit with no pull request",
            "commits with no pull request",
        ),
        ("sessions", "session reported", "sessions reported"),
        ("tasks", "bot's task done", "bots' tasks done"),
        ("decisions", "decision noted", "decisions noted"),
    ]
    .into_iter()
    .filter(|(key, ..)| count(key) > 0)
    .map(|(key, one, many)| counted(count(key), one, many))
    .collect();
    if count("seconds") > 0 {
        said.push(format!("{} logged", span(count("seconds"))));
    }
    match said.is_empty() {
        true => "nothing".to_owned(),
        false => said.join(", "),
    }
}

/// A text as Markdown that reads as it is written: its marks escaped, on one line.
fn escaped(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut said = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(
            c,
            '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '~' | '|'
        ) {
            said.push('\\');
        }
        said.push(c);
    }
    said
}

/// A text, escaped, that leads to `url` when there is one a link can hold.
fn linked(text: &str, url: Option<&str>) -> String {
    match url {
        Some(url) if !url.contains([' ', ')', '(', '<', '>']) => {
            format!("[{}]({url})", escaped(text))
        }
        _ => escaped(text),
    }
}

/// What a kind of line is called.
fn kind_said(kind: Kind) -> &'static str {
    match kind {
        Kind::Pull => "Pull request merged",
        Kind::TicketClosed => "Ticket closed",
        Kind::TicketMoved => "Ticket moved",
        Kind::Time => "Time logged",
        Kind::Commit => "Commit",
        Kind::Session => "Session reported",
        Kind::Task => "Task done",
        Kind::Decision => "Decision",
        Kind::Unknown => "Done",
    }
}

/// One line: its date when its group is no day, what it is, who, its ticket.
fn line_said(line: &Line, of: &Of<'_>) -> String {
    let by_ticket = of.by_ticket;
    let date = match by_ticket {
        true => format!("{} · ", of.period.day_of(line.at)),
        false => String::new(),
    };
    // A ticket's own line says its key with its title.
    let own_ticket = matches!(
        line.kind,
        Kind::TicketClosed | Kind::TicketMoved | Kind::Time
    );
    let what = match (&line.ticket, own_ticket) {
        (Some(ticket), true) => format!("{ticket} {}", line.what),
        _ => line.what.clone(),
    };
    let mut said = format!(
        "- {date}{}: {}",
        kind_said(line.kind),
        linked(&what, line.url.as_deref())
    );
    let mut parts: Vec<String> = Vec::new();
    if let Some(seconds) = line.seconds {
        parts.push(span(seconds));
    }
    let name = |who: &Option<Who>| Some(of.people.person(who.as_ref()?)?.said());
    let author = name(&line.who);
    match (&author, line.kind) {
        (Some(who), _) => parts.push(who.clone()),
        (None, Kind::Pull | Kind::TicketClosed | Kind::TicketMoved | Kind::Time) => {
            parts.push("by someone not named".to_owned());
        }
        _ => {}
    }
    if let Some(by) = name(&line.by).filter(|by| author.as_ref() != Some(by)) {
        parts.push(format!("merged by {by}"));
    }
    if !own_ticket
        && !by_ticket
        && let Some(ticket) = &line.ticket
    {
        parts.push(ticket.clone());
    }
    if of.several && !line.project.is_empty() {
        parts.push(line.project.clone());
    }
    if let Some(repository) = line.repository.as_deref().filter(|path| *path != ".") {
        parts.push(repository.to_owned());
    }
    if let Some(machine) = &line.machine {
        parts.push(format!("on {machine}"));
    }
    if !parts.is_empty() {
        said.push_str(&format!(" ({})", escaped(&parts.join(", "))));
    }
    if let Some(detail) = &line.detail {
        said.push_str(&format!(" — {}", escaped(detail)));
    }
    said
}

/// The whole answer.
pub(super) fn markdown(
    of: &Of<'_>,
    totals: &Value,
    groups: &[Group<'_>],
    not_read: &[NotRead],
    apart: &[String],
) -> String {
    let period = of.period;
    let whose = match (of.project, of.bot) {
        (Some(project), _) => format!("Project {project}"),
        (None, Some(bot)) => format!("The projects of {bot}"),
        (None, None) => "Every project".to_owned(),
    };
    let who = of.person.clone().unwrap_or_else(|| "everyone".to_owned());
    let mut text = format!(
        "# What was done, {} to {}\n\n{} · {} · the days in {}{}\n\n",
        period.from,
        period.to,
        escaped(&whose),
        escaped(&who),
        period.zone_name,
        age_said(of.age).map_or_else(String::new, |age| format!(" · {age}")),
    );
    match of.nothing {
        Some(nothing) => text.push_str(&format!("{}\n", escaped(nothing))),
        None => text.push_str(&format!("**Totals:** {}.\n", totals_said(totals))),
    }
    if !not_read.is_empty() {
        text.push_str("\n**Not read:**\n\n");
        for gone in not_read {
            let mut of_what: Vec<&str> = vec![&gone.source];
            of_what.extend(gone.project.as_deref().filter(|_| of.several));
            of_what.extend(gone.machine.as_deref());
            text.push_str(&format!(
                "- {}: {}\n",
                escaped(&of_what.join(", ")),
                escaped(&gone.why)
            ));
        }
    }
    if !apart.is_empty() {
        text.push_str(&format!(
            "\n**Maybe the same person** (nothing says so: no e-mail nor login in common): {}.\n",
            escaped(&apart.join(", "))
        ));
    }
    for group in groups {
        text.push_str(&format!(
            "\n## {}\n\n",
            linked(&group.name, group.url.as_deref())
        ));
        for line in &group.lines {
            text.push_str(&line_said(line, of));
            text.push('\n');
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_kept_says_its_age() {
        assert_eq!(age_said(59_000), None);
        assert_eq!(age_said(61_000).as_deref(), Some("read 1 minute ago"));
        assert_eq!(age_said(200_000).as_deref(), Some("read 3 minutes ago"));
    }
    use serde_json::json;

    #[test]
    fn the_totals_say_what_there_is_alone() {
        assert_eq!(
            totals_said(&json!({"pulls": 1, "commits": 2, "seconds": 5400})),
            "1 pull request merged, 2 commits with no pull request, 1h30 logged"
        );
        assert_eq!(totals_said(&json!({"pulls": 0})), "nothing");
    }

    #[test]
    fn a_title_never_breaks_its_link() {
        assert_eq!(
            linked("Fix [web]\nlogin", Some("https://example.com/1")),
            "[Fix \\[web\\] login](https://example.com/1)"
        );
        assert_eq!(linked("Fix", Some("https://example.com/a)b")), "Fix");
        assert_eq!(escaped("a_b *c* <d> `e`"), "a\\_b \\*c\\* \\<d\\> \\`e\\`");
    }
}

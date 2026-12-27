//! What Flottille itself holds of a period (`docs/done.md`, "Where each line comes from"): the
//! sessions that reported, the bots' tasks done with their proof, the decisions noted, and the
//! moves of tickets it saw. Each is the user's: they or their agents did it.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use flottille_core::bot::{BotTask, Scope, TaskState};
use flottille_core::memory::{Entry, Filter, PAGE_MAX};
use flottille_core::protocol::Event;
use flottille_core::store::Store;
use serde_json::Value;

use super::people::Who;
use super::{Bots, Kind, Line, Read};
use crate::daemon::Daemon;
use crate::forge::masked;

/// How much of a report or of a decision a line says.
const DETAIL_CHARS: usize = 300;
/// How the id of a line Flottille saw starts: it stands in for its tracker, and goes once the
/// tracker is read.
pub(super) const SEEN: &str = "seen:";
/// How many events one read of the store takes.
const EVENTS: usize = 500;

/// The first words of a text, as one line: the words of its Markdown, without its marks.
fn opening(text: &str) -> Option<String> {
    let line = flottille_core::notification::preview(text);
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut said: String = line.chars().take(DETAIL_CHARS).collect();
    if said.len() < line.len() {
        said.push('…');
    }
    (!said.is_empty()).then(|| masked(&said))
}

/// The events of `names` from `from` on and before `to`, oldest first, read a page at a time.
fn events(
    store: &Store,
    names: &[&str],
    (from, to): (u64, u64),
    mut each: impl FnMut(Event),
) -> flottille_core::Result<()> {
    let Some(first) = store.first_event_since(names, from)? else {
        return Ok(());
    };
    let mut after = first.saturating_sub(1);
    loop {
        let page = store.events_named_page(names, after, EVENTS)?;
        let more = page.len() == EVENTS;
        for event in page {
            if event.at >= to {
                return Ok(());
            }
            after = event.seq;
            each(event);
        }
        if !more {
            return Ok(());
        }
    }
}

/// What this machine holds of the period, for the projects named and the bots asked.
pub(super) fn read(
    daemon: &Daemon,
    projects: &BTreeSet<&str>,
    bounds: (u64, u64),
    bots: Bots<'_>,
) -> flottille_core::Result<Read> {
    let machine = crate::across::own_name(daemon).unwrap_or_default();
    // Where the sessions of other machines work: a task may be served by them alone.
    let elsewhere: HashMap<String, String> = crate::across::sessions_elsewhere(daemon, None)
        .into_iter()
        .map(|away| (away.session.id, away.session.project))
        .collect();
    let mut read = Read {
        people: vec![Who::user()],
        ..Read::default()
    };
    daemon.read(|store| {
        sessions(store, projects, bounds, &mut read)?;
        tasks(
            store,
            projects,
            bounds,
            bots,
            (&machine, &elsewhere),
            &mut read,
        )?;
        decisions(store, projects, bounds, bots, &machine, &mut read)
    })?;
    Ok(read)
}

/// The sessions of the projects that reported, each once with its last report of the period.
fn sessions(
    store: &Store,
    projects: &BTreeSet<&str>,
    bounds: (u64, u64),
    read: &mut Read,
) -> flottille_core::Result<()> {
    let mut last: BTreeMap<String, (u64, String)> = BTreeMap::new();
    events(store, &["agent.reported"], bounds, |event| {
        if let Some(agent) = event.data["agent"].as_str()
            && !crate::late_words::overtaken(store, &event)
        {
            let text = event.data["text"].as_str().unwrap_or_default().to_owned();
            last.insert(agent.to_owned(), (event.at, text));
        }
    })?;
    for (id, (at, text)) in last {
        // A child's report is its parent's, and a caller of another machine is no session here.
        let Some(agent) = store.agent(&id)?.filter(|agent| {
            agent.parent.is_none()
                && !crate::across::is_stand_in(&agent.id)
                && projects.contains(agent.project.as_str())
        }) else {
            continue;
        };
        let linked = match &agent.workspace {
            Some(name) => store
                .workspace(&agent.project, name)?
                .and_then(|workspace| workspace.ticket),
            None => None,
        };
        let held = || -> flottille_core::Result<Option<String>> {
            let (held, _) = store.agent_subject(&id)?;
            Ok(held["ticket"]["key"].as_str().map(str::to_owned))
        };
        let ticket = match linked {
            Some(ticket) => Some(ticket),
            None => held()?,
        };
        let title = agent
            .title
            .as_deref()
            .or(agent.brief.as_deref())
            .and_then(|title| opening(title.lines().next().unwrap_or_default()));
        read.lines.push(Line {
            id: format!("session:{id}"),
            kind: Kind::Session,
            at,
            who: Some(Who::user()),
            what: title.unwrap_or_else(|| format!("Session {id}")),
            detail: opening(&text),
            ticket,
            project: agent.project,
            agent: Some(id),
            ..Line::default()
        });
    }
    Ok(())
}

/// The tasks the bots asked for have done, each with its proof.
fn tasks(
    store: &Store,
    projects: &BTreeSet<&str>,
    (from, to): (u64, u64),
    bots: Bots<'_>,
    (machine, elsewhere): (&str, &HashMap<String, String>),
    read: &mut Read,
) -> flottille_core::Result<()> {
    let asked = match bots {
        Bots::No => return Ok(()),
        Bots::One { bot, .. } => vec![bot.clone()],
        Bots::Any { .. } => store.bots()?,
    };
    // One bot's own are all told, whatever their project, unless one project is asked.
    let every = matches!(
        bots,
        Bots::Any { all: true } | Bots::One { named: false, .. }
    );
    let mut unplaced = 0;
    for bot in asked {
        let done = store
            .bot_tasks(&bot.id)?
            .into_iter()
            .filter(|task| task.state == TaskState::Done && (from..to).contains(&task.updated_at));
        for task in done {
            let of = projects_of(store, &task, &bot.scope, elsewhere)?;
            let project = of.iter().find(|name| projects.contains(name.as_str()));
            if project.is_none() && !every {
                unplaced += usize::from(of.is_empty());
                continue;
            }
            read.lines.push(Line {
                id: format!("task:{machine}:{}", task.id),
                kind: Kind::Task,
                at: task.updated_at,
                who: Some(Who::user()),
                what: masked(&task.title),
                detail: Some(format!("by {}", masked(&bot.name))),
                ticket: task.tickets.first().and_then(|ticket| ticket_of(ticket)),
                url: task.proof.clone(),
                project: project.or(of.first()).cloned().unwrap_or_default(),
                agent: Some(bot.id.clone()),
                ..Line::default()
            });
        }
    }
    if unplaced > 0 {
        read.notes.push(format!(
            "{unplaced} of the bots' tasks done name no session of a project: they are left out"
        ));
    }
    Ok(())
}

/// The projects a task is known to be of: those of the sessions attached to it, else the only one
/// of its bot's scope.
fn projects_of(
    store: &Store,
    task: &BotTask,
    scope: &Scope,
    elsewhere: &HashMap<String, String>,
) -> flottille_core::Result<Vec<String>> {
    let mut projects = Vec::new();
    for session in &task.sessions {
        let project = match store.agent(session)? {
            Some(agent) => Some(agent.project),
            None => elsewhere.get(session).cloned(),
        };
        projects.extend(project.filter(|project| !project.is_empty()));
    }
    if projects.is_empty()
        && let Scope::Projects(scope) = scope
        && let [one] = scope.as_slice()
    {
        projects.push(one.clone());
    }
    Ok(projects)
}

/// A ticket as a bot linked it, a key or a link, by its key.
fn ticket_of(said: &str) -> Option<String> {
    let last = said.trim_end_matches('/').rsplit('/').next()?;
    flottille_core::ticket::Key::parse(last)
        .ok()
        .map(|key| key.text())
}

/// The decisions the memory holds of the period: the projects', and with every project asked the
/// global ones and the bots' own; for one bot, its own beside its projects'.
fn decisions(
    store: &Store,
    projects: &BTreeSet<&str>,
    (from, to): (u64, u64),
    bots: Bots<'_>,
    machine: &str,
    read: &mut Read,
) -> flottille_core::Result<()> {
    let filter = |scope: &str| Filter {
        scope: Some(scope.to_owned()),
        kind: Some("decision".into()),
        since: Some(from),
        until: Some(to),
        all_states: true,
        limit: PAGE_MAX,
        ..Filter::default()
    };
    let mut filters = Vec::new();
    if !projects.is_empty() {
        filters.push(Filter {
            projects: projects.iter().map(|name| (*name).to_owned()).collect(),
            ..filter("project")
        });
    }
    let own = match bots {
        // A decision of its own is of no project.
        Bots::One { bot, named: false } => vec![bot.id.clone()],
        Bots::Any { all: true } => {
            filters.push(filter("global"));
            store.bots()?.into_iter().map(|bot| bot.id).collect()
        }
        Bots::Any { all: false } | Bots::One { named: true, .. } | Bots::No => Vec::new(),
    };
    filters.extend(own.into_iter().map(|bot| Filter {
        bot: Some(bot),
        ..filter("bot")
    }));
    for mut filter in filters {
        loop {
            let (entries, next) = store.memory_entries(&filter)?;
            read.lines
                .extend(entries.into_iter().map(|entry| decision(entry, machine)));
            match next {
                Some(next) => filter.cursor = Some(next),
                None => break,
            }
        }
    }
    Ok(())
}

fn decision(entry: Entry, machine: &str) -> Line {
    let ticket = entry
        .sources
        .iter()
        .find(|source| source.kind == "ticket")
        .and_then(|source| ticket_of(&source.value));
    Line {
        // A global entry is the same on every machine; another's number is its machine's own.
        id: match entry.global() {
            true => format!("decision:{}", entry.id),
            false => format!("decision:{machine}:{}", entry.id),
        },
        kind: Kind::Decision,
        at: entry.at,
        who: Some(Who::user()),
        what: masked(&entry.title),
        // Why it was taken: a decision always says it, its body often nothing.
        detail: entry.fields["why"]
            .as_str()
            .and_then(opening)
            .or_else(|| opening(&entry.body)),
        ticket,
        agent: entry.bot,
        project: entry.project.unwrap_or_default(),
        ..Line::default()
    }
}

/// The moves and the closings of the projects' tickets Flottille saw as they came, dated when it saw
/// them, by project: what a tracker does not list. Read once for them all.
pub(super) fn seen_moves(
    daemon: &Daemon,
    projects: &BTreeSet<String>,
    bounds: (u64, u64),
) -> flottille_core::Result<HashMap<String, Vec<Line>>> {
    let mut lines: HashMap<String, Vec<Line>> = HashMap::new();
    daemon.read(|store| {
        events(store, &["item.changed", "item.closed"], bounds, |event| {
            let data = &event.data;
            if let Some(project) = data["project"].as_str()
                && data["kind"] == "ticket"
                && projects.contains(project)
                && let Some(line) = seen_move(&event)
            {
                lines.entry(project.to_owned()).or_default().push(line);
            }
        })
    })?;
    lines.values_mut().for_each(|lines| numbered(lines));
    Ok(lines)
}

/// The same change of one ticket made twice in a day is two: the second says so in its id, on every
/// machine that saw both.
fn numbered(lines: &mut [Line]) {
    lines.sort_by_key(|line| line.at);
    let mut times: HashMap<String, usize> = HashMap::new();
    for line in lines {
        let times = times.entry(line.id.clone()).or_default();
        *times += 1;
        if *times > 1 {
            line.id.push_str(&format!(":{times}"));
        }
    }
}

/// The move an event of a ticket says, if it says one.
fn seen_move(event: &Event) -> Option<Line> {
    let data = &event.data;
    let (kind, detail, actor) = if event.name == "item.closed" {
        (Kind::TicketClosed, None, &data["actor"])
    } else {
        // A closing changes the status too: it is said once, by its own event.
        if data["state"] == "closed" {
            return None;
        }
        let change = ["status", "state"]
            .into_iter()
            .map(|key| &data["changes"][key])
            .find(|change| change.is_object())?;
        let text = |key: &str| change[key].as_str().unwrap_or_default().to_owned();
        let said = format!("{} → {}", text("from"), text("to"));
        (Kind::TicketMoved, Some(said), &change["actor"])
    };
    let key = data["key"].as_str()?;
    let ticket = match key.bytes().all(|b| b.is_ascii_digit()) {
        true => format!("#{key}"),
        false => key.to_owned(),
    };
    Some(Line {
        // Two machines see it a few minutes apart: the same change of the same day is one.
        id: format!(
            "{SEEN}{ticket}:{}:{}",
            detail.as_deref().unwrap_or("closed"),
            event.at / (24 * 3_600_000)
        ),
        kind,
        at: event.at,
        who: actor_who(actor, data["source"].as_str().unwrap_or_default()),
        what: data["title"].as_str().unwrap_or_default().to_owned(),
        detail,
        ticket: Some(ticket),
        url: data["url"].as_str().map(str::to_owned),
        ..Line::default()
    })
}

/// Who an event's `actor` says made the change; an agent works for the user.
fn actor_who(actor: &Value, source: &str) -> Option<Who> {
    if actor["agent"].is_string() {
        return Some(Who::user());
    }
    let name = actor["name"].as_str().filter(|name| !name.is_empty())?;
    let you = actor["you"] == true;
    Some(match source {
        "github" => Who {
            source: "GitHub".into(),
            logins: vec![name.to_owned()],
            you,
            ..Who::default()
        },
        _ => Who {
            name: name.to_owned(),
            source: if source == "jira" {
                "Jira"
            } else {
                "Bitbucket"
            }
            .into(),
            you,
            ..Who::default()
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn event(name: &str, data: Value) -> Event {
        Event {
            seq: 1,
            at: 86_400_000,
            name: name.into(),
            data,
        }
    }

    #[test]
    fn a_move_seen_says_from_what_to_what_and_a_closing_is_said_once() {
        let moved = event(
            "item.changed",
            json!({"project": "app", "source": "jira", "key": "ABC-1", "state": "open",
                "title": "Login", "changes": {"status": {"from": "To Do", "to": "In Review"}}}),
        );
        let line = seen_move(&moved).unwrap();
        assert_eq!(line.detail.as_deref(), Some("To Do → In Review"));
        assert_eq!(line.ticket.as_deref(), Some("ABC-1"));
        assert!(line.who.is_none(), "Jira's rounds name no one");

        let mut with_closing = moved.clone();
        with_closing.data["state"] = json!("closed");
        assert!(seen_move(&with_closing).is_none());
        let closed = event(
            "item.closed",
            json!({"project": "app", "source": "github", "key": "7", "state": "closed",
                "actor": {"name": "maya", "bot": false, "you": false}}),
        );
        let line = seen_move(&closed).unwrap();
        assert_eq!(line.ticket.as_deref(), Some("#7"));
        assert_eq!(line.who.unwrap().logins, ["maya"]);
    }

    #[test]
    fn two_reopenings_of_a_day_are_two() {
        let reopened = |at: u64| {
            let mut event = event(
                "item.changed",
                json!({"project": "app", "source": "github", "key": "7", "state": "open",
                    "changes": {"state": {"from": "closed", "to": "open"}}}),
            );
            event.at += at;
            seen_move(&event).unwrap()
        };
        let ids = |minutes: u64| {
            let mut lines = vec![reopened(7_200_000 + minutes), reopened(minutes)];
            numbered(&mut lines);
            lines.into_iter().map(|line| line.id).collect::<Vec<_>>()
        };
        let here = ids(0);
        assert_ne!(here[0], here[1]);
        assert_eq!(
            here,
            ids(180_000),
            "another machine saw them a little later"
        );
    }

    #[test]
    fn a_report_is_quoted_in_plain_words() {
        assert_eq!(
            opening("## Done\n\n- **The export** is in `main`\n").as_deref(),
            Some("Done The export is in main")
        );
    }

    #[test]
    fn a_task_s_ticket_is_its_key_whether_it_was_linked_by_a_key_or_a_page() {
        assert_eq!(ticket_of("abc-12").as_deref(), Some("ABC-12"));
        assert_eq!(
            ticket_of("https://github.com/acme/app/issues/12").as_deref(),
            Some("#12")
        );
        assert_eq!(ticket_of("later"), None);
    }
}

//! `items.comment`: the user's own comment on a ticket or a pull request of a project, a document
//! they send there (`docs/documents.md`, "Out of its page"). Their confirmation is the leave: no
//! gate, no request that waits, and no tool of an agent leads here. Without `post`, it answers the
//! exact text that would go, masked, and what stops it; with it, that text and no other is posted,
//! by the very writes the agents' `tickets` and `forge` make. One cut off is never posted again: it
//! is said that it may be there.

use std::sync::Arc;

use flottille_core::declared::{self, ProjectTracker, RepositoryForge};
use flottille_core::item::Filter;
use flottille_core::project::Project;
use flottille_core::secrets;
use flottille_protocol::words::thousands;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::cut_writes::Undone;
use crate::daemon::Daemon;
use crate::forge;
use crate::place::Place;
use crate::projects::{self, Failure};
use crate::tickets;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    project: String,
    /// `ticket` or `pull`.
    kind: String,
    /// `12`, `#12`, `ABC-1`.
    id: String,
    /// A pull request's repository, by its path in the project.
    #[serde(default)]
    repository: Option<String>,
    text: String,
    #[serde(default)]
    post: bool,
}

/// Where the comment goes.
enum To {
    Ticket(flottille_core::ticket::Key),
    Pull { repository: String, number: u64 },
}

/// The forge or the tracker that takes the comment.
#[derive(Clone, Copy, PartialEq)]
enum Service {
    GitHub,
    Bitbucket,
    Jira,
}

impl Service {
    fn name(self) -> &'static str {
        match self {
            Service::GitHub => "GitHub",
            Service::Bitbucket => "Bitbucket",
            Service::Jira => "Jira",
        }
    }

    /// The most characters it takes in a comment: GitHub's own refusal says 65,536, Bitbucket's
    /// "less than 32768", and Jira's field holds 32,767.
    fn holds(self) -> usize {
        match self {
            Service::GitHub => 65_536,
            Service::Bitbucket | Service::Jira => 32_767,
        }
    }
}

pub async fn call(daemon: Arc<Daemon>, params: Value) -> Result<Value, Failure> {
    let asked: Asked = serde_json::from_value(params)?;
    let project = projects::load_project(&daemon, &asked.project)?;
    let (to, service) = to(&project, &asked).map_err(Failure::refused)?;
    let text = as_sent(&project, &asked.text, service).await?;
    let problem = problem(&daemon, &project, &to, service, &text);
    if asked.post {
        if let Some(why) = problem {
            return Err(Failure::refused(format!("nothing was sent: {why}")));
        }
        if text != asked.text {
            return Err(Failure::refused(
                "nothing was sent: this is not the text that would go, which is asked for first, \
                 without `post`",
            ));
        }
        post(&daemon, &project, &to, &text).await?;
    }
    let (kind, repository, key) = match &to {
        To::Ticket(key) => {
            let (repository, item) = tickets::item_of(&project, key).unwrap_or_default();
            ("ticket", repository, item)
        }
        To::Pull { repository, number } => ("pull", repository.clone(), number.to_string()),
    };
    // What the rounds know of it, when they saw it.
    let filter = Filter {
        kind: Some(kind.into()),
        ..Filter::default()
    };
    let known = daemon.read(|store| store.items(&project.name, &filter))?;
    let known = (known.into_iter()).find(|item| item.key == key && item.repository == repository);
    let known = known.map(|item| (item.title, item.url));
    Ok(json!({
        "project": project.name,
        "kind": kind,
        "id": key,
        "repository": Some(repository).filter(|path| !path.is_empty()),
        "reference": reference(&to),
        "title": known.as_ref().map(|(title, _)| title),
        "url": known.as_ref().and_then(|(_, url)| url.clone()),
        "service": service.name(),
        "text": text,
        "length": text.chars().count(),
        "limit": service.holds(),
        "problem": problem.filter(|_| !asked.post),
        "posted": asked.post,
    }))
}

fn reference(to: &To) -> String {
    match to {
        To::Ticket(key) => key.text(),
        To::Pull { number, .. } => format!("#{number}"),
    }
}

/// Where it goes, by what the project declares, or why nowhere.
fn to(project: &Project, asked: &Asked) -> Result<(To, Service), String> {
    match asked.kind.as_str() {
        "ticket" => {
            let key = tickets::accepted(project, &asked.id)?;
            let service = match &project.tracker {
                Some(ProjectTracker::Jira { .. }) => Service::Jira,
                _ => Service::GitHub,
            };
            Ok((To::Ticket(key), service))
        }
        "pull" => {
            let number = asked.id.trim().trim_start_matches('#').parse::<u64>();
            let number = number.ok().filter(|number| *number > 0);
            let number =
                number.ok_or_else(|| format!("{} is not a pull request's number", asked.id))?;
            let with_forge: Vec<(&str, &RepositoryForge)> = project
                .repositories
                .iter()
                .filter_map(|one| Some((one.path.as_str(), one.forge.as_ref()?)))
                .collect();
            let names = || {
                let names: Vec<&str> = with_forge.iter().map(|(path, _)| *path).collect();
                names.join(", ")
            };
            let (path, declared) = match (&asked.repository, with_forge.as_slice()) {
                (_, []) => return Err(format!("{}: {}", project.name, declared::NO_FORGE)),
                (None, [one]) => *one,
                (None, _) => {
                    return Err(format!(
                        "{} has several repositories: name that of the pull request, one of {}",
                        project.name,
                        names()
                    ));
                }
                (Some(asked), all) => {
                    *all.iter().find(|(path, _)| path == asked).ok_or_else(|| {
                        format!(
                            "{asked} is no repository of {} with a forge: it has {}",
                            project.name,
                            names()
                        )
                    })?
                }
            };
            let service = match forge::Forge::from(declared) {
                forge::Forge::GitHub { .. } => Service::GitHub,
                forge::Forge::Bitbucket { .. } => Service::Bitbucket,
            };
            let repository = path.to_owned();
            Ok((To::Pull { repository, number }, service))
        }
        kind => Err(format!("items have no kind {kind:?}: pull or ticket")),
    }
}

/// `text` as it goes: masked of the daemon's secrets and of the project's, and in the Markdown its
/// forge reads. What goes already is unchanged.
async fn as_sent(project: &Project, text: &str, service: Service) -> Result<String, Failure> {
    let place = Place::main(project, project.folder.clone());
    let values = place.secrets_there().await.map_err(|why| {
        Failure::new(
            "unavailable",
            format!(
                "nothing was sent: the secrets of {} cannot be read, which are masked in what \
                 leaves: {why}",
                project.name
            ),
        )
    })?;
    let env = std::env::vars_os().collect();
    let masked = secrets::mask_also(text.trim_start_matches('\n').trim_end(), &env, &values);
    Ok(match service {
        Service::Bitbucket => forge::for_bitbucket(&masked),
        _ => masked,
    })
}

/// Why it cannot go, in a sentence, before anyone confirms it.
fn problem(
    daemon: &Daemon,
    project: &Project,
    to: &To,
    service: Service,
    text: &str,
) -> Option<String> {
    if text.is_empty() {
        return Some("there is no text to send".into());
    }
    let (length, holds) = (text.chars().count(), service.holds());
    if length > holds {
        return Some(format!(
            "the text is {} characters long, and a comment on {} holds {} at most",
            thousands(length as u64),
            service.name(),
            thousands(holds as u64)
        ));
    }
    match to {
        To::Ticket(key) => tickets::uncommentable(daemon, project, key, text),
        To::Pull { .. } => None,
    }
}

async fn post(daemon: &Arc<Daemon>, project: &Project, to: &To, text: &str) -> Result<(), Failure> {
    let posted = match to {
        To::Ticket(key) => tickets::post_comment(daemon, project, key, text).await,
        To::Pull { repository, number } => {
            forge::post_comment(daemon, project, (repository, *number), text).await
        }
    };
    posted.map_err(|why| {
        let unknown = matches!(why, Undone::Unknown(_));
        let failure = Failure::new("unavailable", why.text());
        match unknown {
            true => failure.with_data(json!({"unknown": true})),
            // It was refused: said as such, so that no client takes it for a lost answer.
            false => Failure::refused(format!("nothing was sent: {}", failure.message)),
        }
    })
}

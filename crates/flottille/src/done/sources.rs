//! What the forge, the tracker and git say of a project's period (`docs/done.md`, "Where each line
//! comes from"), each source by its key, so that one that cannot be read here is asked of another
//! machine and said when none can.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use flottille_core::declared::ProjectTracker;
use flottille_core::project::{Project, Repository};

use super::people::Who;
use super::{Kind, Line, Memo, NotRead, Part, Read, at_once, one};
use crate::daemon::Daemon;
use crate::forge::merged::{self, Merged};
use crate::forge::{self, Checkout, Forge, masked};
use crate::git::{self, Class};

/// How many commits of one repository a period reads.
const MOST_COMMITS: usize = 2000;
/// How many commits the forge is asked about, and how many e-mails it is asked the login of.
const MOST_ASKED: usize = 200;
const MOST_EMAILS: usize = 50;

/// The logins GitHub gave the e-mails of commits, kept for the daemon's life: none for an e-mail
/// of no account.
static LOGINS: Memo<Option<String>> = Memo::new();

/// The period of `project` as its sources say it, those in `have` left to who read them.
pub(super) async fn of_project(
    daemon: &Arc<Daemon>,
    project: &Project,
    bounds: (u64, u64),
    have: &HashSet<(String, String)>,
    seen: &[Line],
) -> Part {
    let wanted = |key: &str| !have.contains(&(project.name.clone(), key.to_owned()));
    let links = Links::of(daemon, project);
    let repositories = at_once(
        project
            .repositories
            .iter()
            .map(|repository| of_repository(daemon, project, repository, bounds, &wanted, &links)),
    );
    let tracker = of_tracker(daemon, project, bounds, &wanted, seen);
    let (repositories, tracker) = futures::future::join(repositories, tracker).await;
    let mut part = Part::default();
    for one in repositories.into_iter().chain([tracker]) {
        part.lines.extend(one.lines);
        part.people.extend(one.people);
        part.not_read.extend(one.not_read);
        part.read.extend(one.read);
    }
    for line in &mut part.lines {
        line.project.clone_from(&project.name);
    }
    part
}

/// A forge's own failure in plain words (`GitHub did not answer (502)`); any other as it is.
fn plain(why: String) -> String {
    let forge = match why.split(' ').next() {
        Some("gh") => "GitHub",
        Some("bkt") => "Bitbucket",
        _ => return why,
    };
    let code = why
        .split_once("HTTP ")
        .and_then(|(_, rest)| rest.get(..3))
        .filter(|code| code.starts_with('5') && code.bytes().all(|b| b.is_ascii_digit()));
    match code {
        Some(code) => format!("{forge} did not answer ({code})"),
        None => why,
    }
}

impl Part {
    /// What the source `key` of `project`, said as `source`, gave.
    fn take(&mut self, project: &str, key: &str, source: &str, read: Result<Read, String>) {
        let not_read = |why: String, key: Option<String>| NotRead {
            project: Some(project.to_owned()),
            source: source.to_owned(),
            machine: None,
            why,
            key,
        };
        match read {
            Err(why) => self
                .not_read
                .push(not_read(plain(why), Some(key.to_owned()))),
            Ok(read) => {
                self.lines.extend(read.lines);
                self.people.extend(read.people);
                self.not_read
                    .extend(read.notes.into_iter().map(|why| not_read(why, None)));
                self.read.push((project.to_owned(), key.to_owned()));
            }
        }
    }
}

/// Which ticket a piece of work is for.
struct Links {
    /// The ticket each branch's workspace is linked to.
    by_branch: HashMap<String, String>,
    tracker: Option<ProjectTracker>,
    /// `acme/app`, of a GitHub tracker.
    slug: Option<String>,
}

impl Links {
    fn of(daemon: &Daemon, project: &Project) -> Links {
        let by_branch = daemon
            .read(|store| store.workspaces(Some(&project.name)))
            .unwrap_or_default()
            .into_iter()
            .filter_map(|workspace| Some((workspace.branch, workspace.ticket?)))
            .collect();
        let slug = match &project.tracker {
            Some(ProjectTracker::Github { repository }) => project
                .repositories
                .iter()
                .find(|r| r.path == *repository)
                .and_then(|r| r.forge.as_ref())
                .map(|forge| Forge::from(forge).slug()),
            _ => None,
        };
        Links {
            by_branch,
            tracker: project.tracker.clone(),
            slug,
        }
    }

    /// The ticket of a pull request, or of a commit with no `branch`, of the repository `path`:
    /// its workspace's, else the one its texts name.
    fn ticket(&self, path: &str, branch: &str, texts: &[&str]) -> Option<String> {
        if let Some(ticket) = self.by_branch.get(branch) {
            return Some(ticket.clone());
        }
        match self.tracker.as_ref()? {
            ProjectTracker::Jira { projects, .. } => texts
                .iter()
                .chain([&branch])
                .find_map(|text| jira_key(text, projects)),
            ProjectTracker::Github { repository } => {
                let slug = self.slug.as_deref().unwrap_or_default();
                texts
                    .iter()
                    .find_map(|text| closed_issue(text, repository == path, slug))
                    .map(|number| format!("#{number}"))
            }
        }
    }
}

/// The first work item of `projects` a text names (`ABC-12`, in a branch `feat/abc-12-login` too).
fn jira_key(text: &str, projects: &[String]) -> Option<String> {
    let text = text.to_ascii_uppercase();
    projects
        .iter()
        .flat_map(|project| {
            let start = format!("{}-", project.to_ascii_uppercase());
            let found: Vec<(usize, String)> = text
                .match_indices(&start)
                .filter(|(at, _)| {
                    !text[..*at].ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
                })
                .filter_map(|(at, _)| {
                    let rest = &text[at + start.len()..];
                    let end = rest
                        .find(|c: char| !c.is_ascii_digit())
                        .unwrap_or(rest.len());
                    let more = rest[end..].starts_with(|c: char| c.is_ascii_alphabetic());
                    (end > 0 && !more).then(|| (at, format!("{start}{}", &rest[..end])))
                })
                .collect();
            found
        })
        .min()
        .map(|(_, key)| key)
}

/// The first issue a text says it closes, as GitHub reads it (`Closes #12`, `fixes acme/app#12`):
/// a bare number is the tracker's only in its own repository.
fn closed_issue(text: &str, own: bool, slug: &str) -> Option<u64> {
    const CLOSES: [&str; 9] = [
        "close", "closes", "closed", "fix", "fixes", "fixed", "resolve", "resolves", "resolved",
    ];
    let words: Vec<&str> = text.split_whitespace().collect();
    words.windows(2).find_map(|pair| {
        let verb = pair[0].trim_end_matches(':').to_ascii_lowercase();
        if !CLOSES.contains(&verb.as_str()) {
            return None;
        }
        let (at, number) = pair[1].split_once('#')?;
        if !((at.is_empty() && own) || (!at.is_empty() && at.eq_ignore_ascii_case(slug))) {
            return None;
        }
        let digits = number
            .find(|c: char| !c.is_ascii_digit())
            .map_or(number, |end| &number[..end]);
        digits.parse().ok()
    })
}

/// How a repository is named in what could not be read.
fn named(what: &str, project: &Project, repository: &Repository) -> String {
    match project.repositories.len() {
        1 => what.to_owned(),
        _ => format!("{what} of {}", repository.path),
    }
}

/// The pull requests merged in one repository, and the commits of its base branch that came with
/// none.
async fn of_repository(
    daemon: &Arc<Daemon>,
    project: &Project,
    repository: &Repository,
    bounds: (u64, u64),
    wanted: &(impl Fn(&str) -> bool + Sync),
    links: &Links,
) -> Part {
    let mut part = Part::default();
    let (pulls_key, commits_key) = (
        format!("pulls:{}", repository.path),
        format!("commits:{}", repository.path),
    );
    let (pulls, commits) = (
        repository.forge.is_some() && wanted(&pulls_key),
        wanted(&commits_key),
    );
    if !pulls && !commits {
        return part;
    }
    let checkout = Checkout {
        path: repository.path.clone(),
        folder: match repository.path.as_str() {
            "." => project.folder.clone(),
            path => project.folder.join(path),
        },
        remote: repository.remote.clone(),
        declared: repository.forge.clone(),
    };
    let forge = match &repository.forge {
        None => Ok(None),
        Some(_) => match forge::declared_forge(&checkout).await {
            Ok(forge) => Ok(Some(forge)),
            Err(why) => Err(why.unwrap_or_else(|| "its forge is not set".to_owned())),
        },
    };
    let mut merges = Ok(Vec::new());
    if pulls {
        let read = match &forge {
            Ok(Some(forge)) => pulls_of(daemon, forge, repository, bounds, links).await,
            Ok(None) => return part,
            Err(why) => Err(why.clone()),
        };
        let read = match read {
            Ok((found, read)) => {
                merges = Ok(found);
                Ok(read)
            }
            Err(why) => {
                merges = Err(());
                // What Flottille last stored of them stands in for it, said.
                let stored = stored_pulls(daemon, project, repository, bounds, links);
                part.lines.extend(stored);
                Err(why)
            }
        };
        let source = named("Pull requests", project, repository);
        part.take(&project.name, &pulls_key, &source, read);
    }
    if commits {
        let read = match (&forge, &merges) {
            (Ok(forge), Ok(merges)) => {
                commits_of(&checkout, repository, forge.as_ref(), merges, bounds, links).await
            }
            _ => Err("which came with a pull request is not known without them".to_owned()),
        };
        let source = named("Commits", project, repository);
        part.take(&project.name, &commits_key, &source, read);
    }
    for line in &mut part.lines {
        line.repository = Some(repository.path.clone());
    }
    part
}

/// The pull requests merged in the period, as the forge says them now.
async fn pulls_of(
    daemon: &Arc<Daemon>,
    forge: &Forge,
    repository: &Repository,
    (from, to): (u64, u64),
    links: &Links,
) -> Result<(Vec<Merged>, Read), String> {
    let (merged, note) = merged::between(forge, from, to).await?;
    let mut read = Read {
        notes: note.into_iter().collect(),
        ..Read::default()
    };
    // Whose account the machine is signed in as: the user's, whatever else they are called.
    read.people.extend(merged::mine(daemon, forge).await);
    read.lines = merged
        .iter()
        .map(|pull| Line {
            id: format!("pull:{}", pull.url),
            kind: Kind::Pull,
            at: pull.at,
            who: Some(pull.author.clone()),
            by: pull.by.clone(),
            what: format!("#{} {}", pull.number, pull.title),
            ticket: links.ticket(&repository.path, &pull.head, &[&pull.title, &pull.body]),
            url: Some(pull.url.clone()).filter(|url| !url.is_empty()),
            ..Line::default()
        })
        .collect();
    Ok((merged, read))
}

/// The pull requests merged in the period Flottille stored with their date, when the forge cannot
/// be read.
fn stored_pulls(
    daemon: &Daemon,
    project: &Project,
    repository: &Repository,
    (from, to): (u64, u64),
    links: &Links,
) -> Vec<Line> {
    let filter = flottille_core::item::Filter {
        kind: Some("pull".into()),
        state: Some("merged".into()),
        repository: Some(repository.path.clone()),
        ..Default::default()
    };
    daemon
        .read(|store| store.items(&project.name, &filter))
        .unwrap_or_default()
        .into_iter()
        .filter_map(|item| {
            let at = forge::merged_at(&item).filter(|at| (from..to).contains(at))?;
            let who = |name: &str| match item.source.as_str() {
                "github" => merged::github_who(&serde_json::json!({"login": name})),
                _ => Some(Who {
                    name: name.to_owned(),
                    source: "Bitbucket".into(),
                    ..Who::default()
                }),
            };
            let text = |key: &str| item.details[key].as_str().unwrap_or_default();
            let url = item.url.clone().unwrap_or_default();
            Some(Line {
                id: format!("pull:{url}"),
                kind: Kind::Pull,
                at,
                who: item.author.as_deref().and_then(who),
                by: item.details["merged_by"].as_str().and_then(who),
                what: format!("#{} {}", item.key, item.title),
                ticket: links.ticket(
                    &repository.path,
                    text("head"),
                    &[&item.title, text("description")],
                ),
                url: Some(url).filter(|url| !url.is_empty()),
                ..Line::default()
            })
        })
        .collect()
}

/// A commit of a base branch.
struct Commit {
    sha: String,
    at: u64,
    who: Who,
    subject: String,
    body: String,
}

/// What `git log` is asked of each: its hash, when it came, its author, its message.
const FORMAT: &str = "--format=%H%x1f%ct%x1f%an%x1f%ae%x1f%s%x1f%b%x1e";

fn commits_in(log: &str) -> Vec<Commit> {
    log.split('\u{1e}')
        .filter_map(|record| {
            let mut fields = record.trim_start().split('\u{1f}');
            Some(Commit {
                sha: fields.next().filter(|sha| !sha.is_empty())?.to_owned(),
                at: fields.next()?.parse::<u64>().ok()? * 1000,
                who: Who::of_git(masked(fields.next()?), masked(fields.next()?)),
                subject: masked(fields.next()?),
                body: masked(fields.next()?),
            })
        })
        .collect()
}

/// The commits that reached the base branch in the period and came with no pull request: the
/// branch's own line (`--first-parent`), without what the merged pull requests left on it, each
/// left asked of the forge.
async fn commits_of(
    checkout: &Checkout,
    repository: &Repository,
    forge: Option<&Forge>,
    merges: &[Merged],
    (from, to): (u64, u64),
    links: &Links,
) -> Result<Read, String> {
    let folder: &PathBuf = &checkout.folder;
    let base = one(crate::workspaces::up_to_date_base(
        folder,
        &checkout.path,
        &checkout.remote,
        &repository.base,
        false,
    ))
    .await
    .map_err(|failure| failure.message)?;
    let mut read = Read {
        // A repository with no remote has its own branch alone: nothing of it is missing.
        notes: base
            .note
            .into_iter()
            .filter(|note| !note.starts_with("no remote "))
            .collect(),
        ..Read::default()
    };
    let most = format!("-n{}", MOST_COMMITS + 1);
    let (since, until) = (
        format!("--since=@{} +0000", from / 1000),
        format!("--until=@{} +0000", to / 1000),
    );
    let log = git::output(
        folder,
        &[
            "log",
            "--first-parent",
            "--no-show-signature",
            "--no-color",
            &most,
            &since,
            &until,
            FORMAT,
            "--end-of-options",
            &base.commit,
        ],
        Class::Read,
    )
    .await?;
    let mut commits = commits_in(&log);
    commits.retain(|commit| (from..to).contains(&commit.at));
    if commits.len() > MOST_COMMITS {
        commits.truncate(MOST_COMMITS);
        read.notes.push(format!(
            "only the newest {MOST_COMMITS} are read: take a shorter period"
        ));
    }
    if let Ok(email) = git::output(folder, &["config", "user.email"], Class::Read).await {
        let email = masked(email.trim());
        if !email.is_empty() {
            read.people.push(Who {
                you: true,
                ..Who::of_git(String::new(), email)
            });
        }
    }
    if let Some(forge @ Forge::GitHub { .. }) = forge {
        read.people.extend(logins_of(forge, &commits).await);
    }
    // A forge may give the start of a hash alone.
    let left: Vec<(String, u64)> = commits
        .iter()
        .map(|commit| (commit.sha.clone(), commit.at))
        .filter(|(sha, _)| {
            !merges
                .iter()
                .filter_map(|pull| pull.commit.as_deref())
                .any(|merge| sha.starts_with(merge))
        })
        .collect();
    let own: HashSet<String> = match forge {
        None => left.into_iter().map(|(sha, _)| sha).collect(),
        Some(forge) => {
            let unasked = left.len().saturating_sub(MOST_ASKED);
            if unasked > 0 {
                read.notes.push(format!(
                    "whether {unasked} of them came with a pull request was not asked: take a \
                     shorter period"
                ));
            }
            let asked = left.into_iter().take(MOST_ASKED).collect();
            let (own, unknown) = merged::on_their_own(forge, &base.branch, asked).await;
            if let Some((count, why)) = unknown {
                read.notes.push(format!(
                    "whether {count} of them came with a pull request could not be read ({})",
                    plain(why)
                ));
            }
            own.into_iter().collect()
        }
    };
    read.lines = commits
        .into_iter()
        .filter(|commit| own.contains(&commit.sha))
        .map(|commit| Line {
            id: format!("commit:{}", commit.sha),
            kind: Kind::Commit,
            at: commit.at,
            ticket: links.ticket(&repository.path, "", &[&commit.subject, &commit.body]),
            url: forge.and_then(|forge| forge.commit_url(&commit.sha)),
            who: Some(commit.who),
            what: format!(
                "{} {}",
                &commit.sha[..commit.sha.len().min(8)],
                commit.subject
            ),
            ..Line::default()
        })
        .collect();
    Ok(read)
}

/// The logins of the authors of `commits`, each beside the e-mail GitHub found it by: what ties a
/// person of git, and of a tracker that says the same e-mail, to the one of the forge. An e-mail
/// that cannot be asked ties nothing.
async fn logins_of(forge: &Forge, commits: &[Commit]) -> Vec<Who> {
    let mut asked: BTreeMap<&str, &str> = BTreeMap::new();
    for commit in commits {
        if let Some(email) = commit.who.emails.first() {
            asked.entry(email).or_insert(&commit.sha);
        }
    }
    let logins = at_once(
        asked
            .into_iter()
            .take(MOST_EMAILS)
            .map(|(email, sha)| async move {
                // One that cannot be asked ties nothing, and is asked again.
                let login = LOGINS.of(email, merged::login_of(forge, sha)).await;
                (email, login.ok().flatten())
            }),
    )
    .await;
    logins
        .into_iter()
        .filter_map(|(email, login)| {
            Some(Who {
                source: "git".into(),
                emails: vec![email.to_owned()],
                logins: vec![login?],
                ..Who::default()
            })
        })
        .collect()
}

/// The tickets closed or moved, and the time logged.
async fn of_tracker(
    daemon: &Arc<Daemon>,
    project: &Project,
    bounds: (u64, u64),
    wanted: &(impl Fn(&str) -> bool + Sync),
    seen: &[Line],
) -> Part {
    let mut part = Part::default();
    let Some(tracker) = &project.tracker else {
        return part;
    };
    let is_jira = matches!(tracker, ProjectTracker::Jira { .. });
    if wanted("tickets") {
        let mut read = crate::tickets::done::tickets(daemon, project, bounds).await;
        // Jira's changes are whole once read; GitHub lists no reopening, and a tracker that
        // cannot be read lists nothing: what Flottille saw of them stands in, dated when it did.
        match &mut read {
            Ok(_) if is_jira => {}
            Ok(read) => read.lines.extend(
                seen.iter()
                    .filter(|line| line.kind == Kind::TicketMoved)
                    .cloned(),
            ),
            Err(why) => {
                *why = plain(std::mem::take(why));
                if !seen.is_empty() {
                    why.push_str("; the moves Flottille saw are listed, dated when it did");
                }
                part.lines.extend(seen.iter().cloned());
            }
        }
        part.take(&project.name, "tickets", "Tickets", read);
    }
    // GitHub keeps no time: nothing is missing from it.
    if is_jira && wanted("time") {
        let read = crate::tickets::done::time(daemon, project, bounds).await;
        part.take(&project.name, "time", "Time logged", read);
    }
    part
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_forge_s_own_failure_is_said_in_plain_words_and_any_other_whole() {
        let said = |why: &str| plain(why.to_owned());
        assert_eq!(
            said("gh pr list failed: HTTP 502: Bad Gateway"),
            "GitHub did not answer (502)"
        );
        for other in [
            "gh api failed: HTTP 404",
            "GitHub did not answer (502); more",
        ] {
            assert_eq!(said(other), other);
        }
    }

    #[test]
    fn a_ticket_is_found_in_a_title_or_a_branch_and_never_in_another_word() {
        let projects = ["ABC".to_owned(), "WEB".to_owned()];
        let key = |text: &str| jira_key(text, &projects);
        assert_eq!(key("ABC-12: add the export").as_deref(), Some("ABC-12"));
        assert_eq!(key("feat/web-7-abc-12").as_deref(), Some("WEB-7"));
        assert_eq!(key("XABC-12, ABC-, ABC-1x"), None);
        assert_eq!(key("SHA-256"), None);
    }

    #[test]
    fn an_issue_is_the_one_a_text_says_it_closes() {
        let own = |text: &str| closed_issue(text, true, "acme/app");
        assert_eq!(own("Adds it.\n\nCloses #12."), Some(12));
        assert_eq!(own("See #12"), None);
        assert_eq!(closed_issue("fixes: #12", false, "acme/app"), None);
        assert_eq!(
            closed_issue("Fixes acme/app#12", false, "acme/app"),
            Some(12)
        );
        assert_eq!(own("closes acme/other#12"), None);
    }

    #[test]
    fn a_log_is_read_commit_by_commit_whatever_its_messages_hold() {
        let log = "aaaa1111\u{1f}1764669600\u{1f}Maya\u{1f}maya@example.com\u{1f}Fix it\u{1f}\
                   A body\nof two lines\n\u{1e}\nbbbb2222\u{1f}1764669601\u{1f}Bob\u{1f}\u{1f}Go\u{1f}\u{1e}\n";
        let commits = commits_in(log);
        assert_eq!(commits.len(), 2);
        assert_eq!(commits[0].at, 1_764_669_600_000);
        assert_eq!(commits[0].body, "A body\nof two lines\n");
        assert_eq!(commits[1].sha, "bbbb2222");
        assert!(commits[1].who.emails.is_empty());
    }
}

//! Tickets (`docs/tickets.md`): what the tracker says of the ticket a workspace is linked to, its
//! title, state, description and comments, and the agents' `tickets`, which list, search and read
//! the tracker's tickets and write them. Through the user's own command lines, spawned without a
//! shell: `gh` for the issues of GitHub, `acli` (Atlassian's) for Jira. Flottille never reads,
//! keeps nor prints a token, and of each one's sign-in status it reads the exit code alone. A
//! write is a `tickets` call the gate let through; on Jira, once `acli` is checked to be signed in
//! to the tracker's site.
//!
//! A workspace's ticket is read on demand and kept nowhere; every ticket of the tracker is also
//! read in the background by the items (`changed`, `docs/items.md`), which `tickets list` and
//! `search` answer from and whose events a subscription to a ticket filters (`events`). Every
//! text kept from a tracker is masked before it is shown or stored.

use std::collections::HashMap;
use std::os::unix::process::ExitStatusExt;
use std::process::Stdio;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use flottille_core::declared::ProjectTracker;
use flottille_core::project::Project;
use flottille_core::protocol::{ProjectTicket, WorkspaceName, WorkspaceTicket};
use flottille_core::store::now_ms;
use flottille_core::ticket::{Key, Tracker};
use flottille_core::workspace::Workspace;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::cut_writes::{
    self, Back, Before, Candidate, Undone, Unwritten, settled, settled_in_steps,
};
use crate::daemon::Daemon;
use crate::forge::{self, Checkout, Forge, Gh, masked, masked_cut};
use crate::mcp::{Outcome, arguments, full_detail, workspace_named};
use crate::place::Place;
use crate::projects::{self, Failure};
use crate::reads::{self, Reads};

pub(crate) mod done;
mod events;
mod fields;
mod links;
mod me;
mod milestones;
mod parts;
mod people;
pub mod progress;
mod replies;
mod sprints;
mod versions;
mod worklog;
pub(crate) mod worklogs;

pub(crate) use events::item_of;
pub use events::{EVENTS, offer, reference_of, target_named};
pub use links::checked as checked_links;
pub use milestones::says as milestone_says;
pub use replies::says as reply_says;
pub use worklog::change_says as worklog_change_says;
pub use worklog::says as worklog_says;
pub use worklog::unset as worklog_unset;

/// What is kept of a description, of one comment, and how many comments (the newest).
pub(crate) const DESCRIPTION_CHARS: usize = 20_000;
pub(crate) const COMMENT_CHARS: usize = 4_000;
pub(crate) const COMMENTS: usize = 30;
/// How many attachments `show` lists by name; the rest are counted.
const ATTACHMENTS: usize = 30;
/// What `gh issue view` is asked for.
const GH_FIELDS: &str = "number,title,state,body,comments,url,milestone";
/// What a review reads of each ticket a search found: its status, comments and links.
const REVIEW_FIELDS: &str = "summary,status,comment,issuelinks,attachment";
/// How many tickets of a review are read at once.
const REVIEW_READS: usize = 6;
/// What `acli jira workitem view` is asked for.
/// `*navigable` brings the site's Sprint field, whose id is the site's own (`sprints`).
const ACLI_FIELDS: &str =
    "summary,status,description,comment,issuelinks,attachment,assignee,parent,*navigable";

/// A ticket as its tracker said it, its texts masked.
#[derive(Clone, Debug, PartialEq)]
pub struct Ticket {
    /// `#123` or `ABC-123`.
    pub reference: String,
    pub tracker: Tracker,
    /// `owner/name` of the GitHub repository the issue is in.
    pub repository: Option<String>,
    pub title: String,
    /// `open` or `closed` for GitHub; Jira's own word for the status (`In Progress`).
    pub state: String,
    /// Jira's category of that status (`new`, `indeterminate`, `done`); empty for GitHub, and
    /// when Jira says none.
    pub category: String,
    pub url: Option<String>,
    pub description: String,
    /// The description whole, masked, never cut: what `show` gives a part of.
    pub description_whole: String,
    /// The description ended with Flottille's mark: an agent wrote it.
    pub description_by_agent: bool,
    /// Oldest first, the newest [`COMMENTS`] only.
    pub comments: Vec<Comment>,
    /// How many older comments are not kept.
    pub older: usize,
    /// A Jira work item's links, one line each, read with it and kept with it; none for GitHub.
    pub links: Vec<String>,
    /// The files attached to a Jira work item, named only: Flottille never fetches one.
    pub attachments: Vec<Attachment>,
    /// A Jira work item's assignee (`nobody` when it has none), its parent (`ABC-10 Sign-in`) and
    /// its sprints; none for GitHub.
    pub assignee: Option<String>,
    pub parent: Option<String>,
    pub sprint: Option<String>,
    /// A GitHub issue's milestone, by its title, or a Jira work item's fix versions, by their
    /// names; none for an item in none.
    pub milestone: Option<String>,
    /// A Jira work item's custom fields that hold a value, one line each (`tickets show`, `detail
    /// full`); none for GitHub.
    pub custom_fields: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Attachment {
    pub name: String,
    /// Empty when the site gave none.
    pub mime: String,
    pub bytes: u64,
    pub author: String,
    pub at: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Comment {
    pub author: String,
    pub at: Option<String>,
    /// Without the mark of Flottille, when it had one.
    pub body: String,
    /// An agent of Flottille posted it, as Flottille's record says (`posts`) or the mark of before
    /// the record says.
    pub agent: bool,
    /// The id the tracker gives it, where it gives one (GitHub's link names it).
    pub id: Option<String>,
    /// A record of its id says an agent posted it: `comment_edit` and `comment_delete` take it.
    /// Words alone never say it, a person may write the same.
    pub own: bool,
    /// Jira: the account id of its author, for a mention in a reply.
    pub account: Option<String>,
    /// Why a reply would quote the comment to people it is not for (restricted, an internal note,
    /// hidden), when it would.
    pub restricted: Option<String>,
    /// Jira: the id of the comment it answers (`parentId`), when it is a reply in a thread; read
    /// by `show` with `detail full` from Jira's REST API, which `acli`'s view is not known to give.
    pub parent: Option<String>,
    /// Jira: the people it mentions, `(account id, "@Display Name")`, in the order of the text;
    /// its text names them, and the ids stay here for a comparison.
    pub mentions: Vec<(String, String)>,
}

impl Comment {
    /// Its line in `show`: `indent` for a reply under its comment, `answers` the id of the comment
    /// it answers when that one is not shown above it.
    fn line(&self, indent: &str, answers: Option<&str>) -> String {
        if !self.agent {
            crate::web::shown(&self.body, crate::web::Source::Link);
        }
        let at = self
            .at
            .as_deref()
            .map_or(String::new(), |at| format!(", {at}"));
        // The id of every comment: what `reply` takes, and `comment_edit` and `comment_delete`
        // for one an agent posted.
        // Jira's account id of its author goes with it: what a mention of them is written with.
        let account = self.account.as_deref().map_or(String::new(), |account| {
            format!(", author account {account}")
        });
        let id = match (&self.id, answers) {
            (Some(id), Some(parent)) => {
                format!(" [comment {id}{account}, a reply to {parent}]")
            }
            (Some(id), None) => format!(" [comment {id}{account}]"),
            (None, _) => String::new(),
        };
        format!(
            "{indent}- {}{id}{at}: {}\n{}",
            self.by(),
            self.body.replace('\n', &format!("\n{indent}    ")),
            self.mentions_line(indent)
        )
    }

    /// The people the text names, with their account ids: what a prompt compares ("a comment
    /// that mentions me") without reading an id in the text.
    fn mentions_line(&self, indent: &str) -> String {
        if self.mentions.is_empty() {
            return String::new();
        }
        let said: Vec<String> = self
            .mentions
            .iter()
            .map(|(account, name)| format!("{name} (account {account})"))
            .collect();
        format!("{indent}    mentions {}\n", said.join(", "))
    }

    /// Its author, and that an agent posted it when one did.
    fn by(&self) -> String {
        match self.agent {
            true => format!("{} ({})", self.author, forge::BY_AGENT),
            false => self.author.clone(),
        }
    }
}

/// A comment read from a tracker: its text without the mark of Flottille, and whether it had one.
fn comment_of(author: String, at: Option<&str>, id: Option<String>, text: &str) -> Comment {
    let (body, agent) = forge::unmarked(text);
    Comment {
        author,
        at: at.map(str::to_owned),
        body: cut(body, COMMENT_CHARS),
        agent,
        id,
        own: false,
        account: None,
        restricted: None,
        parent: None,
        mentions: Vec::new(),
    }
}

impl Ticket {
    fn to_json(&self) -> Value {
        json!({
            "ticket": self.reference,
            "tracker": self.tracker.as_str(),
            "repository": self.repository,
            "title": self.title,
            "state": self.state,
            "url": self.url,
            "description": self.description,
            "comments": self.comments.iter()
                .map(|c| json!({"author": c.author, "account": c.account, "at": c.at,
                    "body": c.body,
                    "mentions": c.mentions.iter()
                        .map(|(account, name)| json!({"account": account, "name": name}))
                        .collect::<Vec<_>>()}))
                .collect::<Vec<_>>(),
            "older_comments": self.older,
            "assignee": self.assignee,
            "parent": self.parent,
            "sprint": self.sprint,
            "milestone": self.milestone,
            "attachments": self.attachments.iter()
                .map(|a| json!({"name": a.name, "type": a.mime, "bytes": a.bytes,
                    "author": a.author, "at": a.at}))
                .collect::<Vec<_>>(),
        })
    }

    /// What a search with `detail: full` says of a ticket under its line: its status with its
    /// category, its comments (author, date, text, who they mention) and its links.
    fn review_text(&self) -> String {
        let mut text = match self.category.is_empty() {
            true => format!("  Status: {}\n", self.state),
            false => format!("  Status: {} (category: {})\n", self.state, self.category),
        };
        if !self.comments.is_empty() {
            text.push_str(&format!(
                "  Comments ({}):\n",
                self.comments.len() + self.older
            ));
            if self.older > 0 {
                text.push_str(&format!("    ({} older ones are not shown)\n", self.older));
            }
            for comment in &self.comments {
                text.push_str(&comment.line("  ", None));
            }
        }
        if !self.links.is_empty() {
            text.push_str(&format!("  Links ({}):\n", self.links.len()));
            for link in &self.links {
                text.push_str(&format!("  - {link}\n"));
            }
        }
        text
    }

    /// What `tickets show` answers: the comments themselves only when `full`, otherwise their
    /// number and the way to get them, for the ticket that was named when one was.
    pub fn text(&self, full: bool, named: Option<&str>, age: Option<u64>) -> String {
        self.text_with(full, named, age, None)
    }

    /// `text`, with `outline` said before the description.
    fn text_with(
        &self,
        full: bool,
        named: Option<&str>,
        age: Option<u64>,
        outline: Option<String>,
    ) -> String {
        let again = match named {
            Some(ticket) => format!(
                "{{\"action\": \"show\", \"ticket\": {}, \"detail\": \"full\"}}",
                Value::from(ticket)
            ),
            None => "{\"action\": \"show\", \"detail\": \"full\"}".to_owned(),
        };
        let place = match (&self.repository, self.tracker) {
            (Some(repository), _) => format!(" of {repository} (GitHub)"),
            (None, _) => " (Jira)".to_owned(),
        };
        // The tracker's own fields may lead the agent to a page; what it asked with never does,
        // nor what an agent wrote: a title (unmarked, it may be any agent's) or a marked text.
        if !self.description_by_agent {
            crate::web::shown(&self.description, crate::web::Source::Link);
        }
        if let Some(url) = &self.url {
            crate::web::shown(url, crate::web::Source::Link);
        }
        let mut text = format!(
            "Ticket {}{place}, {}: {}\n",
            self.reference, self.state, self.title
        );
        if let Some(url) = &self.url {
            text.push_str(&format!("  {url}\n"));
        }
        for (said, value) in [
            ("Assignee", &self.assignee),
            ("Parent", &self.parent),
            ("Sprint", &self.sprint),
            ("Milestone", &self.milestone),
        ] {
            if let Some(value) = value {
                text.push_str(&format!("  {said}: {value}\n"));
            }
        }
        if let Some(age) = age {
            text.push_str(&format!(
                "  ({}; \"fresh\": true reads it again)\n",
                reads::age_text(age)
            ));
        }
        text.extend(outline);
        if self.description.is_empty() {
            text.push_str("\nNo description.\n");
        } else {
            text.push_str(&format!("\nDescription:\n{}\n", self.description));
        }
        if full && !self.custom_fields.is_empty() {
            text.push_str(&format!(
                "\nCustom fields ({}):\n",
                self.custom_fields.len()
            ));
            for field in &self.custom_fields {
                text.push_str(&format!("- {field}\n"));
            }
        }
        if !self.comments.is_empty() && !full {
            let older = self.older;
            text.push_str(&format!(
                "\nComments: {}{}, read them with tickets {again}\n",
                self.comments.len() + older,
                self.comments.last().map_or(String::new(), |last| format!(
                    ", the newest by {}{}",
                    last.by(),
                    last.at
                        .as_deref()
                        .map_or(String::new(), |at| format!(" on {at}"))
                ))
            ));
        } else if !self.comments.is_empty() {
            text.push_str(&format!("\nComments ({}):\n", self.comments.len()));
            if self.older > 0 {
                text.push_str(&format!("  ({} older ones are not shown)\n", self.older));
            }
            // Each reply under its parent, indented (Jira's threads are one level deep); a reply
            // whose parent is not among the comments read stands where it is and says whom it
            // answers.
            let parent_of = |comment: &Comment| {
                let parent = comment.parent.as_ref()?;
                let found = self
                    .comments
                    .iter()
                    .find(|c| c.id.as_ref() == Some(parent))?;
                found.parent.is_none().then_some(found)
            };
            for comment in &self.comments {
                if parent_of(comment).is_some() {
                    continue;
                }
                text.push_str(&comment.line("", comment.parent.as_deref()));
                for reply in self.comments.iter().filter(|reply| {
                    parent_of(reply).is_some_and(|parent| std::ptr::eq(parent, comment))
                }) {
                    text.push_str(&reply.line("    ", None));
                }
            }
        }
        if !self.links.is_empty() {
            text.push_str(&format!("\nLinks ({}):\n", self.links.len()));
            for link in &self.links {
                text.push_str(&format!("- {link}\n"));
            }
        }
        if !self.attachments.is_empty() {
            text.push_str(&format!(
                "\nAttachments ({}), named but not shown: the user can paste one into the \
                 conversation:\n",
                self.attachments.len()
            ));
            for file in self.attachments.iter().take(ATTACHMENTS) {
                let mut parts = vec![file.name.clone()];
                if !file.mime.is_empty() {
                    parts.push(file.mime.clone());
                }
                parts.push(size_text(file.bytes));
                if !file.author.is_empty() {
                    parts.push(format!("by {}", file.author));
                }
                parts.extend(file.at.clone());
                text.push_str(&format!("- {}\n", parts.join(", ")));
            }
            if let Some(more) = self
                .attachments
                .len()
                .checked_sub(ATTACHMENTS)
                .filter(|n| *n > 0)
            {
                text.push_str(&format!("- … and {more} more\n"));
            }
        }
        text
    }
}

pub(crate) fn cut(text: &str, chars: usize) -> String {
    match text.char_indices().nth(chars) {
        Some((end, _)) => format!("{}… (cut)", &text[..end]),
        None => text.to_owned(),
    }
}

/// The text of one field of a tracker's JSON, masked.
fn said(value: &Value) -> String {
    masked(value.as_str().unwrap_or_default().trim())
}

/// What is said of a project whose tracker is not declared: no ticket is linked nor read.
pub const NO_TRACKER: &str = "no tracker set for this project: choose it in the project's \
    Settings (the window), or write its [tracker] in the project's file; Flottille never guesses it";

/// The ticket `text` as the project's tracker takes it (`#123`, `ABC-123`), or why it is not one
/// of its tickets: written otherwise, of another tracker, of another Jira project, or no tracker.
pub fn accepted(project: &Project, text: &str) -> Result<Key, String> {
    let key = Key::parse(text)?;
    let tracker = project.tracker.as_ref().ok_or(NO_TRACKER)?;
    tracker.accepts(&key)?;
    Ok(key)
}

/// `read`, with what an agent posted known by Flottille's record (`posts`).
pub async fn read_known(daemon: &Daemon, project: &Project, key: &Key) -> Result<Ticket, String> {
    let mut ticket = read(project, key).await?;
    if let Some((repository, item)) = events::item_of(project, key) {
        let source = ticket.tracker.as_str();
        crate::posts::Known::of(daemon, &project.name, source, &repository, &item)
            .mark_ticket(&mut ticket);
    }
    Ok(ticket)
}

/// `read_known`, or what was read of `key` in the last 30 s and how many milliseconds ago, unless
/// `again`. What is read is kept for the next call, `tickets show` and the window's alike.
async fn read_or_kept(
    daemon: &Daemon,
    project: &Project,
    key: &Key,
    again: bool,
) -> (Result<Ticket, String>, Option<u64>) {
    let kept = format!("{}/{}", project.name, key.text());
    if !again && let Some((ticket, age)) = daemon.kept_tickets.get(&kept) {
        Reads::from_cache();
        return (Ok(ticket), Some(age));
    }
    let generation = daemon.kept_tickets.generation();
    let read = async {
        let read = read_known(daemon, project, key).await;
        if let Ok(ticket) = &read {
            daemon
                .kept_tickets
                .put(kept.clone(), ticket.clone(), generation);
        }
        read
    };
    // Asked again, it reads now. Else the window, asking from several places at once, asks the
    // tracker once: a call that comes during a read is given it, a failure included.
    let read = match again {
        true => read.await,
        false => daemon.kept_tickets.once(&kept, read).await,
    };
    (read, None)
}

/// Reads `key` on the project's tracker. `Err` says why it cannot be read, masked, with what to
/// do.
pub async fn read(project: &Project, key: &Key) -> Result<Ticket, String> {
    let tracker = project.tracker.as_ref().ok_or(NO_TRACKER)?;
    tracker.accepts(key)?;
    match (tracker, key) {
        (ProjectTracker::Github { repository }, Key::Issue(number)) => {
            let forge = github_of(project, repository).await?;
            read_issue(&forge, *number).await
        }
        (ProjectTracker::Jira { site, .. }, Key::Jira(key)) => read_work_item(key, site).await,
        _ => unreachable!("a key the tracker accepts"),
    }
}

/// The GitHub repository whose issues the tracker reads: the forge the project declares for its
/// repository `path`, once the remote of its main checkout is checked to lead there.
async fn github_of(project: &Project, path: &str) -> Result<Forge, String> {
    let repository = project
        .repositories
        .iter()
        .find(|r| r.path == path)
        .ok_or_else(|| format!("the tracker's repository {path} is not one of the project's"))?;
    let checkout = Checkout {
        path: path.to_owned(),
        folder: match path {
            "." => project.folder.clone(),
            path => project.folder.join(path),
        },
        remote: repository.remote.clone(),
        declared: repository.forge.clone(),
    };
    match forge::declared_forge(&checkout).await {
        Ok(forge @ Forge::GitHub { .. }) => Ok(forge),
        Ok(_) | Err(None) => Err(format!(
            "the tracker's repository {path} is not declared on GitHub: set its forge in the \
             project's settings"
        )),
        Err(Some(why)) => Err(why),
    }
}

async fn read_issue(forge: &Forge, number: u64) -> Result<Ticket, String> {
    let slug = forge.slug();
    // The sign-in check and the issue are read together; the check's problem is said first.
    let number_text = number.to_string();
    let repository = forge.gh_repository();
    let view = [
        "issue",
        "view",
        &number_text,
        "-R",
        &repository,
        "--json",
        GH_FIELDS,
    ];
    let (signed_in, issue) = futures::join!(forge::signed_in(), forge::gh_json(&view));
    signed_in?;
    let issue = issue?;
    let comments: Vec<Comment> = issue["comments"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|comment| {
            let mut read = comment_of(
                said(&comment["author"]["login"]),
                comment["createdAt"].as_str(),
                comment["url"].as_str().and_then(crate::posts::comment_id),
                &said(&comment["body"]),
            );
            read.restricted = replies::hidden(comment);
            read
        })
        .collect();
    let body = said(&issue["body"]);
    let (description, description_by_agent) = forge::unmarked(&body);
    Ok(Ticket {
        reference: format!("#{number}"),
        tracker: Tracker::GitHub,
        repository: Some(slug),
        title: said(&issue["title"]),
        state: said(&issue["state"]).to_lowercase(),
        category: String::new(),
        url: issue["url"].as_str().map(masked),
        description: cut(description, DESCRIPTION_CHARS),
        description_whole: description.to_owned(),
        description_by_agent,
        older: comments.len().saturating_sub(COMMENTS),
        comments: newest(comments),
        links: Vec::new(),
        attachments: Vec::new(),
        assignee: None,
        parent: None,
        sprint: None,
        milestone: Some(said(&issue["milestone"]["title"])).filter(|m| !m.is_empty()),
        custom_fields: Vec::new(),
    })
}

fn newest(mut comments: Vec<Comment>) -> Vec<Comment> {
    let older = comments.len().saturating_sub(COMMENTS);
    comments.drain(..older);
    comments
}

/// The site `acli`'s active sign-in is on: the `Site:` line of `acli jira auth status`, nothing
/// else of what it prints (an e-mail may be there: never kept).
pub(crate) fn signed_in_site(status: &str) -> Option<String> {
    status.lines().find_map(|line| {
        let (label, site) = line.trim().split_once(':')?;
        let site = site
            .trim()
            .trim_start_matches("https://")
            .trim_end_matches('/');
        (label.trim().eq_ignore_ascii_case("site") && !site.is_empty())
            .then(|| site.to_ascii_lowercase())
    })
}

/// That `acli` is there, signed in, and to the tracker's site: nothing is asked of Jira
/// otherwise. `nothing` says what was not done then: `read` or `written`.
async fn jira_site(site: &str, nothing: &str) -> Result<(), String> {
    let ran = acli(&["jira", "auth", "status"]).await;
    if matches!(ran, Err(Gh::Missing)) {
        return Err(
            "Flottille cannot find acli, Atlassian's command line: install it \
             (https://developer.atlassian.com/cloud/acli/) and sign in with `acli jira auth \
             login` to read Jira tickets; the rest of Flottille works without it"
                .into(),
        );
    }
    let status = match &ran {
        Ok((true, stdout, _)) => stdout.clone(),
        _ => {
            return Err(match forge::auth_of("acli", ran) {
                forge::Auth::Unchecked(why) => forge::unchecked("acli", &why, nothing == "written"),
                forge::Auth::NotSignedIn | forge::Auth::SignedIn => {
                    "acli is not signed in to Jira: run `acli jira auth login` to read Jira \
                     tickets; the rest of Flottille works without it"
                        .into()
                }
            });
        }
    };
    match signed_in_site(&status) {
        Some(active) if active == site => {}
        Some(active) => {
            return Err(format!(
                "acli is signed in to {}, and this project's tracker is Jira on {site}: nothing \
                 was {nothing}; switch acli to it (`acli jira auth switch --site {site}`) or \
                 correct the project's tracker",
                masked(&active)
            ));
        }
        None => {
            return Err(format!(
                "acli did not say which site it is signed in to (no Site: line in `acli jira \
                 auth status`), so it cannot be checked to be {site}: nothing was {nothing}"
            ));
        }
    }
    Ok(())
}

async fn read_work_item(key: &str, site: &str) -> Result<Ticket, String> {
    // The sign-in check and the work item are read together; the check's problem is said first.
    let (checked, item) = futures::join!(jira_site(site, "read"), viewed(key, site, ACLI_FIELDS));
    checked?;
    Ok(work_item(key, &item?, site))
}

/// `acli jira workitem view KEY --json --fields <fields>`, once `acli` is checked to be signed in
/// to `site`: the work item as it answered, itself checked to come from that site.
async fn viewed(key: &str, site: &str, fields: &str) -> Result<Value, String> {
    let (ok, stdout, stderr) = match acli(&[
        "jira", "workitem", "view", key, "--json", "--fields", fields,
    ])
    .await
    {
        Ok(output) => output,
        Err(Gh::Missing) => return Err("Flottille cannot find acli".into()),
        Err(Gh::Failed(why) | Gh::Cut(why)) => {
            return Err(format!("acli jira workitem view: {why}"));
        }
    };
    if !ok {
        let said = stderr.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
        return Err(format!(
            "acli jira workitem view {key} failed: {}",
            masked_cut(said, 300)
        ));
    }
    let item: Value = serde_json::from_str(&stdout)
        .map_err(|error| format!("acli jira workitem view answered what is not JSON: {error}"))?;
    // The `Site:` line said where the sign-in is; the item itself may name another site.
    match site_of(&item) {
        Some(from) if answered_by(&item, &from, site) => Ok(item),
        Some(from) => Err(format!(
            "acli answered {key} from {}, and this project's tracker is Jira on {site}: nothing \
             of it is shown; check the site acli is signed in to (`acli jira auth status`)",
            masked(&from)
        )),
        None => Err(format!(
            "acli answered {key} without saying its site (no self link), so it cannot be checked \
             to be {site}: nothing of it is shown"
        )),
    }
}

/// The site a work item comes from: the host of its `self` link, its REST address, lowercase.
/// `None` when the item has no `self` or it cannot be parsed.
fn site_of(item: &Value) -> Option<String> {
    let link = item["self"].as_str()?;
    let rest = link
        .strip_prefix("https://")
        .or_else(|| link.strip_prefix("http://"))?;
    rest.split('/')
        .next()
        .filter(|host| !host.is_empty())
        .map(str::to_ascii_lowercase)
}

/// Whether a work item whose `self` link is on `host` may be the tracker's `site` answering. With
/// an API token `acli` answers on the site's own host; signed in with OAuth, on an Atlassian host
/// that names no site (`*.atl-paas.net`, or `api.atlassian.com/ex/jira/<cloud id>`), which says
/// nothing of which site answered. That guarantee is the active sign-in's, checked before any
/// read (`jira_site`); what is refused here is a link that names another site.
fn answered_by(item: &Value, host: &str, site: &str) -> bool {
    let gateway = item["self"].as_str().is_some_and(|link| {
        link.to_ascii_lowercase()
            .starts_with("https://api.atlassian.com/ex/jira/")
    });
    host == site || host.ends_with(".atl-paas.net") || gateway
}

/// A Jira work item as `acli jira workitem view --json` prints it: Jira's REST shape (`key`,
/// `self`, `fields`). Its description and comments are Atlassian Document Format, or plain text.
fn work_item(key: &str, item: &Value, site: &str) -> Ticket {
    let fields = &item["fields"];
    let comments = work_item_comments(fields);
    let description = masked(&attached_text(&fields["description"], fields));
    let (description, description_by_agent) = forge::unmarked(&description);
    let status = status_of(item);
    Ticket {
        reference: key.to_owned(),
        tracker: Tracker::Jira,
        repository: None,
        title: said(&fields["summary"]),
        state: status.name,
        category: status.category,
        // The configured site: the host of `self` may be an Atlassian one that is no site.
        url: Some(masked(&format!("https://{site}/browse/{key}"))),
        description: cut(description, DESCRIPTION_CHARS),
        description_whole: description.to_owned(),
        description_by_agent,
        older: comments.len().saturating_sub(COMMENTS),
        comments: newest(comments),
        links: links::said_in(item),
        attachments: attachments_of(fields),
        assignee: Some(
            fields["assignee"]["displayName"]
                .as_str()
                .map_or_else(|| "nobody".to_owned(), masked),
        ),
        parent: fields["parent"]["key"].as_str().map(|key| {
            match fields["parent"]["fields"]["summary"].as_str() {
                Some(summary) => masked(&format!("{key} {summary}")),
                None => masked(key),
            }
        }),
        sprint: sprints::said_in(fields),
        milestone: versions::said_in(fields),
        custom_fields: fields::held_in(item),
    }
}

/// All the comments of a Jira work item's `fields`, oldest first, their texts masked.
fn work_item_comments(fields: &Value) -> Vec<Comment> {
    fields["comment"]["comments"]
        .as_array()
        .or(fields["comment"].as_array())
        .into_iter()
        .flatten()
        .map(|comment| {
            let mut read = comment_of(
                said(&comment["author"]["displayName"]),
                comment["created"].as_str(),
                comment["id"].as_str().map(str::to_owned),
                &masked(&attached_text(&comment["body"], fields)),
            );
            read.account = comment["author"]["accountId"].as_str().map(str::to_owned);
            read.restricted = replies::restriction(comment);
            read.mentions = crate::adf::mentions(&comment["body"])
                .into_iter()
                .map(|(account, name)| (masked(&account), masked(&name)))
                .collect();
            read
        })
        .collect()
}

/// A Jira text field, an image or a file in it named as its attachment is (`fields.attachment`).
fn attached_text(field: &Value, fields: &Value) -> String {
    let types: HashMap<String, String> = fields["attachment"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|file| Some((file["filename"].as_str()?, file["mimeType"].as_str()?)))
        .map(|(name, mime)| (name.to_owned(), mime.to_owned()))
        .collect();
    match (field, types.is_empty()) {
        (Value::Object(_), false) => {
            let mut tree = field.clone();
            crate::adf::typed(&mut tree, &types);
            document_text(&tree)
        }
        _ => document_text(field),
    }
}

/// The attachments of a Jira work item's `fields`, named only: their address needs the user's
/// credentials, so it is never kept.
fn attachments_of(fields: &Value) -> Vec<Attachment> {
    fields["attachment"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|file| Attachment {
            name: said(&file["filename"]),
            mime: said(&file["mimeType"]),
            bytes: file["size"].as_u64().unwrap_or_default(),
            author: said(&file["author"]["displayName"]),
            at: file["created"].as_str().map(masked),
        })
        .collect()
}

/// A size as a person reads it: `512 B`, `95.4 KiB`, `3.0 MiB`.
fn size_text(bytes: u64) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1_048_576 => format!("{:.1} KiB", bytes as f64 / 1024.0),
        _ => format!("{:.1} MiB", bytes as f64 / 1_048_576.0),
    }
}

/// Comments as a round or a live read stores them (`docs/items.md`).
pub(crate) fn comments_said(comments: &[Comment]) -> Vec<crate::items::Said> {
    comments
        .iter()
        .map(|comment| crate::items::Said {
            author: comment.author.clone(),
            handle: None,
            bot: forge::is_bot(&json!({"login": comment.author})),
            by_agent: comment.agent,
            id: comment.id.clone(),
            at: comment.at.as_deref().and_then(crate::session_read::form),
            state: None,
            excerpt: crate::items::excerpt(&comment.body),
            body: comment.body.clone(),
        })
        .collect()
}

/// The text of a Jira text field: a string as it is, an Atlassian Document Format tree as the
/// Markdown it was written as (`adf::to_markdown`). Nothing is rendered as HTML.
pub fn document_text(field: &Value) -> String {
    match field {
        Value::String(text) => crate::adf::without_markup(text.trim()),
        Value::Object(_) => crate::adf::to_markdown(field),
        _ => String::new(),
    }
}

/// `acli <args>`, as `forge::gh` runs `gh`: spawned without a shell, with the user's own sign-in,
/// nothing waiting for an answer: whether it succeeded, its output and its errors.
pub(crate) async fn acli(args: &[&str]) -> Result<(bool, String, String), Gh> {
    let mut command = tokio::process::Command::new("acli");
    command
        .args(args)
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .kill_on_drop(true);
    let child = crate::children::spawn(&mut command).map_err(|error| match error.kind() {
        std::io::ErrorKind::NotFound => Gh::Missing,
        _ => Gh::Failed(error.to_string()),
    })?;
    // The time of `gh`'s and `bkt`'s calls.
    let time = forge::gh_time();
    let waited = tokio::time::timeout(time, child.wait_with_output());
    match crate::timings::waiting(crate::timings::Part::Forge, waited).await {
        // Killed from outside: it said nothing, which is not a refusal.
        Ok(Ok(output)) if output.status.signal().is_some() => Err(Gh::Cut(format!(
            "acli {} was killed",
            args.iter().take(3).copied().collect::<Vec<_>>().join(" ")
        ))),
        Ok(Ok(output)) => {
            let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
            if !output.status.success() {
                crate::incidents::failed("acli", args, Some(&stderr));
            }
            Ok((
                output.status.success(),
                String::from_utf8_lossy(&output.stdout).into_owned(),
                stderr,
            ))
        }
        Ok(Err(error)) => Err(Gh::Cut(error.to_string())),
        Err(_) => {
            crate::incidents::failed("acli", args, None);
            Err(Gh::Cut(forge::no_answer(time)))
        }
    }
}

fn find(daemon: &Daemon, project: &str, name: &str) -> Result<Workspace, Failure> {
    daemon
        .read(|store| store.workspace(project, name))?
        .ok_or_else(|| {
            Failure::new(
                "not-found",
                format!("project {project} has no workspace named {name}"),
            )
        })
}

/// What the protocol shows of a workspace's ticket (`workspace.ticket`).
async fn state_of(daemon: &Daemon, workspace: &Workspace) -> Value {
    let mut state = json!({
        "project": workspace.project,
        "workspace": workspace.name,
        "ticket": workspace.ticket,
        "read_at": now_ms(),
        "problem": null,
    });
    let Some(text) = &workspace.ticket else {
        return state;
    };
    let (read, age) = match projects::load_project(daemon, &workspace.project) {
        Err(failure) => (Err(failure.message), None),
        Ok(project) => match Key::parse(text) {
            Ok(key) => read_or_kept(daemon, &project, &key, false).await,
            Err(why) => (Err(why), None),
        },
    };
    match read {
        Ok(ticket) => {
            // What a session link is given may be a read of the last 30 s: it says when.
            state["read_at"] = now_ms().saturating_sub(age.unwrap_or(0)).into();
            if let (Value::Object(state), Value::Object(read)) = (&mut state, ticket.to_json()) {
                state.extend(read);
            }
        }
        Err(problem) => state["problem"] = problem.into(),
    }
    state
}

/// `workspace.ticket`: the workspace's ticket, read now.
pub async fn call(daemon: Arc<Daemon>, params: Value) -> Result<Value, Failure> {
    let asked: WorkspaceName = serde_json::from_value(params)?;
    let workspace = find(&daemon, &asked.project, &asked.name)?;
    Ok(state_of(&daemon, &workspace).await)
}

/// `workspace.link_ticket`: links the workspace to a ticket, or to none; an event says it.
pub async fn link(daemon: Arc<Daemon>, params: Value) -> Result<Value, Failure> {
    let asked: WorkspaceTicket = serde_json::from_value(params)?;
    let workspace = find(&daemon, &asked.project, &asked.name)?;
    let project = projects::load_project(&daemon, &asked.project)?;
    let ticket = asked
        .ticket
        .as_deref()
        .map(|text| accepted(&project, text).map(|key| key.text()))
        .transpose()
        .map_err(Failure::refused)?;
    let event = json!({
        "project": workspace.project,
        "workspace": workspace.name,
        "ticket": ticket,
    });
    daemon.write(|store| {
        let event = store.set_ticket(
            workspace.id,
            ticket.as_deref(),
            ("workspace.ticket", event.clone()),
        )?;
        Ok(((), event))
    })?;
    crate::extensions::heard(&daemon, &[("workspace.ticket", event)]);
    let workspace = find(&daemon, &asked.project, &asked.name)?;
    Ok(state_of(&daemon, &workspace).await)
}

/// `project.ticket`: a ticket of the project's tracker, read now, before any workspace is linked
/// to it: what the new-workspace form shows as the user types.
pub async fn preview(daemon: Arc<Daemon>, params: Value) -> Result<Value, Failure> {
    let asked: ProjectTicket = serde_json::from_value(params)?;
    let project = projects::load_project(&daemon, &asked.project)?;
    let mut state = json!({
        "project": project.name,
        "ticket": asked.ticket,
        "tracker": project.tracker.as_ref().map(ProjectTracker::kind),
        "tracker_said": project.tracker.as_ref().map(ProjectTracker::said),
        "problem": null,
    });
    let read = match accepted(&project, &asked.ticket) {
        Ok(key) => {
            state["ticket"] = key.text().into();
            read(&project, &key).await
        }
        Err(why) => Err(why),
    };
    match read {
        Ok(ticket) => {
            if let (Value::Object(state), Value::Object(read)) = (&mut state, ticket.to_json()) {
                state.extend(read);
            }
        }
        Err(problem) => state["problem"] = problem.into(),
    }
    Ok(state)
}

/// A call of `tickets`: its action and what the action takes.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TicketsCall {
    action: String,
    ticket: Option<String>,
    workspace: Option<String>,
    query: Option<String>,
    /// `list`, `search`: only the tickets updated in the last that many days.
    updated_within: Option<u64>,
    /// `search` on Jira: words of the comments.
    in_comments: Option<String>,
    /// `search` on Jira: the agent's own JQL, confined to the tracker's projects.
    jql: Option<String>,
    state: Option<String>,
    label: Option<String>,
    /// `list`, `search`: whose tickets. `create`, `edit` on Jira: whom to assign; an explicit
    /// `null` on `edit` takes the assignee away, which is why it is told from a call with none.
    #[serde(default, deserialize_with = "present")]
    assignee: Option<Option<String>>,
    detail: Option<String>,
    /// `search` on Jira: at most that many tickets; every one the JQL finds when left out.
    limit: Option<usize>,
    /// show: read the ticket again even if it was read in the last 30 s.
    #[serde(default)]
    fresh: bool,
    title: Option<String>,
    body: Option<String>,
    /// `edit`: a part of the description changed (`parts::Part`): text added at its end, one
    /// passage and its new words, or one section by its heading (its new text in `body`).
    append: Option<String>,
    replace: Option<String>,
    with: Option<String>,
    /// `show`: one section of the description, by its heading; `edit`: the one `body` replaces.
    section: Option<String>,
    /// `show`: the passages of the description that hold these words.
    find: Option<String>,
    labels: Option<Vec<String>>,
    /// `status`: the status to move to.
    status: Option<String>,
    /// A Jira creation: the tracker's project, and the work item's type.
    project: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
    reason: Option<String>,
    remove_labels: Option<Vec<String>>,
    assignees: Option<Vec<String>>,
    remove_assignees: Option<Vec<String>>,
    /// subscribe: the events it waits for (`events::EVENTS`).
    events: Option<Vec<String>>,
    /// subscribe: whose comments count (`subscriptions::FROM`).
    from: Option<String>,
    /// subscribe: a deadline, in minutes; none when left out.
    minutes: Option<u64>,
    /// subscribe, a bot's: the task the watch belongs to (`bot_tasks::watch_refusal`).
    task: Option<u64>,
    /// `link`, `unlink`: the other ticket, and the kind of link, read as `ticket kind other`.
    other: Option<String>,
    #[serde(rename = "kind")]
    link_kind: Option<String>,
    /// `reply`: the id of a comment. `comment_edit`, `comment_delete`: one an agent posted.
    comment: Option<String>,
    /// `create`, `edit` on Jira: any field of the work item, keyed by its id or system key and
    /// valued as Jira takes it: a creation's JSON `additionalAttributes` for `acli`, an edit's `fields` of
    /// Jira's REST API (`acli`'s edit JSON reads none).
    fields: Option<serde_json::Map<String, Value>>,
    /// `create` on Jira: the open sprint to put the work item in, by its name or its id; `create`
    /// and `edit` on Jira: the work item it goes under.
    sprint: Option<String>,
    parent: Option<String>,
    /// `sprints`: the board whose sprints are listed, by its name or its id.
    board: Option<String>,
    /// GitHub: a milestone, by its title or its number. `list`, `search` keep its tickets,
    /// `create`, `edit` put the ticket in it, `milestone_edit` changes it; `remove_milestone`
    /// takes a ticket out of its own.
    milestone: Option<String>,
    #[serde(default)]
    remove_milestone: bool,
    /// `milestone_create`, `milestone_edit`: its due day and its description.
    due: Option<String>,
    description: Option<String>,
    /// `log_time`: the time spent, in Jira's form (`2h 30m`), and when it started (RFC 3339 with
    /// its offset; the duration before now when left out).
    duration: Option<String>,
    started: Option<String>,
    /// `worklog_edit`, `worklog_delete`: the id of a worklog of the token's own account, as
    /// `worklogs` gives it. `worklog_edit` takes `duration`, `started` and the new text, `comment`.
    worklog: Option<String>,
    /// `worklogs`: the last day of the range (`from` is its first), and whose worklogs: an account
    /// id, or a name found among the people; the token's own account when left out.
    to: Option<String>,
    author: Option<String>,
    /// A write at the user's gesture (`written_for_user`): its comment is recorded by the id the
    /// tracker gave, never by its words. Not a field of the tool: an agent cannot ask for it.
    #[serde(skip)]
    by_id_only: bool,
    /// An edit refused after some of it was done: which part is said, and none is recorded as the
    /// agent's. Not a field of the tool.
    #[serde(skip)]
    in_part: std::sync::atomic::AtomicBool,
}

/// A field that is there even when it is `null`: `Some(None)` for `null`, `None` when left out.
fn present<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Option<String>>, D::Error> {
    Option::<String>::deserialize(deserializer).map(Some)
}

impl TicketsCall {
    /// The part of the description an `edit` changes (`parts::Part::asked`).
    fn part(&self) -> Result<Option<parts::Part>, String> {
        parts::Part::asked(&json!({
            "action": self.action,
            "append": self.append,
            "replace": self.replace,
            "with": self.with,
            "section": self.section,
            "body": self.body,
        }))
    }

    /// What was said of the assignee: none when left out or blank, `Some(None)` for `null` (take
    /// it away), else the name, trimmed.
    fn assignment(&self) -> Option<Option<&str>> {
        match self.assignee.as_ref()? {
            None => Some(None),
            Some(name) => Some(name.trim()).filter(|n| !n.is_empty()).map(Some),
        }
    }

    /// The assignee named, none for `null`.
    fn assigned_to(&self) -> Option<&str> {
        self.assignment().flatten()
    }

    /// The fields given, none when left out or empty.
    fn fields_given(&self) -> Option<&serde_json::Map<String, Value>> {
        self.fields.as_ref().filter(|fields| !fields.is_empty())
    }

    /// The milestone named, none when left out or blank.
    fn milestone_named(&self) -> Option<&str> {
        self.milestone
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
    }
}

/// The names of a list the agent gave, trimmed, the blank ones left out.
fn named(list: &Option<Vec<String>>) -> Vec<String> {
    list.iter()
        .flatten()
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty())
        .collect()
}

/// An assignee as `acli` takes it: `me` is its `@me`, the user signed in to it.
fn acli_assignee(who: &str) -> &str {
    match who {
        "me" => "@me",
        who => who,
    }
}

/// An assignee as the user reads it on a result: `me` is them.
fn assignee_said(who: &str) -> String {
    match who {
        "me" | "@me" => "you".to_owned(),
        who => format!("\"{}\"", masked(who)),
    }
}

/// Whether `who` is what `acli` takes as an assignee: `me`, an email or an account id (24
/// hexadecimal digits, or `<number>:<uuid>`). A display name is none of them: `acli` refuses it
/// (`invalid format for assignee email`), and has no way to look one up.
fn assignable(who: &str) -> bool {
    if ["me", "@me"].contains(&who) {
        return true;
    }
    if who.contains(char::is_whitespace) {
        return false;
    }
    if let Some((local, domain)) = who.split_once('@') {
        return !local.is_empty()
            && !domain.contains('@')
            && domain.contains('.')
            && !domain.starts_with('.')
            && !domain.ends_with('.');
    }
    let hex = |text: &str| text.chars().all(|c| c.is_ascii_hexdigit() || c == '-');
    (who.len() == 24 && who.chars().all(|c| c.is_ascii_hexdigit()))
        || who.split_once(':').is_some_and(|(number, id)| {
            !number.is_empty()
                && number.chars().all(|c| c.is_ascii_digit())
                && !id.is_empty()
                && hex(id)
        })
}

/// The writes of `tickets`.
const WRITES: [&str; 16] = [
    "log_time",
    "worklog_edit",
    "worklog_delete",
    "create",
    "comment",
    "reply",
    "edit",
    "close",
    "reopen",
    "status",
    "link",
    "unlink",
    "comment_edit",
    "comment_delete",
    "milestone_create",
    "milestone_edit",
];

/// Why a write of `tickets` cannot be done on the project's tracker, before anyone is asked: a
/// ticket or a Jira project the tracker does not take, a status not named.
/// Whether the project's tracker has its key (`docs/vault.md`, "Feature keys").
pub fn keyed(daemon: &Daemon, project: &Project) -> bool {
    crate::feature_keys::has(daemon, &flottille_core::vault::tracker(&project.name))
}

pub fn unwritable(project: &Project, keyed: bool, args: &Value) -> Option<String> {
    refused_by_action(project, keyed, args).or_else(|| crate::given::empty("tickets", args))
}

fn refused_by_action(project: &Project, keyed: bool, args: &Value) -> Option<String> {
    let action = args["action"].as_str()?;
    if action != "sprints" && !args["board"].is_null() {
        return Some(format!(
            "refused: tickets {action} takes no board: board is for sprints"
        ));
    }
    if let Some(why) = milestones::unusable(project, action, args) {
        return Some(why);
    }
    if !WRITES.contains(&action) {
        return None;
    }
    if let Err(why) = parts::Part::asked(args) {
        return Some(why);
    }
    // `acli` takes labels separated by commas, and `gh` too: one holding a comma would be two.
    if let Some(label) = ["labels", "remove_labels"]
        .iter()
        .filter_map(|key| args[key].as_array())
        .flatten()
        .filter_map(Value::as_str)
        .find(|label| label.contains(','))
    {
        return Some(format!(
            "refused: a label holds no comma (\"{}\"): acli and gh take labels separated by \
             commas and would split it",
            masked(label)
        ));
    }
    if let Some(why) = links::unwritable(project, action, args) {
        return Some(why);
    }
    let fields = args["fields"]
        .as_object()
        .filter(|fields| !fields.is_empty());
    if fields.is_some() && !["create", "edit"].contains(&action) {
        return Some(format!(
            "refused: tickets {action} takes no fields: fields is for create and edit"
        ));
    }
    let tracker = project.tracker.as_ref()?;
    if fields.is_some() && matches!(tracker, ProjectTracker::Github { .. }) {
        return Some(format!(
            "refused: tickets {action} on GitHub takes no fields: they are Jira's"
        ));
    }
    // A fix version is set once: by the milestone, by taking it away, or by the fields.
    if ["create", "edit"].contains(&action)
        && fields.is_some_and(|fields| fields.contains_key("fixVersions"))
    {
        let other = if args["milestone"]
            .as_str()
            .is_some_and(|name| !name.trim().is_empty())
        {
            Some("milestone")
        } else {
            (args["remove_milestone"] == true).then_some("remove_milestone")
        };
        if let Some(other) = other {
            return Some(format!(
                "refused: fields.fixVersions and {other} both set the fix version: give one of \
                 them"
            ));
        }
    }
    if let Some(Err(why)) = args["ticket"].as_str().map(|text| accepted(project, text)) {
        return Some(format!("refused: {why}"));
    }
    if let Some(why) = unplannable(project, tracker, action, args) {
        return Some(why);
    }
    if let Some(why) = replies::unwritable(tracker, keyed, action, args) {
        return Some(why);
    }
    if action == "log_time" {
        return worklog::unwritable(tracker, keyed, args);
    }
    if matches!(action, "worklog_edit" | "worklog_delete") {
        return worklog::unwritable_change(tracker, keyed, action, args);
    }
    if action == "edit"
        && worklog::through_api(args)
        && let Some(why) = worklog::unwritable_edit(tracker, keyed)
    {
        return Some(why);
    }
    let named = args["status"]
        .as_str()
        .is_some_and(|s| !s.trim().is_empty());
    match tracker {
        ProjectTracker::Jira { projects, .. } if action == "create" => {
            created_in(tracker, projects, args["project"].as_str())
                .err()
                .map(|why| format!("refused: {why}"))
        }
        _ if action == "status" && !named => {
            Some("refused: tickets status needs status, the name of the status to move to".into())
        }
        ProjectTracker::Github { .. }
            if (action == "create" && !args["assignee"].is_null())
                // `null` takes an assignee away, which only Jira's edit does.
                || (action == "edit" && args.get("assignee").is_some()) =>
        {
            Some(format!(
                "refused: tickets {action} on GitHub takes assignees, a list of logins, not \
                 assignee"
            ))
        }
        // What `acli` is never given: assignees and a close reason are GitHub's; labels are an
        // edit's and a creation's.
        ProjectTracker::Jira { .. } => [
            ("reason", true),
            ("labels", action != "edit"),
            ("remove_labels", action != "edit"),
            ("assignees", true),
            ("remove_assignees", true),
        ]
        .into_iter()
        .filter(|(_, refused)| *refused)
        .map(|(key, _)| key)
        .find(|key| action != "create" && !args[key].is_null())
        .map(|key| format!("refused: tickets {action} on Jira takes no {key}: it is GitHub's")),
        _ => None,
    }
}

/// Why an assignee, a parent or a sprint of a write cannot be done, before anyone is asked: an
/// assignee `acli` cannot take, a parent or a sprint where `acli` sets none, or a sprint without
/// the type its JSON creation needs.
fn unplannable(
    project: &Project,
    tracker: &ProjectTracker,
    action: &str,
    args: &Value,
) -> Option<String> {
    let jira = matches!(tracker, ProjectTracker::Jira { .. });
    let given = |key: &str| {
        args[key]
            .as_str()
            .map(str::trim)
            .filter(|text| !text.is_empty())
    };
    let nothing = "; nothing was written";
    match (action, given("parent"), given("sprint")) {
        ("edit", _, Some(_)) if jira => Some(format!(
            "refused: acli's workitem edit takes no sprint (it sets no custom field): moving an \
             existing work item to a sprint needs Jira's REST API, which Flottille does not call \
             yet (#382); the user moves it on the board{nothing}"
        )),
        // A parent is set through Jira's REST API, the work item it goes under a Jira key.
        ("edit", Some(parent), None) if jira => accepted(project, parent)
            .err()
            .map(|why| format!("refused: parent: {why}")),
        ("create", parent, sprint) if !jira && (parent.is_some() || sprint.is_some()) => {
            Some(format!(
                "refused: tickets create on GitHub takes no {}: GitHub issues have no sprint, \
                 and an issue goes under another with link, kind sub-task of, once it exists",
                if parent.is_some() { "parent" } else { "sprint" }
            ))
        }
        ("create", parent, sprint) => {
            if let Some(Err(why)) = parent.map(|parent| accepted(project, parent)) {
                return Some(format!("refused: parent: {why}"));
            }
            let typed = given("type").is_some();
            // A GitHub issue's milestone is a flag of `gh`, with no type to give.
            let placed: Vec<&str> = [
                ("sprint", sprint.is_some()),
                ("milestone", jira && given("milestone").is_some()),
                (
                    "fields",
                    jira && args["fields"].as_object().is_some_and(|f| !f.is_empty()),
                ),
            ]
            .into_iter()
            .filter(|(_, present)| *present)
            .map(|(name, _)| name)
            .collect();
            if placed.is_empty() {
                return None;
            }
            (!typed).then(|| {
                format!(
                    "refused: tickets create with {} needs type: acli creates a work item in a \
                     sprint or a version, or with fields, from a JSON definition, which takes no \
                     default type; types lists them",
                    and_listed(&placed)
                )
            })
        }
        (_, parent, sprint) => [("parent", parent), ("sprint", sprint)]
            .into_iter()
            .find(|(_, given)| given.is_some())
            .map(|(key, _)| {
                format!("refused: tickets {action} takes no {key}: {key} is for create")
            }),
    }
}

/// What the card of a Jira creation in a sprint says of it: the sprint as the site names it and
/// its board, found before the user is asked, with the site's Sprint field; refused when the
/// sprint is not open, names several, or the field is not known. Nothing for another call.
pub async fn sprint_says(project: &Project, args: &Value) -> Result<Vec<String>, String> {
    let (Some("create"), Some(named), Some(tracker @ ProjectTracker::Jira { site, projects, .. })) = (
        args["action"].as_str(),
        args["sprint"].as_str().filter(|s| !s.trim().is_empty()),
        &project.tracker,
    ) else {
        return Ok(Vec::new());
    };
    let in_project = created_in(tracker, projects, args["project"].as_str())
        .map_err(|why| format!("refused: {why}"))?;
    jira_site(site, "written").await?;
    let sprint = sprints::chosen(in_project, named)
        .await
        .map_err(|why| format!("refused: {why}"))?;
    sprints::field_of(site, projects)
        .await
        .map_err(|why| format!("refused: {why}"))?;
    Ok(vec![format!(
        "It puts it in sprint \"{}\" (board \"{}\")",
        sprint.name, sprint.board
    )])
}

/// A work item type of a Jira project.
#[derive(Clone)]
struct WorkItemType {
    name: String,
    /// Made under another work item (`--parent`), not alone.
    subtask: bool,
}

/// How long the types of a project are kept: an administrator rarely changes them, and an agent
/// that reads them is about to create.
const TYPES_KEPT: Duration = Duration::from_secs(300);

/// The types read of a project, and when.
type KeptTypes = (Instant, Vec<WorkItemType>);

/// The types read, by site and project.
static TYPES: LazyLock<Mutex<HashMap<(String, String), KeptTypes>>> = LazyLock::new(Mutex::default);

/// The work item types of a Jira project, as `acli jira project view --key <P> --json` lists them
/// (`issueTypes[]`, Jira's REST project; **assumed**, `docs/tickets.md`), kept a few minutes.
async fn work_item_types(site: &str, project: &str) -> Result<Vec<WorkItemType>, String> {
    let kept = (site.to_owned(), project.to_owned());
    if let Some((at, types)) = TYPES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&kept)
        && at.elapsed() < TYPES_KEPT
    {
        return Ok(types.clone());
    }
    let said = acli_run(&["jira", "project", "view", "--key", project, "--json"]).await?;
    let listed = serde_json::from_str::<Value>(&said)
        .ok()
        .and_then(|view| view["issueTypes"].as_array().cloned())
        .ok_or_else(|| {
            format!("acli did not list the work item types of {project} (no issueTypes)")
        })?;
    let types: Vec<WorkItemType> = listed
        .iter()
        .filter_map(|kind| {
            Some(WorkItemType {
                name: masked(kind["name"].as_str()?),
                subtask: kind["subtask"] == true,
            })
        })
        .collect();
    TYPES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(kept, (Instant::now(), types.clone()));
    Ok(types)
}

/// The types as a sentence part: `Task, Bug and Sub-task (a sub-task)`.
fn types_said(types: &[WorkItemType]) -> String {
    let names: Vec<String> = types
        .iter()
        .map(|kind| match kind.subtask {
            true => format!("{} (a sub-task)", kind.name),
            false => kind.name.clone(),
        })
        .collect();
    and_listed(&names.iter().map(String::as_str).collect::<Vec<_>>())
}

/// What to do with a field a work item type requires: `fields` lists them with their ids (when the
/// project has the vault entry it reads them with), and it is Jira's refusal that names one
/// otherwise. An id, not a name: Jira's REST takes no other key.
const REQUIRED_FIELDS: &str = "give each required field in fields, keyed by its Jira id \
    (customfield_10042; a system field by its key: priority, components) and valued as Jira \
    takes it (a select: {\"value\": \"Major\"}, a user: {\"accountId\": \"...\"}), the values \
    the refusal says it allows; tickets fields lists a type's fields with their ids, or ask the \
    user for an id or a value not known";

/// Whether the words of a refusal say a field is missing.
fn required_said(refusal: &str) -> bool {
    refusal.to_ascii_lowercase().contains("required")
}

/// Why a creation `acli` refused is, when the type named is not one of the project's, that type:
/// Jira's own words say little of it, so the project's types are read and said.
async fn refused_for_its_type(site: &str, project: &str, kind: &str, refusal: String) -> String {
    match work_item_types(site, project).await {
        Ok(types) if !types.iter().any(|t| t.name.eq_ignore_ascii_case(kind)) => format!(
            "\"{}\" is not a work item type of {project}: its types are {}; nothing was written; \
             create it again with one of them as type (acli said: {refusal})",
            masked(kind),
            types_said(&types)
        ),
        _ => refusal,
    }
}

/// `tickets types`: the work item types of a Jira project, or that GitHub's issues have none.
async fn types(project: &Project, asked: &TicketsCall) -> Outcome {
    match &project.tracker {
        None => Outcome::Refused(format!("refused: {NO_TRACKER}")),
        Some(ProjectTracker::Github { .. }) => Outcome::Done(
            "GitHub issues have no type: use labels (create, edit) to classify one".into(),
        ),
        Some(tracker @ ProjectTracker::Jira { site, projects, .. }) => {
            let in_project = match created_in(tracker, projects, asked.project.as_deref()) {
                Ok(project) => project,
                Err(why) => return Outcome::Refused(format!("refused: {why}")),
            };
            if let Err(problem) = jira_site(site, "read").await {
                return Outcome::Failed(problem);
            }
            match work_item_types(site, in_project).await {
                Ok(types) => Outcome::Done(format!(
                    "The work item types of {in_project} on {site} are {}. Give one of them, \
                     spelled so, as type to create. A type may require fields: tickets fields \
                     lists them with their ids (add a kind for one type's), and a creation \
                     refused for one names it too: {REQUIRED_FIELDS}.",
                    types_said(&types)
                )),
                Err(why) => Outcome::Failed(why),
            }
        }
    }
}

/// The Jira project a creation goes to: the one named, or the tracker's only one.
fn created_in<'a>(
    tracker: &ProjectTracker,
    projects: &'a [String],
    named: Option<&str>,
) -> Result<&'a str, String> {
    match named.map(str::trim) {
        Some(name) => projects
            .iter()
            .find(|p| p.eq_ignore_ascii_case(name))
            .map(String::as_str)
            .ok_or_else(|| {
                format!(
                    "{name} is not a project of this project's tracker ({})",
                    tracker.said()
                )
            }),
        None if projects.len() == 1 => Ok(&projects[0]),
        None => Err(format!(
            "tickets create and types on Jira need project, one of the tracker's: {}",
            projects.join(", ")
        )),
    }
}

/// `tickets`, once the gate let it through: the tickets of the project's tracker, listed,
/// searched, read and written through the user's own `gh` or `acli`. Never another tracker's.
pub async fn tickets(daemon: &Arc<Daemon>, agent: &str, place: &Place, args: Value) -> Outcome {
    let mut asked: TicketsCall = match arguments("tickets", args.clone()) {
        Ok(asked) => asked,
        Err(refusal) => return refusal,
    };
    let project = match projects::load_project(daemon, &place.project) {
        Ok(project) => project,
        Err(failure) => return Outcome::Failed(failure.message),
    };
    if let Some(refusal) = unwritable(&project, keyed(daemon, &project), &args) {
        return Outcome::Refused(refusal);
    }
    // An assignee named by display name is found among the tracker's people (#795).
    let mut found = String::new();
    if ["create", "edit"].contains(&asked.action.as_str()) {
        match people::resolve(&project, &mut asked).await {
            Ok(said) => found = said,
            Err(refusal) => return Outcome::Refused(refusal),
        }
    }
    let outcome = match asked.action.as_str() {
        "people" => people::people(daemon, &project, &asked).await,
        "me" => me::me(daemon, &project).await,
        "list" | "search" => listed(daemon, &project, &asked).await,
        "show" => match show(daemon, place, &project, &asked).await {
            Outcome::Done(text) => Outcome::Done(text + &events::subscriptions_text(daemon, agent)),
            other => other,
        },
        "types" => types(&project, &asked).await,
        "fields" => fields::fields(daemon, &project, &asked).await,
        "link_types" => links::types(&project).await,
        "sprints" => sprints::listed(&project, &asked).await,
        "milestones" => milestones::listed(&project, &asked).await,
        "progress" => progress::said(daemon, &project).await,
        "milestone_create" | "milestone_edit" => {
            let written = match asked.action.as_str() {
                "milestone_create" => milestones::create(&project, &asked).await,
                _ => milestones::edit(&project, &asked).await,
            };
            // A ticket's milestone, and what a list says of it, may be changed too.
            daemon.kept_tickets.drop_all();
            daemon.kept_searches.drop_all();
            written
        }
        "subscribe" => events::subscribe(daemon, agent, place, &project, &asked).await,
        "unsubscribe" => events::unsubscribe(daemon, agent, &project, &asked),
        "time_spent" => worklog::time_spent(daemon, agent),
        "worklogs" => worklogs::worklogs(daemon, &project, &asked).await,
        "create" => {
            let created = create(daemon, &project, &asked).await;
            daemon.kept_tickets.drop_all();
            daemon.kept_searches.drop_all();
            created
        }
        "comment" | "reply" | "edit" | "close" | "reopen" | "status" | "link" | "unlink"
        | "comment_edit" | "comment_delete" | "log_time" | "worklog_edit" | "worklog_delete" => {
            let key = match key_of(daemon, place, &project, &asked) {
                Ok(key) => key,
                Err(refusal) => return refusal,
            };
            let written = match asked.action.as_str() {
                "status" => status(daemon, &project, &asked, &key).await,
                "log_time" => worklog::log_time(daemon, &project, &asked, &key).await,
                "worklog_edit" | "worklog_delete" => {
                    worklog::change(daemon, &project, &asked, &key).await
                }
                "link" | "unlink" => links::link(&project, &asked, &key).await,
                "comment_edit" | "comment_delete" => {
                    links::comment(daemon, &project, &asked, &key).await
                }
                "reply" => replies::reply(daemon, &project, &asked, &key).await,
                _ => write(daemon, &project, &asked, &key).await,
            };
            daemon.kept_tickets.drop_all();
            daemon.kept_searches.drop_all();
            let in_part = asked.in_part.load(std::sync::atomic::Ordering::Relaxed);
            if matches!(written, Outcome::Done(_)) && !in_part {
                record_changes(daemon, &project, agent, &asked, &key);
            }
            written
        }
        action => Outcome::Refused(format!(
            "refused: tickets has no action {action:?}: its actions are {}",
            crate::gate::TICKET_ACTIONS
        )),
    };
    match outcome {
        Outcome::Done(text) => Outcome::Done(text + &found),
        other => other,
    }
}

/// The changes a `tickets` call made, once the tracker took it, for the rounds to say they were an
/// agent's (`posts::record_change`): a closing, a reopening, a status, and the assignees put on or
/// taken off a GitHub issue. A Jira assignee is named by an account, which no event names back:
/// that change stays the tracker's to say.
fn record_changes(daemon: &Daemon, project: &Project, agent: &str, asked: &TicketsCall, key: &Key) {
    let Some((repository, item)) = events::item_of(project, key) else {
        return;
    };
    let source = match key {
        Key::Issue(_) => "github",
        Key::Jira(_) => "jira",
    };
    let mut whats = Vec::new();
    match asked.action.as_str() {
        "close" => whats.push(crate::who::CLOSED.to_owned()),
        "reopen" => whats.push("state:open".to_owned()),
        "status" => whats.extend(
            asked
                .status
                .as_ref()
                .map(|status| format!("status:{status}")),
        ),
        "edit" if source == "github" => {
            let named = |list: &Option<Vec<String>>, sign: char| -> Vec<String> {
                list.iter()
                    .flatten()
                    .map(|login| format!("assignees:{sign}{}", login.trim_start_matches('@')))
                    .collect()
            };
            whats.extend(named(&asked.assignees, '+'));
            whats.extend(named(&asked.remove_assignees, '-'));
        }
        _ => {}
    }
    let on = (
        project.name.as_str(),
        source,
        repository.as_str(),
        item.as_str(),
    );
    for what in whats {
        crate::posts::record_change(daemon, on, agent, &what);
    }
}

/// How many tickets one list asks for: more than a project keeps open, said when reached.
const LISTED: usize = 200;

/// A ticket of a list.
#[derive(Clone)]
struct Listed {
    reference: String,
    state: String,
    title: String,
    labels: Vec<String>,
    assignees: Vec<String>,
    /// The title of its milestone, on GitHub.
    milestone: Option<String>,
    url: Option<String>,
    /// A Jira search with `detail: full`: the ticket as `view` read it, its comments and links, or
    /// why it could not be read.
    detail: Option<Result<Ticket, String>>,
}

/// `tickets list` and `tickets search`: every ticket of a state, by label, assignee and, for a
/// search, words, in one call.
async fn listed(daemon: &Daemon, project: &Project, asked: &TicketsCall) -> Outcome {
    let state = asked.state.as_deref().unwrap_or("open");
    if !["open", "closed", "all"].contains(&state) {
        return Outcome::Refused(format!(
            "refused: tickets has no state {state:?}: its states are open (the default), closed \
             and all"
        ));
    }
    let search = asked.action == "search";
    // What only a search reads, when it says something.
    fn given(search: bool, text: Option<&str>) -> Option<&str> {
        text.map(str::trim).filter(|t| search && !t.is_empty())
    }
    // Silently ignored, they would let a list pass for a filtered one.
    for (name, text) in [("jql", &asked.jql), ("in_comments", &asked.in_comments)] {
        if !search && text.as_deref().is_some_and(|t| !t.trim().is_empty()) {
            return Outcome::Refused(format!(
                "refused: {name} is search's: ask a search, a list takes state, label, assignee \
                 and updated_within"
            ));
        }
    }
    let query = given(search, asked.query.as_deref());
    let in_comments = given(search, asked.in_comments.as_deref());
    let asked_jql = given(search, asked.jql.as_deref());
    if search && query.is_none() && in_comments.is_none() && asked_jql.is_none() {
        return Outcome::Refused(
            "refused: tickets search needs query, the words to find (or, on Jira, in_comments or \
             jql); list takes none"
                .into(),
        );
    }
    if let Some(days) = asked.updated_within
        && !(1..=365).contains(&days)
    {
        return Outcome::Refused(format!(
            "refused: tickets takes an updated_within of 1 to 365 days, not {days}"
        ));
    }
    // Not `full_detail`: a list has always ignored a detail it does not know.
    let full = asked.detail.as_deref() == Some("full");
    if !search && (full || asked.limit.is_some()) {
        return Outcome::Refused(
            "refused: detail full and limit are search's, on Jira: a list is one line a ticket; \
             a search brings each ticket's comments and links, show reads one ticket"
                .into(),
        );
    }
    if let Some(limit) = asked.limit
        && !(1..=JIRA_ALL).contains(&limit)
    {
        return Outcome::Refused(format!(
            "refused: tickets takes a limit of 1 to {JIRA_ALL}, not {limit}"
        ));
    }
    let Some(tracker) = &project.tracker else {
        return Outcome::Refused(format!("refused: {NO_TRACKER}"));
    };
    if let ProjectTracker::Github { .. } = tracker
        && (full || asked.limit.is_some())
    {
        return Outcome::Refused(
            "refused: detail full and limit of a search are Jira's: on GitHub, search lists the \
             issues and show reads one with its comments"
                .into(),
        );
    }
    let jql_asked = match (tracker, asked_jql) {
        (_, None) => None,
        (ProjectTracker::Github { .. }, Some(_)) => {
            return Outcome::Refused(
                "refused: jql is Jira's: on GitHub, give the words in query (GitHub's search \
                 syntax, in the tracker's repository)"
                    .into(),
            );
        }
        (ProjectTracker::Jira { .. }, Some(text)) => match confined(text) {
            Ok(confined) => Some(confined),
            Err(why) => return Outcome::Refused(format!("refused: {why}")),
        },
    };
    if let ProjectTracker::Github { .. } = tracker {
        if in_comments.is_some() {
            return Outcome::Refused(
                "refused: in_comments is Jira's: on GitHub, query looks in the comments too".into(),
            );
        }
        if query.is_some_and(reaches) {
            return Outcome::Refused(
                "refused: tickets search looks in the tracker's repository only: its query \
                 cannot hold repo:, org:, user:, owner:, is:pr or type:pr; give the words alone"
                    .into(),
            );
        }
        // The flags are joined into GitHub's search query by `gh`: a value with a quote or a
        // colon could carry a qualifier of its own.
        if query.is_some() || asked.updated_within.is_some() {
            for (flag, value) in [
                ("label", asked.label.as_deref()),
                ("assignee", asked.assigned_to()),
            ] {
                if value.is_some_and(|v| v.contains(['"', ':'])) {
                    return Outcome::Refused(format!(
                        "refused: tickets search takes a {flag} without a quote or a colon: \
                         they could add a qualifier that leaves the tracker's repository"
                    ));
                }
            }
        }
    }
    // The milestone as the tracker names it: its title, whatever the agent gave.
    let mut version_in = None;
    let milestone = match (asked.milestone_named(), tracker) {
        (Some(named), ProjectTracker::Github { repository }) => {
            let found = match github_of(project, repository).await {
                Ok(forge) => milestones::resolved(&forge, named).await,
                Err(why) => Err(why),
            };
            match found {
                Ok(title) => Some(title),
                Err(why) => return Outcome::Refused(format!("refused: {why}")),
            }
        }
        // A Jira version, by its name: looked for in the project the call names, else in the
        // tracker's.
        (Some(named), ProjectTracker::Jira { .. }) => {
            match versions::resolved(project, named, asked.project.as_deref()).await {
                Ok((name, only)) => {
                    version_in = only;
                    Some(name)
                }
                Err(why) => return Outcome::Refused(format!("refused: {why}")),
            }
        }
        _ => None,
    };
    let filters = Filters {
        state,
        label: asked.label.as_deref(),
        assignee: asked.assigned_to(),
        query,
        updated_within: asked.updated_within,
        in_comments,
        jql: jql_asked,
        milestone: milestone.as_deref(),
        version_in: version_in.as_deref(),
        full,
        limit: asked.limit,
    };
    // What the items' rounds keep, once one read the tracker; the tracker itself before. A search
    // looks in the descriptions and comments, and a time in the tracker's dates, which the rounds
    // do not keep: they always ask the tracker.
    let cursor = daemon
        .read(|store| store.cursors(&project.name))
        .unwrap_or_default()
        .into_iter()
        .find(|c| c.kind == "ticket" && c.cursor.is_some())
        .filter(|_| !search && filters.updated_within.is_none() && filters.milestone.is_none());
    let found = match &cursor {
        Some(_) => Ok(Found(stored_tickets(daemon, project, &filters), 0, 0)),
        None if search => searched_again(daemon, project, tracker, &filters).await,
        None => asked_tracker(project, tracker, &filters).await,
    };
    let Found(tickets, left_out, nulls) = match found {
        Ok(found) => found,
        Err(why) => return Outcome::Failed(format!("the tickets could not be listed: {why}")),
    };
    let head = match state {
        "open" => "The open tickets",
        "closed" => "The closed tickets",
        _ => "All tickets",
    };
    // Every filter the list was asked with is said: a list filtered by a label must not read
    // like the whole list.
    let mut header = format!("{head} of {}", tracker.said());
    if let Some(label) = filters.label {
        header.push_str(&format!(" labelled {label}"));
    }
    if let Some(assignee) = filters.assignee {
        header.push_str(&format!(", assigned to {assignee}"));
    }
    if let Some(milestone) = filters.milestone {
        header.push_str(&format!(", in milestone {}", masked(milestone)));
    }
    if let Some(days) = filters.updated_within {
        header.push_str(&format!(", updated in the last {days} days"));
    }
    if let Some(query) = query {
        header.push_str(&format!(
            " matching {query:?} in the titles, descriptions and comments"
        ));
    }
    if let Some(words) = in_comments {
        header.push_str(&format!(" with {words:?} in their comments"));
    }
    if let Some(jql) = asked_jql {
        header.push_str(&format!(" found by the JQL {jql:?}"));
    }
    if filters.full {
        header.push_str(", with their comments and links");
    }
    let mut text = format!("{header}: {}", tickets.len());
    if let Some(cursor) = &cursor {
        text.push_str(&format!(
            " ({})",
            crate::items::as_of(cursor.cursor.unwrap_or_default())
        ));
        // A read cut at its bound: the stored tickets are not all of the tracker's.
        if let Some(note) = &cursor.note {
            text.push_str(&format!("; {note}"));
        }
        if let Some(problem) = &cursor.problem {
            text.push_str(&format!("; its last read failed: {problem}"));
        }
    }
    text.push('\n');
    for ticket in &tickets {
        if let Some(url) = &ticket.url {
            crate::web::shown(url, crate::web::Source::Link);
        }
        let mut line = format!("- {} {}: {}", ticket.reference, ticket.state, ticket.title);
        if !ticket.labels.is_empty() {
            line.push_str(&format!(" [{}]", ticket.labels.join(", ")));
        }
        if !ticket.assignees.is_empty() {
            line.push_str(&format!(" ({})", ticket.assignees.join(", ")));
        }
        if let Some(milestone) = &ticket.milestone {
            line.push_str(&format!(" milestone: {milestone}"));
        }
        if let Some(url) = &ticket.url {
            line.push_str(&format!("  {url}"));
        }
        text.push_str(&line);
        text.push('\n');
        match &ticket.detail {
            Some(Ok(read)) => text.push_str(&read.review_text()),
            Some(Err(why)) => text.push_str(&format!(
                "  (its comments and links could not be read: {why})\n"
            )),
            None => {}
        }
    }
    if filters.full && tickets.len() >= JIRA_ALL {
        text.push_str(&format!(
            "(the {JIRA_ALL} most recent: narrow the JQL, or give a limit)\n"
        ));
    } else if !filters.full && filters.limit.is_none() && tickets.len() >= LISTED {
        text.push_str(&format!(
            "(the newest {LISTED}: narrow with label, assignee or a search)\n"
        ));
    }
    // GitHub's count is not given: it would tell how many issues of other repositories matched.
    // Jira's filter is by site, not by hidden repositories.
    if left_out > 0 && matches!(tracker, ProjectTracker::Jira { .. }) {
        text.push_str(&format!(
            "({left_out} answered from another site or project than the tracker's are left out)\n"
        ));
    }
    if nulls > 0 {
        text.push_str(&format!(
            "({nulls} answered by acli as null, with nothing of them, are left out)\n"
        ));
    }
    // A worklog date alone matches the worklogs of anyone: the work items of others show too.
    if let Some(jql) = asked_jql
        && jql.to_lowercase().contains("worklogdate")
        && !restricts_worklog_author(jql)
    {
        text.push_str(
            "(the JQL uses worklogDate without a worklogAuthor = or in: it matched anyone's \
             worklogs on those days, not only the user's; tickets worklogs gives the user's own \
             time with its durations)\n",
        );
    }
    text.push_str("tickets {\"action\": \"show\", \"ticket\": …} reads one.");
    Outcome::Done(text)
}

/// Whether a JQL keeps to some worklog authors: `worklogAuthor` followed by `=` or `in`. Not `!=`
/// nor `not in`, which leave everyone else's worklogs in.
fn restricts_worklog_author(jql: &str) -> bool {
    let lower = jql.to_lowercase();
    let mut rest = lower.as_str();
    while let Some(at) = rest.find("worklogauthor") {
        rest = &rest[at + "worklogauthor".len()..];
        let after = rest.trim_start();
        let word_end = after
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(after.len());
        if after.starts_with('=') || &after[..word_end] == "in" {
            return true;
        }
    }
    false
}

/// The tickets the items' rounds keep, as a list keeps them: by state, label and assignee, the
/// most recently changed first.
fn stored_tickets(daemon: &Daemon, project: &Project, filters: &Filters<'_>) -> Vec<Listed> {
    let kind = flottille_core::item::Filter {
        kind: Some("ticket".into()),
        ..Default::default()
    };
    let named = |names: &[String], asked: Option<&str>| {
        asked.is_none_or(|asked| names.iter().any(|n| n.eq_ignore_ascii_case(asked)))
    };
    daemon
        .read(|store| store.items(&project.name, &kind))
        .unwrap_or_default()
        .into_iter()
        .filter(|item| filters.state == "all" || item.state == filters.state)
        .filter(|item| named(&item.labels, filters.label))
        .filter(|item| named(&item.assignees, filters.assignee))
        .take(LISTED)
        .map(|item| Listed {
            reference: match item.repository.is_empty() {
                true => item.key.clone(),
                false => format!("#{}", item.key),
            },
            state: item.details["status"]
                .as_str()
                .map_or_else(|| item.state.clone(), str::to_owned),
            title: item.title,
            labels: item.labels,
            assignees: item.assignees,
            milestone: item.details["milestone"].as_str().map(str::to_owned),
            url: item.url,
            detail: None,
        })
        .collect()
}

/// The qualifiers of GitHub's search that reach beyond the tracker's repository, or to pull
/// requests, refused in a search's query.
const REACHING: [&str; 6] = ["repo:", "org:", "user:", "owner:", "is:pr", "type:pr"];

/// Whether a word of the query starts with one of them: at its start, or after a space, an
/// opening parenthesis or `-`, which is where GitHub reads a qualifier.
fn reaches(query: &str) -> bool {
    let lower = query.to_lowercase();
    let mut word_start = true;
    for (at, c) in lower.char_indices() {
        if word_start && REACHING.iter().any(|q| lower[at..].starts_with(q)) {
            return true;
        }
        word_start = c.is_whitespace() || c == '(' || c == '-';
    }
    false
}

/// What a list keeps.
struct Filters<'a> {
    state: &'a str,
    label: Option<&'a str>,
    assignee: Option<&'a str>,
    query: Option<&'a str>,
    updated_within: Option<u64>,
    in_comments: Option<&'a str>,
    jql: Option<Confined>,
    /// The title of the GitHub milestone, or the name of the Jira version, whose tickets are kept.
    milestone: Option<&'a str>,
    /// Jira: the project whose version it is, when the call named one: another project's version
    /// of the same name is not kept.
    version_in: Option<&'a str>,
    /// `search` on Jira, `detail: full`: each ticket with its comments and links, every page read.
    full: bool,
    /// `search` on Jira: at most that many tickets.
    limit: Option<usize>,
}

/// What a list found on the tracker: its tickets, how many were answered from another site, and
/// how many `acli` answered as `null`.
#[derive(Clone)]
pub struct Found(Vec<Listed>, usize, usize);

/// The tracker's list.
async fn asked_tracker(
    project: &Project,
    tracker: &ProjectTracker,
    filters: &Filters<'_>,
) -> Result<Found, String> {
    match tracker {
        ProjectTracker::Github { repository } => {
            let forge = github_of(project, repository).await?;
            let (tickets, left_out) = list_issues(&forge, filters).await?;
            Ok(Found(tickets, left_out, 0))
        }
        ProjectTracker::Jira { site, projects, .. } => list_work_items(site, projects, filters)
            .await
            .map(|(tickets, left_out, nulls)| Found(tickets, left_out, nulls)),
    }
}

/// A search of the tracker, or what the same search found in the last 30 s; a write forgets them
/// all.
async fn searched_again(
    daemon: &Daemon,
    project: &Project,
    tracker: &ProjectTracker,
    filters: &Filters<'_>,
) -> Result<Found, String> {
    let kept = json!([
        project.name,
        filters.state,
        filters.label,
        filters.assignee,
        filters.query,
        filters.updated_within,
        filters.in_comments,
        filters.jql.as_ref().map(|jql| (&jql.clause, &jql.order)),
        filters.milestone,
        filters.version_in,
        filters.full,
        filters.limit,
    ])
    .to_string();
    if let Some((found, _)) = daemon.kept_searches.get(&kept) {
        Reads::from_cache();
        return Ok(found);
    }
    let generation = daemon.kept_searches.generation();
    let found = asked_tracker(project, tracker, filters).await?;
    daemon.kept_searches.put(kept, found.clone(), generation);
    Ok(found)
}

/// An agent's JQL, cut in two: what it asks, put between parentheses after the tracker's
/// projects, and its `ORDER BY`, kept at the end.
struct Confined {
    clause: String,
    order: Option<String>,
}

/// The agent's JQL confined to the tracker's projects (`project in (…) AND (<jql>)`), or why it
/// cannot be: read outside its quoted texts, it must close no parenthesis it did not open, leave
/// none open and no quote either, hold no backslash (Jira reads `\)` as text, which would hide a
/// parenthesis from this count), and name only fields after its `ORDER BY`.
fn confined(jql: &str) -> Result<Confined, String> {
    let mut depth = 0usize;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    let mut order_at = None;
    for (at, c) in jql.char_indices() {
        if let Some(open) = quote {
            match c {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                c if c == open => quote = None,
                _ => {}
            }
            continue;
        }
        match c {
            '"' | '\'' => quote = Some(c),
            '\\' => {
                return Err(
                    "the jql holds a backslash outside a quoted text: quote the text instead"
                        .into(),
                );
            }
            '(' => depth += 1,
            ')' if depth == 0 => {
                return Err(
                    "the jql closes a parenthesis it did not open: it is put in parentheses \
                     after the tracker's projects, and must stay in them"
                        .into(),
                );
            }
            ')' => depth -= 1,
            _ if depth == 0 && order_by(jql, at) => {
                order_at = Some(at);
                break;
            }
            _ => {}
        }
    }
    if quote.is_some() {
        return Err("the jql leaves a quote open".into());
    }
    if depth > 0 {
        return Err("the jql leaves a parenthesis open".into());
    }
    let (clause, order) = match order_at {
        None => (jql.trim(), None),
        Some(at) => {
            // "order", the blanks, "by": what follows is the order.
            let rest = jql[at + 5..].trim_start()[2..].trim();
            let fields = |c: char| c.is_alphanumeric() || " \t\n,._[]-".contains(c);
            if rest.is_empty() || !rest.chars().all(fields) {
                return Err(
                    "after its ORDER BY, the jql takes field names without quotes (cf[N] for a \
                     custom field), commas, ASC and DESC only"
                        .into(),
                );
            }
            (jql[..at].trim(), Some(rest.to_owned()))
        }
    };
    Ok(Confined {
        clause: clause.to_owned(),
        order,
    })
}

/// Whether `ORDER BY`, in any case, begins at `at` as words of their own.
fn order_by(jql: &str, at: usize) -> bool {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    if jql[..at].chars().next_back().is_some_and(word) {
        return false;
    }
    let Some(rest) = jql
        .get(at..at + 5)
        .filter(|w| w.eq_ignore_ascii_case("order"))
    else {
        return false;
    };
    let after = &jql[at + rest.len()..];
    let by = after.trim_start();
    by.len() < after.len()
        && by.get(..2).is_some_and(|w| w.eq_ignore_ascii_case("by"))
        && by[2..].chars().next().is_none_or(|c| !word(c))
}

/// `gh issue list` of the tracker's repository.
async fn list_issues(forge: &Forge, filters: &Filters<'_>) -> Result<(Vec<Listed>, usize), String> {
    forge::signed_in().await?;
    let repo = forge.gh_repository();
    let limit = LISTED.to_string();
    let mut args = vec![
        "issue",
        "list",
        "-R",
        &repo,
        "--state",
        filters.state,
        "--limit",
        &limit,
    ];
    // GitHub's search looks in the comments only when asked to; a time is its own qualifier.
    let mut search: Vec<String> = filters
        .query
        .map(|query| format!("{query} in:title,body,comments"))
        .into_iter()
        .collect();
    if let Some(days) = filters.updated_within {
        let since = now_ms().saturating_sub(days * 86_400_000);
        search.push(format!(
            "updated:>={}",
            crate::session_read::shown_date(since)
        ));
    }
    let search = search.join(" ");
    for (flag, value) in [
        ("--label", filters.label),
        ("--assignee", filters.assignee),
        ("--search", Some(search.as_str()).filter(|s| !s.is_empty())),
    ] {
        if let Some(value) = value {
            args.extend([flag, value]);
        }
    }
    if let Some(milestone) = filters.milestone {
        args.extend(["--milestone", milestone]);
    }
    args.extend([
        "--json",
        "number,title,state,labels,assignees,milestone,url",
    ]);
    let issues = forge::gh_json(&args).await?;
    let names = |list: &Value, key: &str| -> Vec<String> {
        list.as_array()
            .into_iter()
            .flatten()
            .map(|item| said(&item[key]))
            .filter(|name| !name.is_empty())
            .collect()
    };
    // Only the tracker's repository's issues are kept, whatever `gh` answered.
    let ours = format!("https://{repo}/issues/").to_lowercase();
    let all = issues.as_array().cloned().unwrap_or_default();
    let (kept, other): (Vec<Value>, Vec<Value>) = all.into_iter().partition(|issue| {
        issue["url"]
            .as_str()
            .is_some_and(|url| url.to_lowercase().starts_with(&ours))
    });
    let tickets = kept
        .iter()
        .filter_map(|issue| {
            Some(Listed {
                reference: format!("#{}", issue["number"].as_u64()?),
                state: said(&issue["state"]).to_lowercase(),
                title: said(&issue["title"]),
                labels: names(&issue["labels"], "name"),
                assignees: names(&issue["assignees"], "login"),
                milestone: Some(said(&issue["milestone"]["title"])).filter(|m| !m.is_empty()),
                url: issue["url"].as_str().map(masked),
                detail: None,
            })
        })
        .collect();
    Ok((tickets, other.len()))
}

/// A text as JQL quotes it.
fn jql_quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// The JQL of a list: the tracker's projects, the state as Jira's status category, and the
/// filters, each quoted; the agent's own JQL last, between parentheses, its order kept.
fn jql(projects: &[String], filters: &Filters<'_>) -> String {
    let projects: Vec<String> = projects.iter().map(|p| jql_quoted(p)).collect();
    let mut clauses = vec![format!("project in ({})", projects.join(", "))];
    match filters.state {
        "open" => clauses.push("statusCategory != Done".into()),
        "closed" => clauses.push("statusCategory = Done".into()),
        _ => {}
    }
    if let Some(label) = filters.label {
        clauses.push(format!("labels = {}", jql_quoted(label)));
    }
    if let Some(version) = filters.milestone {
        clauses.push(format!("fixVersion = {}", jql_quoted(version)));
        if let Some(project) = filters.version_in {
            clauses.push(format!("project = {}", jql_quoted(project)));
        }
    }
    if let Some(assignee) = filters.assignee {
        clauses.push(format!("assignee = {}", jql_quoted(assignee)));
    }
    if let Some(query) = filters.query {
        clauses.push(format!("text ~ {}", jql_quoted(query)));
    }
    if let Some(words) = filters.in_comments {
        clauses.push(format!("comment ~ {}", jql_quoted(words)));
    }
    if let Some(days) = filters.updated_within {
        clauses.push(format!("updated >= \"-{days}d\""));
    }
    let mut order = "created DESC";
    if let Some(jql) = &filters.jql {
        if !jql.clause.is_empty() {
            clauses.push(format!("({})", jql.clause));
        }
        order = jql.order.as_deref().unwrap_or(order);
    }
    format!("{} ORDER BY {order}", clauses.join(" AND "))
}

/// `acli jira workitem search` on the tracker's projects, once `acli` is checked to be signed in
/// to the tracker's site. An item whose `self` names another site, or cannot be read, is left
/// out and counted; one that has no `self` is kept. Those answered `null` are counted apart.
async fn list_work_items(
    site: &str,
    projects: &[String],
    filters: &Filters<'_>,
) -> Result<(Vec<Listed>, usize, usize), String> {
    jira_site(site, "read").await?;
    let query = jql(projects, filters);
    // A review reads the comments and the links, from every page, unless a limit stops it.
    let limit = filters
        .limit
        .unwrap_or(if filters.full { JIRA_ALL } else { LISTED })
        .to_string();
    // The fields a search may ask are the five of a list (`acli` refuses others, see
    // `docs/tickets.md`): a review's comments and links are read with each ticket's `view`.
    let mut args = vec![
        "jira",
        "workitem",
        "search",
        "--jql",
        &query,
        "--fields",
        "key,summary,status,assignee,labels",
        "--json",
    ];
    if filters.full {
        args.push("--paginate");
    }
    args.extend(["--limit", &limit]);
    let (ok, stdout, stderr) = match acli(&args).await {
        Ok(output) => output,
        Err(Gh::Missing) => return Err("Flottille cannot find acli".into()),
        Err(Gh::Failed(why) | Gh::Cut(why)) => {
            return Err(format!("acli jira workitem search: {why}"));
        }
    };
    if !ok {
        let said = stderr.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
        return Err(format!(
            "acli jira workitem search failed: {}",
            masked_cut(said, 300)
        ));
    }
    let found: Value = serde_json::from_str(&stdout)
        .map_err(|error| format!("acli jira workitem search answered what is not JSON: {error}"))?;
    // Assumed: the items as an array, or under `issues` as Jira's REST search gives them.
    let (items, nulls) = searched(&found)?;
    let mut left_out = 0;
    let mut tickets = Vec::new();
    for item in &items {
        // Only an item with no `self` at all is kept: the search was of the signed-in site's
        // projects. One that has a `self` naming another site, or that cannot be read, is not.
        let unlinked = item.get("self").is_none_or(Value::is_null);
        if !unlinked && site_of(item).is_none_or(|from| !answered_by(item, &from, site)) {
            left_out += 1;
            continue;
        }
        let fields = &item["fields"];
        let Some(key) = item["key"].as_str() else {
            continue;
        };
        // The JQL is confined to the projects, but what is answered is checked too: a lexer
        // that reads it otherwise than expected must not show another project.
        if !key
            .rsplit_once('-')
            .is_some_and(|(project, _)| projects.iter().any(|p| p.eq_ignore_ascii_case(project)))
        {
            left_out += 1;
            continue;
        }
        tickets.push(Listed {
            reference: masked(key),
            state: said(&fields["status"]["name"]),
            title: said(&fields["summary"]),
            labels: fields["labels"]
                .as_array()
                .into_iter()
                .flatten()
                .map(said)
                .collect(),
            assignees: Some(said(&fields["assignee"]["displayName"]))
                .filter(|name| !name.is_empty())
                .into_iter()
                .collect(),
            // The search asks no `fixVersions` (which fields it allows is not documented): what
            // the filter says is what every item found holds.
            milestone: versions::said_in(fields).or_else(|| filters.milestone.map(masked)),
            url: Some(format!("https://{site}/browse/{}", masked(key))),
            detail: None,
        });
    }
    if filters.full {
        // A few at a time: a review is a read of the user's own tickets, not a load on the site.
        let keys: Vec<String> = tickets.iter().map(|t| t.reference.clone()).collect();
        let mut read: Vec<Result<Value, String>> = Vec::with_capacity(keys.len());
        for some in keys.chunks(REVIEW_READS) {
            read.extend(
                futures::future::join_all(
                    some.iter()
                        .map(|key| async move { viewed(key, site, REVIEW_FIELDS).await }),
                )
                .await,
            );
        }
        for (ticket, item) in tickets.iter_mut().zip(read) {
            ticket.detail = Some(item.map(|item| work_item(&ticket.reference, &item, site)));
        }
    }
    Ok((tickets, left_out, nulls))
}

/// The ticket a call names, or the one its workspace (the agent's own, or the one named) is
/// linked to; a key of another tracker is refused.
fn key_of(
    daemon: &Daemon,
    place: &Place,
    project: &Project,
    asked: &TicketsCall,
) -> Result<Key, Outcome> {
    // A ticket named needs no workspace; without one, the workspace's own ticket is meant.
    let by_name = asked.ticket.is_some() && place.workspace.is_none() && asked.workspace.is_none();
    let linked = if by_name {
        None
    } else {
        let tool = format!("tickets {}", asked.action);
        let name = workspace_named(daemon, place, asked.workspace.as_deref(), &tool)?;
        match daemon.read(|store| store.workspace(&place.project, &name)) {
            Ok(Some(workspace)) => Some(workspace),
            Ok(None) => return Err(Outcome::Failed(format!("the workspace {name} is gone"))),
            Err(error) => return Err(Outcome::Failed(error.to_string())),
        }
    };
    match (
        &asked.ticket,
        linked.as_ref().and_then(|w| w.ticket.as_ref()),
    ) {
        (Some(text), _) | (None, Some(text)) => {
            accepted(project, text).map_err(|why| Outcome::Refused(format!("refused: {why}")))
        }
        (None, None) => Err(Outcome::Refused(format!(
            "refused: workspace {} is linked to no ticket: name one of the project's tracker, \
             or ask the user to link it",
            linked.map_or_else(String::new, |w| w.name)
        ))),
    }
}

/// `tickets show`: the ticket of the agent's own workspace, or another ticket of the same
/// tracker.
async fn show(
    daemon: &Arc<Daemon>,
    place: &Place,
    project: &Project,
    asked: &TicketsCall,
) -> Outcome {
    let full = match full_detail("tickets", asked.detail.as_deref()) {
        Ok(full) => full,
        Err(refusal) => return refusal,
    };
    let given = |text: &Option<String>| {
        text.as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
    };
    let (section, find) = (given(&asked.section), given(&asked.find));
    if section.is_some() && find.is_some() {
        return Outcome::Refused(
            "refused: tickets show takes section or find, one at a time".into(),
        );
    }
    let key = match key_of(daemon, place, project, asked) {
        Ok(key) => key,
        Err(refusal) => return refusal,
    };
    // A round of the project running stores a read of its own; none starts during this one.
    let held = crate::items::held_now(daemon, &project.name);
    // `detail: full` and `fresh` read again, and keep what they read for the next show.
    let (read, age) = read_or_kept(daemon, project, &key, full || asked.fresh).await;
    match read {
        Ok(mut ticket) => {
            if held.is_some() && age.is_none() {
                events::remember(daemon, project, &key, &ticket);
            }
            if let Some(said) = described(&ticket, section.as_deref(), find.as_deref()) {
                return said;
            }
            // A description longer than one answer, or cut, is said with its outline first.
            let whole = &ticket.description_whole;
            let outline = (whole.chars().count() > crate::results::page_room(&daemon.paths)
                || *whole != ticket.description)
                .then(|| parts::outline(whole, &ticket.reference));
            // The threads are Jira's REST read (its `parentId`): drawn when the project has its
            // entry, and said when they could not be read.
            let unthreaded = match full {
                true => replies::threaded(daemon, project, &key, &mut ticket).await,
                false => None,
            };
            let text = ticket.text_with(full, asked.ticket.as_deref(), age, outline);
            Outcome::Done(match unthreaded {
                Some(why) => {
                    format!("{text}\n(The replies are not told from the comments: {why})\n")
                }
                None => text,
            })
        }
        Err(problem) => Outcome::Failed(format!(
            "the ticket {} could not be read: {problem}",
            key.text()
        )),
    }
}

/// What `show` with `section` or `find` answers: that section of the ticket's description, or the
/// passages that hold those words; none for a show of the whole ticket.
fn described(ticket: &Ticket, section: Option<&str>, find: Option<&str>) -> Option<Outcome> {
    let said = match (section, find) {
        (Some(name), _) => match parts::section(&ticket.description_whole, name) {
            Ok(text) => format!(
                "The section \"{}\" of the description:\n\n{text}\n",
                masked(name)
            ),
            Err(why) => return Some(Outcome::Refused(format!("refused: {why}"))),
        },
        (None, Some(words)) => parts::find(&ticket.description_whole, words),
        (None, None) => return None,
    };
    if !ticket.description_by_agent {
        crate::web::shown(&said, crate::web::Source::Link);
    }
    Some(Outcome::Done(format!(
        "Ticket {}: {}\n{said}",
        ticket.reference, ticket.title
    )))
}

/// The GitHub repository of the project's tracker, for a write: a Jira one writes through `acli`.
async fn issues_of(project: &Project) -> Result<Forge, Outcome> {
    match &project.tracker {
        Some(ProjectTracker::Github { repository }) => github_of(project, repository)
            .await
            .map_err(|why| Outcome::Refused(format!("refused: {why}; nothing was written"))),
        Some(ProjectTracker::Jira { .. }) => unreachable!("a Jira tracker writes through acli"),
        None => Err(Outcome::Refused(format!("refused: {NO_TRACKER}"))),
    }
}

/// `tickets create`: a new issue of the tracker's repository, or a work item of one of its Jira
/// projects.
async fn create(daemon: &Daemon, project: &Project, asked: &TicketsCall) -> Outcome {
    let Some(title) = asked.title.as_deref().filter(|t| !t.trim().is_empty()) else {
        return Outcome::Refused("refused: tickets create needs title".into());
    };
    if let Some(tracker @ ProjectTracker::Jira { site, projects, .. }) = &project.tracker {
        return create_work_item(
            daemon,
            project,
            (&project.name, tracker),
            (site, projects),
            title,
            asked,
        )
        .await;
    }
    let forge = match issues_of(project).await {
        Ok(forge) => forge,
        Err(refusal) => return refusal,
    };
    if let Err(problem) = forge::signed_in_to_write().await {
        return Outcome::Failed(problem);
    }
    let milestone = match milestones::chosen(&forge, asked.milestone_named()).await {
        Ok(milestone) => milestone,
        Err(refusal) => return refusal,
    };
    let repo = forge.gh_repository();
    let body = asked.body.as_deref().unwrap_or_default();
    let mut args = vec![
        "issue", "create", "-R", &repo, "--title", title, "--body", body,
    ];
    let labels = named(&asked.labels);
    for label in &labels {
        args.extend(["--label", label.as_str()]);
    }
    if let Some(milestone) = &milestone {
        args.extend(["--milestone", milestone.as_str()]);
    }
    let since = cut_writes::since();
    let written = forge::gh_write(&args).await;
    let read = Box::pin(forge::read_back::issue(&forge, title, since));
    let look = look_for(title, &forge.slug());
    match settled(written, ("the ticket was created", &look), read).await {
        Ok((said, note)) => {
            // `gh` prints the new issue's link, which ends with its number.
            let number = said.trim().rsplit('/').next().unwrap_or_default();
            if let (Ok(number), false) = (number.parse::<u64>(), body.trim().is_empty())
                && let Some((repository, key)) = events::item_of(project, &Key::Issue(number))
            {
                let on = (
                    project.name.as_str(),
                    "github",
                    repository.as_str(),
                    key.as_str(),
                );
                crate::posts::record_body(daemon, on, body);
            }
            Outcome::Done(format!(
                "{note}The ticket was opened in {}: {}",
                forge.slug(),
                said.trim()
            ))
        }
        Err(why) => why.into(),
    }
}

/// What to look for when it is not known whether a ticket titled `title` was created in `place`.
fn look_for(title: &str, place: &str) -> String {
    format!(
        "look for one titled {:?} in {place}",
        masked_cut(title, 200)
    )
}

/// `tickets comment`, `edit`, `close`, `reopen` and `status` of an issue or a work item.
async fn write(daemon: &Daemon, project: &Project, asked: &TicketsCall, key: &Key) -> Outcome {
    let action = asked.action.as_str();
    let part = match asked.part() {
        Ok(part) => part,
        Err(why) => return Outcome::Refused(why),
    };
    // A section's new text is its part's, never the whole description. Given empty, an edit's body
    // empties the description; a comment has none to say.
    let body = match asked.body.as_deref().filter(|_| part.is_none()) {
        Some(body) if !body.trim().is_empty() => Some(body),
        given => given.map(|_| "").filter(|_| action == "edit"),
    };
    let title = asked.title.as_deref();
    // `me` is the user, `gh`'s `@me` as `acli`'s.
    let people = |list: &'_ Option<Vec<String>>| -> Vec<String> {
        named(list)
            .into_iter()
            .map(|name| acli_assignee(&name).to_owned())
            .collect()
    };
    let flagged = [
        ("--add-label", named(&asked.labels)),
        ("--remove-label", named(&asked.remove_labels)),
        ("--add-assignee", people(&asked.assignees)),
        ("--remove-assignee", people(&asked.remove_assignees)),
    ];
    match (action, body, title) {
        ("comment", None, _) => {
            return Outcome::Refused("refused: tickets comment needs body, the comment".into());
        }
        ("edit", None, None)
            if part.is_none()
                && flagged.iter().all(|(_, names)| names.is_empty())
                && asked.milestone_named().is_none()
                && !asked.remove_milestone
                && asked.fields_given().is_none()
                && asked.parent.as_deref().is_none_or(|parent| parent.trim().is_empty())
                // `null` takes a Jira assignee away; GitHub's are `assignees`.
                && !(matches!(key, Key::Jira(_)) && asked.assignment().is_some()) =>
        {
            // Fields are Jira's.
            let what = match key {
                Key::Jira(_) => "title, body, labels, assignees, milestone, parent or fields",
                Key::Issue(_) => "title, body, labels, assignees or milestone",
            };
            return Outcome::Refused(format!("refused: tickets edit needs {what}: what changes"));
        }
        _ => {}
    }
    let Key::Issue(number) = key else {
        let Some(ProjectTracker::Jira { site, .. }) = &project.tracker else {
            unreachable!("a key the tracker accepts");
        };
        let on = events::item_of(project, key).unwrap_or_default();
        let on = (project.name.as_str(), "jira", on.0.as_str(), on.1.as_str());
        let labels = [
            ("--labels", flagged[0].1.join(",")),
            ("--remove-labels", flagged[1].1.join(",")),
        ];
        return write_work_item(daemon, project, on, site, asked, (body, title), &labels).await;
    };
    let forge = match issues_of(project).await {
        Ok(forge) => forge,
        Err(refusal) => return refusal,
    };
    if let Err(problem) = forge::signed_in_to_write().await {
        return Outcome::Failed(problem);
    }
    let milestone = match milestones::chosen(&forge, asked.milestone_named()).await {
        Ok(milestone) => milestone,
        Err(refusal) => return refusal,
    };
    let repo = forge.gh_repository();
    // The issue's body as GitHub holds it, with the part changed.
    let edited = match &part {
        Some(part) => match Box::pin(held_description(project, key))
            .await
            .and_then(|held| held.edited(part))
        {
            Ok((parts::Document::Markdown(text), _)) => Some(text),
            Ok((parts::Document::Adf(_), _)) => unreachable!("a GitHub issue's body is Markdown"),
            Err(why) => return Outcome::Failed(why),
        },
        None => None,
    };
    let number = number.to_string();
    let mut args = vec!["issue", action, &number, "-R", &repo];
    // `gh issue comment` takes no title, and the gate refused one there.
    if let Some(title) = title.filter(|_| action == "edit") {
        args.extend(["--title", title]);
    }
    if let Some(body) = body.filter(|_| action == "comment" || action == "edit") {
        args.extend(["--body", body]);
    }
    if let Some(edited) = &edited {
        args.extend(["--body", edited.as_str()]);
    }
    if action == "edit" {
        for (flag, names) in &flagged {
            for name in names {
                args.extend([*flag, name.as_str()]);
            }
        }
        if let Some(milestone) = &milestone {
            args.extend(["--milestone", milestone.as_str()]);
        }
        if asked.remove_milestone {
            args.push("--remove-milestone");
        }
    }
    let reason = asked.reason.as_deref().filter(|_| action == "close");
    if let Some(reason) = reason {
        args.extend(["--reason", reason]);
    }
    let slug = forge.slug();
    let (repository, item) = events::item_of(project, key).unwrap_or_default();
    let record = (
        project.name.as_str(),
        "github",
        repository.as_str(),
        item.as_str(),
    );
    let recorded = crate::posts::Recorded::of(daemon, record);
    let since = cut_writes::since();
    let written = forge::gh_write(&args)
        .await
        .map(|said| crate::posts::comment_id_in(&said));
    let read = Box::pin(async {
        let on = ("issue", number.as_str());
        let done = match action {
            "comment" => {
                let body = body.unwrap_or_default();
                let before = Before {
                    recorded: &recorded,
                    since,
                    posted: 0,
                };
                return forge::read_back::comment(&forge, on, body, before).await;
            }
            "edit" => {
                let milestone = match asked.remove_milestone {
                    true => Some(None),
                    false => milestone.as_deref().map(Some),
                };
                let edit = forge::read_back::Edit {
                    title,
                    body: edited.as_deref().or(body),
                    labels: (&flagged[0].1, &flagged[1].1),
                    people: (&flagged[2].1, &flagged[3].1),
                    milestone,
                    ..Default::default()
                };
                forge::read_back::edited(&forge, on, edit).await?
            }
            _ => {
                let state = forge::read_back::state(&forge, on).await?;
                let wanted = if action == "close" { "closed" } else { "open" };
                Back::as_asked(&[("its state", Some(state == wanted))])
            }
        };
        Ok(done.map(|()| None))
    });
    let what = match action {
        "comment" => format!("the comment was posted on #{number} of {slug}"),
        "edit" => format!("#{number} of {slug} was changed"),
        "close" => format!("#{number} of {slug} was closed"),
        _ => format!("#{number} of {slug} was reopened"),
    };
    let look = "read it with tickets show, fresh,";
    // `gh issue edit` changes the labels, the assignees and the rest each by a request of its own.
    let requests = [
        title.is_some()
            || body.is_some()
            || edited.is_some()
            || milestone.is_some()
            || asked.remove_milestone,
        !flagged[0].1.is_empty(),
        !flagged[1].1.is_empty(),
        !flagged[2].1.is_empty() || !flagged[3].1.is_empty(),
    ];
    let several = action == "edit" && requests.into_iter().filter(|asked| *asked).count() > 1;
    match settled_in_steps(written, several, (&what, look), read).await {
        Ok((id, note)) => {
            match (action, body) {
                ("comment", Some(body)) => {
                    if id.is_some() || !asked.by_id_only {
                        crate::posts::record_comment(daemon, record, id, body);
                    }
                }
                ("edit", Some(body)) => crate::posts::record_body(daemon, record, body),
                _ => {}
            }
            let done = match action {
                "comment" => format!("The comment was posted on #{number} of {slug}."),
                "edit" => {
                    let emptied = body.filter(|body| body.is_empty());
                    let end = emptied.map_or(String::new(), |_| crate::given::emptied(None));
                    format!("#{number} of {slug} was changed.{end}")
                }
                "close" => match reason {
                    Some(reason) => format!("#{number} of {slug} was closed as {reason}."),
                    None => format!("#{number} of {slug} was closed."),
                },
                _ => format!("#{number} of {slug} was reopened."),
            };
            Outcome::Done(note + &done)
        }
        Err(why) => {
            let in_part = matches!(why, Undone::Part(_));
            asked
                .in_part
                .store(in_part, std::sync::atomic::Ordering::Relaxed);
            why.into()
        }
    }
}

/// A write another part of Flottille makes at the user's gesture (a spec written to its ticket, a
/// comment the user posts): the same write as the agents' `tickets`, recorded the same way, so that
/// there is one path to a tracker. What it answers, or why nothing was written.
async fn written_for_user(
    daemon: &Daemon,
    project: &Project,
    args: Value,
) -> Result<String, Undone> {
    if let Some(refusal) = unwritable(project, keyed(daemon, project), &args) {
        return Err(refusal.into());
    }
    let mut asked: TicketsCall = serde_json::from_value(args).map_err(|error| error.to_string())?;
    asked.by_id_only = true;
    let outcome = match &asked.ticket {
        None => create(daemon, project, &asked).await,
        Some(ticket) => {
            let key = accepted(project, ticket)?;
            write(daemon, project, &asked, &key).await
        }
    };
    match outcome {
        Outcome::Done(said) => Ok(said),
        Outcome::Unknown(why) => Err(Undone::Unknown(why)),
        Outcome::Refused(why)
        | Outcome::Invalid(why)
        | Outcome::Failed(why)
        | Outcome::Held(why) => Err(Undone::Failed(why)),
    }
}

/// Writes `body` as the ticket's description.
pub(crate) async fn edit_description(
    daemon: &Daemon,
    project: &Project,
    key: &Key,
    body: &str,
) -> Result<(), Undone> {
    let args = json!({"action": "edit", "ticket": key.text(), "body": body});
    written_for_user(daemon, project, args).await.map(drop)
}

/// Posts `body` as a comment of the ticket.
pub(crate) async fn post_comment(
    daemon: &Daemon,
    project: &Project,
    key: &Key,
    body: &str,
) -> Result<(), Undone> {
    let args = json!({"action": "comment", "ticket": key.text(), "body": body});
    written_for_user(daemon, project, args).await.map(drop)
}

/// Why `body` cannot be a comment of the ticket, before anyone is asked: what [`post_comment`]
/// would refuse.
pub(crate) fn uncommentable(
    daemon: &Daemon,
    project: &Project,
    key: &Key,
    body: &str,
) -> Option<String> {
    let args = json!({"action": "comment", "ticket": key.text(), "body": body});
    let why = unwritable(project, keyed(daemon, project), &args)?;
    Some(why.strip_prefix("refused: ").unwrap_or(&why).to_owned())
}

/// Creates a ticket of the tracker (its only Jira project), and says which.
pub(crate) async fn create_ticket(
    daemon: &Daemon,
    project: &Project,
    title: &str,
    body: &str,
) -> Result<Key, Undone> {
    let args = json!({"action": "create", "title": title, "body": body});
    let said = written_for_user(daemon, project, args)
        .await
        .map_err(|why| why.failed_as(|why| format!("no ticket was created: {why}")))?;
    // Both trackers' answers end with the new ticket's link, whose last part is its key.
    let last = said.trim().rsplit('/').next().unwrap_or_default();
    accepted(project, last).map_err(|_| {
        Undone::Failed(
            "a ticket was opened but its key could not be read: link it with `spec link`".into(),
        )
    })
}

/// `acli <args>` for a write, or a search a write needs: what it printed, or why it failed,
/// masked.
async fn acli_run(args: &[&str]) -> Result<String, String> {
    acli_write(args).await.map_err(Unwritten::of_a_read)
}

/// `acli_run` for a call that writes: one that was cut is told from one Jira refused.
async fn acli_write(args: &[&str]) -> Result<String, Unwritten> {
    let shown = format!("acli {}", args[..3].join(" "));
    cut_writes::answered(&shown, acli(args).await, "Flottille cannot find acli")
}

/// The work item titled `title` the signed-in user created in `project` since, for a creation that
/// was cut (`cut_writes`), as `acli` answers a creation (`{"key": …}`). Jira is asked for those of
/// the last minutes, and each one's own time says whether it is the call's.
async fn created_since(
    site: &str,
    project: &str,
    title: &str,
    since: u64,
) -> Result<Back<String>, String> {
    let minutes = now_ms().saturating_sub(since).div_ceil(60_000).max(1);
    let query = format!(
        "project = {} AND creator = currentUser() AND created >= \"-{minutes}m\" ORDER BY created \
         DESC",
        jql_quoted(project)
    );
    let (items, _) = jira_search(&query, "key,summary").await?;
    let titled = items.iter().filter(|item| {
        let summary = item["fields"]["summary"].as_str().unwrap_or_default();
        cut_writes::same_text(summary, title)
    });
    let mut found = Vec::new();
    for key in titled.filter_map(|item| item["key"].as_str()) {
        let item = viewed(key, site, "*navigable").await?;
        found.push(Candidate {
            name: masked(&format!("https://{site}/browse/{key}")),
            at: item["fields"]["created"].as_str().and_then(jira_ms),
            made: json!({"key": key}).to_string(),
        });
    }
    let none = "no work item of that title created since was found";
    Ok(Back::since(found, (since, 0), none))
}

/// A time as Jira writes it, in milliseconds since 1970.
fn jira_ms(text: &str) -> Option<u64> {
    let at = worklogs::started_of(text)?.as_millisecond();
    u64::try_from(at).ok()
}

/// Whether the assignee a work item's `fields` hold is `who` (nobody for none): none when it
/// cannot be told (`@me`, an email the site does not show).
fn assigned_as_asked(fields: &Value, who: Option<&str>) -> Option<bool> {
    let held = &fields["assignee"];
    let is = |key: &str, who: &str| {
        held[key]
            .as_str()
            .map(|held| held.eq_ignore_ascii_case(who))
    };
    match who {
        None => Some(held.is_null()),
        Some(_) if held.is_null() => Some(false),
        Some("@me") => None,
        Some(who) if who.contains('@') => is("emailAddress", who),
        Some(who) => is("accountId", who),
    }
}

/// Whether the work item `key` now holds what an `edit` through `acli` asked, for one that was
/// cut: its title, its description, the labels added and removed, its assignee.
async fn work_item_as_asked(
    (site, key): (&str, &str),
    title: Option<&str>,
    description: Option<&Value>,
    (add, remove): (&[String], &[String]),
    assignee: Option<Option<&str>>,
) -> Result<Back<()>, String> {
    let item = viewed(key, site, "summary,description,labels,assignee").await?;
    let fields = &item["fields"];
    let mut parts = Vec::new();
    if let Some(title) = title {
        let held = fields["summary"].as_str().unwrap_or_default();
        parts.push(("its title", Some(cut_writes::same_text(held, title))));
    }
    if let Some(sent) = description {
        let (held, sent) = (
            document_text(&fields["description"]),
            crate::adf::to_markdown(sent),
        );
        parts.push(("its description", Some(cut_writes::same_text(&held, &sent))));
    }
    if !add.is_empty() || !remove.is_empty() {
        let held: Vec<String> = fields["labels"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|label| label.as_str().map(str::to_owned))
            .collect();
        parts.push((
            "its labels",
            Some(cut_writes::same_list(&held, add, remove)),
        ));
    }
    if let Some(who) = assignee {
        parts.push(("its assignee", assigned_as_asked(fields, who)));
    }
    Ok(Back::as_asked(&parts))
}

/// The comment of `text` on the work item `key` that was not there `before`, for one that was cut:
/// its id.
async fn work_item_commented(
    (site, key): (&str, &str),
    text: &str,
    before: Before<'_>,
) -> Result<Back<Option<String>>, String> {
    let item = viewed(key, site, "comment").await?;
    let print = crate::posts::fingerprint(text);
    let found = work_item_comments(&item["fields"])
        .into_iter()
        .filter(|comment| crate::posts::fingerprint(&comment.body) == print)
        .filter(|comment| !before.recorded.holds(comment.id.as_deref()))
        .map(|comment| Candidate {
            name: format!("the comment {}", comment.id.as_deref().unwrap_or("?")),
            at: comment.at.as_deref().and_then(jira_ms),
            made: comment.id,
        })
        .collect();
    let known = before.posted + before.recorded.unnamed_since(text, before.since);
    let none = "it is not among the comments read back";
    Ok(Back::since(found, (before.since, known), none))
}

/// A text for `acli` as Atlassian Document Format, in a file of its own: the agent's Markdown
/// converted (`adf::from_markdown`), written to a folder only the user can open and removed with
/// it when this is dropped, so its size and its quotes never reach a command line. A work item's
/// whole definition for `create --from-json` is written the same way (`AdfFile::json`).
struct AdfFile {
    folder: std::path::PathBuf,
    path: String,
}

impl AdfFile {
    fn of(daemon: &Daemon, markdown: &str) -> Result<AdfFile, String> {
        AdfFile::json(daemon, &crate::adf::from_markdown(markdown))
    }

    fn json(daemon: &Daemon, value: &Value) -> Result<AdfFile, String> {
        use std::io::Write;
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
        static COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let count = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let folder = daemon
            .paths
            .runtime
            .join(format!("adf-{}-{count}", std::process::id()));
        let failed =
            |error: std::io::Error| format!("the text could not be prepared for acli: {error}");
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(&folder)
            .map_err(failed)?;
        let file = AdfFile {
            path: folder.join("text.json").to_string_lossy().into_owned(),
            folder,
        };
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&file.path)
            .and_then(|mut out| out.write_all(value.to_string().as_bytes()))
            .map_err(failed)?;
        Ok(file)
    }

    fn path(&self) -> &str {
        &self.path
    }
}

impl Drop for AdfFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// The flags that set a Jira work item's own fields, for `create` and `edit` alike, so that
/// what is written into them is built in one place: its summary, its description and whom it is
/// assigned to (`Some(None)` takes the assignee away, which only `edit` does). The description
/// is the file `acli` reads it from (`AdfFile`), never the command line.
fn work_item_fields<'a>(
    title: Option<&'a str>,
    description: Option<&'a AdfFile>,
    assignee: Option<Option<&'a str>>,
) -> Vec<&'a str> {
    let mut args = Vec::new();
    if let Some(title) = title {
        args.extend(["--summary", title]);
    }
    if let Some(file) = description {
        args.extend(["--description-file", file.path()]);
    }
    match assignee {
        Some(Some(name)) => args.extend(["--assignee", name]),
        Some(None) => args.push("--remove-assignee"),
        None => {}
    }
    args
}

/// `tickets create` on Jira: a work item of one of the tracker's projects, of the type named or
/// the project's default one, under its parent and in its sprint when given. In a sprint, from a
/// JSON definition (`--from-json`, which takes no other flag and no `@me`): its assignee is then
/// set right after, with `edit`.
async fn create_work_item(
    daemon: &Daemon,
    project_of: &Project,
    (name, tracker): (&str, &ProjectTracker),
    (site, projects): (&str, &[String]),
    title: &str,
    asked: &TicketsCall,
) -> Outcome {
    let project = match created_in(tracker, projects, asked.project.as_deref()) {
        Ok(project) => project,
        Err(why) => return Outcome::Refused(format!("refused: {why}")),
    };
    if let Err(problem) = jira_site(site, "written").await {
        return Outcome::Failed(problem);
    }
    let labels = named(&asked.labels);
    let body = asked.body.as_deref().filter(|b| !b.trim().is_empty());
    // A description that mentions someone is set through Jira's REST API once `acli` has created
    // the work item without it: that `acli` keeps a mention node is not confirmed. Its people are
    // asked of the site now, before anything is created.
    let mut mentioning = None;
    if let Some(text) = body {
        let mut document = crate::adf::from_markdown(text);
        if !crate::adf::mentions(&document).is_empty() {
            let jira = match replies::signed_in(
                daemon,
                project_of,
                site,
                replies::mention_use("create").unwrap_or_default(),
            )
            .await
            {
                Ok(jira) => jira,
                Err(refused) => return refused,
            };
            if let Err(outcome) = replies::verified(&jira, &mut document).await {
                return outcome;
            }
            mentioning = Some((jira, document));
        }
    }
    let body = body.filter(|_| mentioning.is_none());
    let kind = asked.kind.as_deref().filter(|k| !k.trim().is_empty());
    let parent = asked
        .parent
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(str::to_ascii_uppercase);
    let assignee = asked.assigned_to();
    let sprint = match asked.sprint.as_deref().filter(|s| !s.trim().is_empty()) {
        Some(named) => match sprints::chosen(project, named).await {
            Ok(sprint) => Some(sprint),
            Err(why) => return Outcome::Refused(format!("refused: {why}")),
        },
        None => None,
    };
    let version = match asked.milestone_named() {
        Some(named) => match versions::chosen(site, project, named).await {
            Ok(version) => Some(version),
            Err(why) => return Outcome::Refused(format!("refused: {why}; nothing was written")),
        },
        None => None,
    };
    let mut args = vec!["jira", "workitem", "create"];
    let description;
    let definition;
    let joined;
    // A sprint and a version are fields `acli` sets only from a JSON definition, which takes no
    // assignee of `@me`: it is set right after.
    let fields = asked.fields_given();
    let from_json = sprint.is_some() || version.is_some() || fields.is_some();
    match from_json {
        true => {
            // The fields as given first: what the dedicated arguments set is theirs.
            let mut attributes = fields.cloned().unwrap_or_default();
            if let Some(sprint) = &sprint {
                let field = match sprints::field_of(site, projects).await {
                    Ok(field) => field,
                    Err(why) => return Outcome::Refused(format!("refused: {why}")),
                };
                attributes.insert(field, sprint.id.into());
            }
            if let Some(version) = &version {
                // A version is named by its name, as Jira's REST API takes it.
                attributes.insert("fixVersions".into(), json!([{"name": version.name}]));
            }
            let mut item = json!({"projectKey": project, "summary": title, "type": kind,
                "additionalAttributes": attributes});
            if let Some(body) = body {
                item["description"] = crate::adf::from_markdown(body);
            }
            if !labels.is_empty() {
                item["labels"] = json!(labels);
            }
            if let Some(parent) = &parent {
                // A key, as measured on a real site, though its name says an id.
                item["parentIssueId"] = Value::from(parent.as_str());
            }
            definition = match AdfFile::json(daemon, &item) {
                Ok(file) => file,
                Err(why) => return Outcome::Failed(why),
            };
            args.extend(["--from-json", definition.path()]);
        }
        false => {
            args.extend(["--project", project]);
            description = match body.map(|body| AdfFile::of(daemon, body)).transpose() {
                Ok(file) => file,
                Err(why) => return Outcome::Failed(why),
            };
            args.extend(work_item_fields(
                Some(title),
                description.as_ref(),
                assignee.map(|who| Some(acli_assignee(who))),
            ));
            if let Some(kind) = kind {
                args.extend(["--type", kind]);
            }
            if !labels.is_empty() {
                joined = labels.join(",");
                args.extend(["--label", &joined]);
            }
            if let Some(parent) = &parent {
                args.extend(["--parent", parent]);
            }
        }
    }
    args.push("--json");
    let since = cut_writes::since();
    let written = acli_write(&args).await;
    let refused = matches!(written, Err(Unwritten::Refused(_)));
    let read = Box::pin(created_since(site, project, title, since));
    let look = look_for(title, project);
    let (said, note) = match settled(written, ("the ticket was created", &look), read).await {
        Ok(made) => made,
        Err(why) if !refused => return why.into(),
        Err(why) => {
            let why = why.text();
            let explained = match kind {
                Some(kind) => refused_for_its_type(site, project, kind, why.clone()).await,
                None => why.clone(),
            };
            let said = match (assignee, explained == why, from_json) {
                // Its assignee is one reason acli may refuse it: said, and never left out to try
                // again, which is the user's to decide.
                (Some(who), true, false) => format!(
                    "acli refused the creation assigned to {}: {why}; nothing was created; the \
                     assignee is me, an email or an account id the site knows: ask the user \
                     before creating it without one",
                    Value::from(masked(who))
                ),
                _ => explained,
            };
            if !required_said(&why) {
                return Outcome::Failed(said);
            }
            // The fields the type requires and `fields` lacks, by id: read with the project's
            // entry when it has one.
            let lacked = match kind {
                Some(kind) => {
                    fields::lacked(
                        daemon,
                        project_of,
                        (site, project),
                        kind,
                        asked.fields_given(),
                    )
                    .await
                }
                None => None,
            };
            return Outcome::Failed(match lacked {
                Some(lacked) => format!("{said}; nothing was created; {lacked}; {REQUIRED_FIELDS}"),
                None => format!("{said}; nothing was created; {REQUIRED_FIELDS}"),
            });
        }
    };
    // Assumed: the created work item as Jira's REST answers it, `{"key": …}`.
    let created = serde_json::from_str::<Value>(&said).ok();
    let Some(key) = created.as_ref().and_then(|item| item["key"].as_str()) else {
        // What was asked beside the creation itself may not have been done: said, so that a
        // work item opened in part is not taken for a whole one.
        let mut unsure = Vec::new();
        if let Some(sprint) = &sprint {
            unsure.push(format!("its sprint \"{}\"", sprint.name));
        }
        if let Some(version) = &version {
            unsure.push(format!("its fix version \"{}\"", version.name));
        }
        if let Some(parent) = &parent {
            unsure.push(format!("its parent {}", masked(parent)));
        }
        let mut not_done = String::new();
        match (assignee, from_json) {
            // From a JSON definition, the assignee is set by an edit of the key acli did not say.
            (Some(who), true) => {
                not_done = format!("; it was not assigned to {}", assignee_said(who));
            }
            (Some(who), false) => unsure.push(format!("its assignee {}", assignee_said(who))),
            (None, _) => {}
        }
        let unsure = match unsure.is_empty() {
            true => String::new(),
            false => format!(
                ", and whether {} {} set is not known",
                and_listed(&unsure.iter().map(String::as_str).collect::<Vec<_>>()),
                if unsure.len() == 1 { "was" } else { "were" }
            ),
        };
        return cut_writes::unknown(
            &format!("it was opened in {project}"),
            &format!(
                "acli answered without the key of the new work item{unsure}{not_done} (acli said: \
                 {})",
                masked(said.trim())
            ),
            &format!("look at {project}"),
        )
        .into();
    };
    let key = masked(key);
    if let Some(body) = body {
        let posted = crate::adf::round_trip(body);
        crate::posts::record_body(daemon, (name, "jira", "", key.as_str()), &posted);
    }
    // The description with its mentions, set now that the work item exists.
    let mut described = Ok(());
    // A creation that was cut took the time of the call: nothing more is asked after it.
    let cut = !note.is_empty();
    const NOT_ASKED: &str = "it was not asked, the creation having been cut";
    if cut && mentioning.is_some() {
        described = Err(Undone::Failed(NOT_ASKED.to_owned()));
    } else if let Some((jira, document)) = &mentioning {
        described = jira
            .put(
                &format!("issue/{key}"),
                &json!({"fields": {"description": document}}),
            )
            .await;
        if described.is_ok() {
            let posted = crate::adf::to_markdown(document);
            crate::posts::record_body(daemon, (name, "jira", "", key.as_str()), &posted);
        }
    }
    let mut placed = String::new();
    let mut version_said = String::new();
    let mut unset = String::new();
    if let Some(sprint) = &sprint {
        placed.push_str(&format!(", in sprint \"{}\"", sprint.name));
    }
    // Jira may end the creation well and ignore the field: the work item is read back, and what
    // it holds is what is said.
    if let Some(version) = &version {
        let shown = version.shown();
        match versions::holds(site, &key, version).await {
            Ok(true) => version_said = format!(", in the version \"{shown}\""),
            Ok(false) => {
                version_said = format!(", but Jira did not set its fix version \"{shown}\"");
                unset = "; acli answered the creation, and the work item read back holds no \
                         such fix version: acli's workitem edit cannot set it, so the user sets \
                         it in Jira (the work item's Fix versions field)"
                    .to_owned();
            }
            Err(why) => {
                unset = format!(
                    "; its fix version \"{shown}\" was asked but could not be confirmed: the \
                     work item could not be read back ({why}): look at its fix version in Jira"
                );
            }
        }
    }
    if let Some(parent) = &parent {
        placed.push_str(&format!(", under {}", masked(parent)));
    }
    let mut after = String::new();
    match (assignee, from_json) {
        (Some(who), true) => {
            let edit = [
                "jira",
                "workitem",
                "edit",
                "--key",
                &key,
                "--assignee",
                acli_assignee(who),
                "--yes",
            ];
            let assigned = match cut {
                true => Err(Unwritten::Refused(NOT_ASKED.to_owned())),
                false => acli_write(&edit).await,
            };
            let assigned = assigned.and_then(|said| {
                match said.lines().find(|l| l.trim_start().starts_with('✗')) {
                    Some(failure) => Err(Unwritten::Refused(masked(failure.trim()))),
                    None => Ok(()),
                }
            });
            let asked = Some(Some(acli_assignee(who)));
            let none: (&[String], &[String]) = (&[], &[]);
            let read = Box::pin(work_item_as_asked((site, &key), None, None, none, asked));
            let what = format!("it was assigned to {}", assignee_said(who));
            match settled(assigned, (&what, "look at its assignee"), read).await {
                Ok(_) => placed.push_str(&format!(", assigned to {}", assignee_said(who))),
                Err(Undone::Unknown(why) | Undone::Part(why)) => after = format!("; {why}"),
                Err(Undone::Failed(why)) => {
                    placed.push_str(", without its assignee");
                    after = format!(
                        "; acli did not assign it to {}: {why}; it exists with no assignee: \
                         assign it with edit once the user gives an email or an account id the \
                         site knows",
                        assignee_said(who)
                    );
                }
            }
        }
        (Some(who), false) => placed.push_str(&format!(", assigned to {}", assignee_said(who))),
        (None, _) => {}
    }
    placed.push_str(&version_said);
    let opened = format!(
        "{note}The ticket {key} was opened in {project}{placed}: https://{site}/browse/{key}{unset}{after}"
    );
    match described {
        Ok(()) => Outcome::Done(opened),
        // The work item is there, whatever became of its description.
        Err(Undone::Failed(why)) => Outcome::Done(format!(
            "{opened}; but its description, with the mentions, was not set: {why}: set it with edit"
        )),
        Err(Undone::Unknown(why) | Undone::Part(why)) => Outcome::Done(format!(
            "{opened}; its description, with the mentions: {why}"
        )),
    }
}

/// `tickets comment`, `edit`, `close`, `reopen` and `status` of a Jira work item, once `acli` is
/// checked to be signed in to the tracker's site.
async fn write_work_item(
    daemon: &Daemon,
    project: &Project,
    on: (&str, &str, &str, &str),
    site: &str,
    asked: &TicketsCall,
    (body, title): (Option<&str>, Option<&str>),
    labels: &[(&str, String)],
) -> Outcome {
    let key = on.3;
    let action = asked.action.as_str();
    // A part of the description changed on the document Jira holds, the rest as it is there.
    let edited = match asked.part() {
        Ok(Some(part)) if action == "edit" => {
            let key = Key::Jira(key.to_owned());
            match Box::pin(held_description(project, &key))
                .await
                .and_then(|held| held.edited(&part))
            {
                Ok((parts::Document::Adf(document), _)) => Some(document),
                Ok((parts::Document::Markdown(text), _)) => Some(crate::adf::from_markdown(&text)),
                Err(why) => return Outcome::Failed(why),
            }
        }
        Ok(_) => None,
        Err(why) => return Outcome::Refused(why),
    };
    // Words that mention someone go through Jira's REST API with the project's entry: that `acli`
    // keeps a mention node is not confirmed. A comment is posted so, with no call to `acli`; an
    // edit sets the description so, and `acli` does the rest if there is any.
    let mentioning = body
        .map(crate::adf::from_markdown)
        .or_else(|| edited.clone())
        .filter(|document| !crate::adf::mentions(document).is_empty());
    let mut description = None;
    match (action, mentioning) {
        ("comment", Some(document)) => {
            return replies::comment_with_mentions(
                daemon,
                project,
                on,
                site,
                (document, asked.by_id_only),
            )
            .await;
        }
        ("edit", Some(document)) => description = Some(document),
        _ => {}
    }
    let acli_has_work = action != "edit"
        || title.is_some()
        || asked.assignment().is_some()
        || labels.iter().any(|(_, names)| !names.is_empty())
        || ((body.is_some() || edited.is_some()) && description.is_none());
    if acli_has_work && let Err(problem) = jira_site(site, "written").await {
        return Outcome::Failed(problem);
    }
    let described = description.is_some();
    let mut args = vec!["jira", "workitem"];
    match action {
        "comment" => args.extend(["comment", "create", "--key", key]),
        "edit" => args.extend(["edit", "--key", key]),
        _ => return transition(site, key, asked).await,
    }
    // The fields, the parent and the fix version go first, through Jira's REST API (`acli` takes
    // none of them on an edit): a refusal of them leaves the rest unwritten.
    let mut fielded = false;
    let mut set = String::new();
    if action == "edit" {
        let mut through_api = match api_edit(project, asked, key).await {
            Ok(through_api) => through_api,
            Err(outcome) => return outcome,
        };
        if let Some(document) = description {
            through_api
                .get_or_insert_with(serde_json::Map::new)
                .insert("description".into(), document);
        }
        if let Some(through_api) = through_api {
            set = set_said(&through_api);
            match edited_through_api(daemon, project, site, key, through_api).await {
                // A part an agent changed leaves the rest the people's own.
                Ok(Some(text)) if edited.is_none() => crate::posts::record_body(daemon, on, &text),
                Ok(Some(_)) => {}
                Ok(None) => {}
                Err(why) => return why.into(),
            }
            fielded = true;
        }
    }
    if fielded {
        let more = title.is_some()
            || ((body.is_some() || edited.is_some()) && !described)
            || asked.assignment().is_some()
            || labels.iter().any(|(_, names)| !names.is_empty());
        if !more {
            return Outcome::Done(format!("{key} was changed."));
        }
    }
    let file = match (&edited, body) {
        _ if described => None,
        (Some(document), _) => Some(AdfFile::json(daemon, document)),
        (None, body) => body.map(|body| AdfFile::of(daemon, body)),
    };
    let file = match file.transpose() {
        Ok(file) => file,
        Err(why) => return Outcome::Failed(why),
    };
    match (action, &file) {
        ("comment", Some(file)) => args.extend(["--body-file", file.path()]),
        ("edit", file) => {
            let assignee = asked.assignment().map(|who| who.map(acli_assignee));
            args.extend(work_item_fields(title, file.as_ref(), assignee));
            // `--labels` adds to those the work item has, as measured on a real site.
            for (flag, names) in labels.iter().filter(|(_, names)| !names.is_empty()) {
                args.extend([*flag, names.as_str()]);
            }
        }
        _ => {}
    }
    if action == "edit" {
        args.push("--yes");
    }
    let recorded = crate::posts::Recorded::of(daemon, on);
    let since = cut_writes::since();
    // `edit` is a bulk command: what it printed says whether it was refused.
    let written = acli_write(&args).await.map(|said| (said, None));
    let read = Box::pin(async {
        let made = |id| (String::new(), id);
        if action == "comment" {
            let posted = crate::adf::round_trip(body.unwrap_or_default());
            let before = Before {
                recorded: &recorded,
                since,
                posted: 0,
            };
            let back = work_item_commented((site, key), &posted, before).await?;
            return Ok(back.map(made));
        }
        let sent = match (described, &edited, body) {
            (true, ..) => None,
            (_, Some(document), _) => Some(document.clone()),
            (_, None, body) => body.map(crate::adf::from_markdown),
        };
        let (add, remove) = (named(&asked.labels), named(&asked.remove_labels));
        let labels = (add.as_slice(), remove.as_slice());
        let who = asked.assignment().map(|who| who.map(acli_assignee));
        let back = work_item_as_asked((site, key), title, sent.as_ref(), labels, who).await?;
        Ok(back.map(|()| made(None)))
    });
    let what = match action {
        "comment" => format!("the comment was posted on {key}"),
        _ => format!("{key} was changed"),
    };
    let look = "read it with tickets show, fresh,";
    let outcome = match settled(written, (&what, look), read).await {
        Ok(((_, id), note)) if action == "comment" => {
            if let Some(body) = body {
                let posted = crate::adf::round_trip(body);
                let id = match id {
                    Some(id) => Some(id),
                    None => posted_comment_id(daemon, on, site, &posted).await,
                };
                if id.is_some() || !asked.by_id_only {
                    crate::posts::record_comment(daemon, on, id, &posted);
                }
            }
            Outcome::Done(format!("{note}The comment was posted on {key}."))
        }
        // A bulk command: `edit` ends with 0 on a work item it could not change (an assignee the
        // site does not know, as measured), saying it on its output.
        Ok(((said, _), _)) if said.lines().any(|line| line.trim_start().starts_with('✗')) => {
            let failure = said
                .lines()
                .find(|line| line.trim_start().starts_with('✗'))
                .unwrap_or_default();
            let who = asked.assigned_to().map_or(String::new(), |who| {
                format!(
                    "; its assignee was {}: me, an email or an account id the site knows",
                    assignee_said(who)
                )
            });
            Outcome::Failed(format!(
                "acli did not change {key}: {}{who}",
                masked(failure.trim())
            ))
        }
        Ok((_, note)) => {
            if let (Some(body), "edit", false) = (body, action, described) {
                crate::posts::record_body(daemon, on, &crate::adf::round_trip(body));
            }
            let emptied = body.filter(|body| body.is_empty());
            let end = emptied.map_or(String::new(), |_| crate::given::emptied(None));
            Outcome::Done(format!("{note}{key} was changed.{end}"))
        }
        Err(why) => why.into(),
    };
    match outcome {
        Outcome::Unknown(why) if fielded => {
            Outcome::Unknown(format!("{why}; {set} before: they are changed"))
        }
        // What the API set stays set: said, so that the work item is not taken for untouched.
        Outcome::Failed(why) if fielded => Outcome::Failed(format!(
            "{why}; {set} before: they are changed, the rest is not"
        )),
        other => other,
    }
}

/// What a `PUT` of `fields` sets, for "was set before": the fields as given, the parent and the
/// fix version, each said once.
fn set_said(fields: &serde_json::Map<String, Value>) -> String {
    let mut named = Vec::new();
    if fields
        .keys()
        .any(|key| !["parent", "fixVersions", "description"].contains(&key.as_str()))
    {
        named.push("its fields");
    }
    if fields.contains_key("description") {
        named.push("its description");
    }
    if fields.contains_key("parent") {
        named.push("its parent");
    }
    if fields.contains_key("fixVersions") {
        named.push("its fix version");
    }
    format!(
        "{} {}",
        and_listed(&named),
        if named.len() > 1 {
            "were set"
        } else {
            "was set"
        }
    )
}

/// What an edit of a Jira work item sets through the REST API, as its `fields`: the fields as
/// given, the parent and the fix version (what the dedicated arguments set is theirs, as on a
/// creation). None when the edit sets none of them. The version is found among those of the work
/// item's project first: `Err` is the outcome, before anything is written: a refusal of what was
/// asked, a failure of what was read to know it.
async fn api_edit(
    project: &Project,
    asked: &TicketsCall,
    key: &str,
) -> Result<Option<serde_json::Map<String, Value>>, Outcome> {
    let mut fields = asked.fields_given().cloned().unwrap_or_default();
    if let Some(parent) = asked
        .parent
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty())
    {
        let parent = accepted(project, parent)
            .map_err(|why| Outcome::Refused(format!("refused: parent: {why}")))?;
        fields.insert("parent".into(), json!({"key": parent.text()}));
    }
    if let Some(named) = asked.milestone_named() {
        let Some(ProjectTracker::Jira { site, .. }) = &project.tracker else {
            return Ok(None);
        };
        let version = versions::chosen_among(site, key.split('-').next().unwrap_or(key), named)
            .await
            .map_err(|why| Outcome::Failed(format!("{why}; nothing was written")))?
            .map_err(|why| Outcome::Refused(format!("refused: {why}; nothing was written")))?;
        fields.insert("fixVersions".into(), json!([{"name": version.name}]));
    } else if asked.remove_milestone {
        fields.insert("fixVersions".into(), json!([]));
    }
    Ok((!fields.is_empty()).then_some(fields))
}

/// `PUT /rest/api/3/issue/<key>` with the project's tracker entry: the fields of a work item set
/// as given, or why Jira did not set them. The daemon puts the secret; it goes to the tracker's
/// site alone and is in no answer.
/// A description among them is asked of the site first, as to its mentions: what it holds as
/// words is given back, for the record of what an agent posted.
async fn edited_through_api(
    daemon: &Daemon,
    project: &Project,
    site: &str,
    key: &str,
    mut fields: serde_json::Map<String, Value>,
) -> Result<Option<String>, Undone> {
    let (jira, _, _) = worklogs::signed_in(
        daemon,
        project,
        site,
        worklog::no_entry_to(
            "change a work item's fields or parent with",
            "changes work items",
        ),
    )
    .await
    // Nothing was sent: a refusal before the request says it, and `put` says what it knows.
    .map_err(|why| format!("{why}; nothing was written"))?;
    let mut text = None;
    if let Some(document) = fields.get_mut("description") {
        replies::verified(&jira, document)
            .await
            .map_err(replies::text_of)?;
        text = Some(crate::adf::to_markdown(document));
    }
    jira.put(&format!("issue/{key}"), &json!({"fields": fields}))
        .await?;
    Ok(text)
}

/// The description of `key` as its tracker holds it, never masked nor cut: what an edit of a part
/// changes and writes back (`parts`). GitHub's Markdown body; Jira's ADF document.
async fn held_description(project: &Project, key: &Key) -> Result<parts::Document, String> {
    match (&project.tracker, key) {
        (Some(ProjectTracker::Github { repository }), Key::Issue(number)) => {
            let forge = github_of(project, repository)
                .await
                .map_err(|why| format!("{why}; nothing was written"))?;
            let number = number.to_string();
            let repository = forge.gh_repository();
            let issue = forge::gh_json(&[
                "issue",
                "view",
                &number,
                "-R",
                &repository,
                "--json",
                "body",
            ])
            .await
            .map_err(|why| format!("{why}; nothing was written"))?;
            Ok(parts::Document::Markdown(
                issue["body"].as_str().unwrap_or_default().to_owned(),
            ))
        }
        (Some(ProjectTracker::Jira { site, .. }), Key::Jira(key)) => {
            let (checked, item) =
                futures::join!(jira_site(site, "read"), viewed(key, site, "description"));
            checked.map_err(|why| format!("{why}; nothing was written"))?;
            let item = item.map_err(|why| format!("{why}; nothing was written"))?;
            Ok(parts::Document::Adf(item["fields"]["description"].clone()))
        }
        _ => Err(format!("refused: {NO_TRACKER}")),
    }
}

/// What the card of an `edit` of a part of the description says: the part alone, as it is now
/// and as it becomes; or why it is refused before the user is asked (a passage found twice or not
/// at all, a heading no section has).
pub async fn description_says(
    daemon: &Daemon,
    place: &Place,
    project: &Project,
    args: &Value,
) -> Result<Vec<String>, String> {
    let Ok(Some(part)) = parts::Part::asked(args) else {
        return Ok(Vec::new());
    };
    let asked: TicketsCall = serde_json::from_value(args.clone()).map_err(|e| e.to_string())?;
    let key = match key_of(daemon, place, project, &asked) {
        Ok(key) => key,
        Err(
            Outcome::Refused(why)
            | Outcome::Failed(why)
            | Outcome::Unknown(why)
            | Outcome::Invalid(why)
            | Outcome::Held(why),
        ) => return Err(why),
        Err(Outcome::Done(_)) => return Ok(Vec::new()),
    };
    let (_, change) = Box::pin(held_description(project, &key))
        .await?
        .edited(&part)?;
    Ok(change.says(&key.text(), &part))
}

/// The id of the comment just posted with `text` on the work item `on`, from a read right after
/// the post: `acli` prints nothing that names the comment it created. Bound now or never, since
/// a person may write the same words later. None when the read fails or does not find it: the
/// record then keeps the words alone, which mark the comment as the agent's in a read but never
/// let an agent change it.
async fn posted_comment_id(
    daemon: &Daemon,
    (project, source, repository, key): (&str, &str, &str, &str),
    site: &str,
    text: &str,
) -> Option<String> {
    let ticket = read_work_item(key, site).await.ok()?;
    let read: Vec<crate::posts::Heard> = ticket
        .comments
        .iter()
        .map(|comment| crate::posts::Heard {
            id: comment.id.as_deref(),
            at: None,
            text: comment.body.as_str(),
        })
        .collect();
    crate::posts::Known::of(daemon, project, source, repository, key).just_posted(&read, text)
}

/// A status of a Jira project: its name, and its category's key (`new`, `indeterminate`,
/// `done`).
struct Status {
    name: String,
    category: String,
}

/// `a, b and c`.
fn and_listed(names: &[&str]) -> String {
    match names {
        [] => "none".into(),
        [one] => (*one).to_owned(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// The statuses a Jira project's work items are seen in: `acli` lists no work item's
/// transitions, so these only *suggest* where a close or a reopen may lead. They never decide
/// what `status` may be asked: Jira's transitions do, through `acli`.
async fn statuses_of(site: &str, project: &str) -> Result<Vec<Status>, String> {
    let query = format!("project = {} ORDER BY updated DESC", jql_quoted(project));
    let limit = LISTED.to_string();
    let answer = acli_run(&[
        "jira",
        "workitem",
        "search",
        "--jql",
        &query,
        "--fields",
        "key,status",
        "--json",
        "--limit",
        &limit,
    ])
    .await?;
    let found: Value = serde_json::from_str(&answer)
        .map_err(|error| format!("acli jira workitem search answered what is not JSON: {error}"))?;
    // A few said as `null` take nothing from what the others suggest; all of them is no answer.
    let (items, _nulls) = searched(&found)?;
    let mut statuses: Vec<Status> = Vec::new();
    for item in &items {
        let unlinked = item.get("self").is_none_or(Value::is_null);
        if !unlinked && site_of(item).is_none_or(|from| !answered_by(item, &from, site)) {
            continue;
        }
        let status = &item["fields"]["status"];
        let name = said(&status["name"]);
        if name.is_empty() || statuses.iter().any(|s| s.name.eq_ignore_ascii_case(&name)) {
            continue;
        }
        statuses.push(Status {
            name,
            category: status["statusCategory"]["key"]
                .as_str()
                .unwrap_or_default()
                .to_ascii_lowercase(),
        });
    }
    Ok(statuses)
}

/// The status a Jira work item is in now, with its category, once `acli` is checked to be signed
/// in to `site`.
async fn status_now(site: &str, key: &str) -> Result<Status, String> {
    Ok(status_of(&viewed(key, site, "status").await?))
}

/// The status of a Jira work item as `view` printed it: its name, and its category's key in
/// lower case (empty when Jira says none).
fn status_of(item: &Value) -> Status {
    let status = &item["fields"]["status"];
    Status {
        name: said(&status["name"]),
        category: status["statusCategory"]["key"]
            .as_str()
            .unwrap_or_default()
            .to_ascii_lowercase(),
    }
}

/// The one status `close` (`done`) or `reopen` (`new`) moves a work item to, among the statuses
/// seen on its project's work items: the only one seen, else the one named `preferred`, else
/// (none seen) `preferred`. Several and none named so are refused, saying them: which one is
/// meant is the agent's to say with `status`, never a try of each (a project may have "Won't do"
/// beside "Done").
fn target_of(
    seen: &[Status],
    category: &str,
    kind: &str,
    preferred: &str,
    project: &str,
    key: &str,
) -> Result<String, String> {
    let found: Vec<&str> = seen
        .iter()
        .filter(|s| s.category == category)
        .map(|s| s.name.as_str())
        .collect();
    match found.as_slice() {
        [] => Ok(preferred.to_owned()),
        [one] => Ok((*one).to_owned()),
        several => several
            .iter()
            .find(|name| name.eq_ignore_ascii_case(preferred))
            .map(|name| (*name).to_owned())
            .ok_or_else(|| {
                format!(
                    "refused: {project} has several {kind} statuses, {}, and none is named \
                     {preferred}: move {key} with status, naming one of them; nothing was \
                     written",
                    and_listed(several)
                )
            }),
    }
}

/// `tickets close`, `reopen` and `status` of a Jira work item. `acli jira workitem transition
/// --status` asks Jira for the work item's transitions and takes the one that leads to the status
/// named, or refuses: that is the only judge of what the work item can move to. Exactly one
/// status is attempted (`status` hands it the name asked; `close` and `reopen` the one
/// [`target_of`] chooses). The transition is a bulk command that may end with 0 on one it did not
/// take, and may be killed on one it did: the status is read back, and what is said is what was
/// read.
async fn transition(site: &str, key: &str, asked: &TicketsCall) -> Outcome {
    let project = key.rsplit_once('-').map_or(key, |(project, _)| project);
    let action = asked.action.as_str();
    let wanted = asked.status.as_deref().map(str::trim).unwrap_or_default();
    if action == "status" && wanted.is_empty() {
        return Outcome::Refused(
            "refused: tickets status needs status, the name of a status".into(),
        );
    }
    let current = match status_now(site, key).await {
        Ok(current) => current,
        Err(why) => return Outcome::Failed(why),
    };
    let closed = current.category == "done";
    let already = match action {
        "reopen" if !closed => Some("open"),
        "close" if closed => Some("closed"),
        _ => None,
    };
    if let Some(already) = already {
        return Outcome::Done(format!(
            "{key} is already {already}: it is in {}; nothing was written.",
            current.name
        ));
    }
    if action == "status" && current.name.eq_ignore_ascii_case(wanted) {
        return Outcome::Done(format!(
            "{key} is already in {}; nothing was written.",
            current.name
        ));
    }
    let mut seen: Option<Vec<Status>> = None;
    let target = if action == "status" {
        masked(wanted)
    } else {
        let found = match statuses_of(site, project).await {
            Ok(found) => seen.insert(found),
            Err(why) => return Outcome::Failed(why),
        };
        let chosen = if action == "close" {
            target_of(found, "done", "done", "Done", project, key)
        } else {
            target_of(found, "new", "to-do", "To Do", project, key)
        };
        match chosen {
            Ok(target) => target,
            Err(refusal) => return Outcome::Refused(refusal),
        }
    };
    let args = [
        "jira",
        "workitem",
        "transition",
        "--key",
        key,
        "--status",
        &target,
        "--yes",
    ];
    let done = |now: &str| {
        Outcome::Done(match action {
            "close" => format!("{key} was closed: moved to {now}."),
            "reopen" => format!("{key} was reopened: moved to {now}."),
            _ => format!("{key} was moved to {now}."),
        })
    };
    let ran = match acli(&args).await {
        // Its answer was lost on the way: no refusal of Jira's.
        Ok((false, stdout, stderr)) if cut_writes::lost(&stderr) || cut_writes::lost(&stdout) => {
            let said = stderr.lines().chain(stdout.lines());
            let said = said.map(str::trim).find(|line| !line.is_empty());
            Err(Gh::Cut(masked_cut(said.unwrap_or_default(), 300)))
        }
        ran => ran,
    };
    let refusal = match ran {
        Ok((true, ..)) => None,
        Ok((false, stdout, stderr)) => {
            let said = stderr
                .lines()
                .chain(stdout.lines())
                .find(|l| !l.trim().is_empty())
                .unwrap_or("");
            Some(masked_cut(said, 300))
        }
        Err(Gh::Missing) => return Outcome::Failed("Flottille cannot find acli".into()),
        Err(Gh::Failed(why)) => {
            return Outcome::Failed(format!("acli jira workitem transition: {why}"));
        }
        Err(Gh::Cut(why)) => {
            let read = Box::pin(async {
                let now = status_now(site, key).await?.name;
                Ok(match now {
                    now if now.eq_ignore_ascii_case(&target) => Back::Made(now),
                    now if now.eq_ignore_ascii_case(&current.name) => Back::Not(format!(
                        "{key} was not moved to {target}: it is in {now}; nothing was written"
                    )),
                    now => Back::Not(format!(
                        "{key} was not moved to {target}: it is in {now}, not in {} where it was",
                        current.name
                    )),
                })
            });
            let cut = Err(Unwritten::Cut(format!("acli did not finish: {why}")));
            let what = format!("{key} was moved to {target}");
            return match settled(cut, (&what, "look at its status"), read).await {
                Ok((now, _)) => done(&now),
                Err(why) => why.into(),
            };
        }
    };
    if let Some(line) = refusal {
        let seen = match match seen {
            Some(seen) => Ok(seen),
            None => statuses_of(site, project).await,
        } {
            Ok(seen) if !seen.is_empty() => {
                let names: Vec<&str> = seen.iter().map(|s| s.name.as_str()).collect();
                format!(
                    "; seen on {project}'s work items: {} (that does not say where {key} can \
                     move)",
                    and_listed(&names)
                )
            }
            _ => String::new(),
        };
        return Outcome::Failed(format!(
            "acli could not move {key} from {} to {target}: {line}; nothing was written; move it \
             with status, naming a status{seen}",
            current.name
        ));
    }
    match status_now(site, key).await {
        Ok(now) if now.name.eq_ignore_ascii_case(&target) => done(&now.name),
        Ok(now) => Outcome::Failed(format!(
            "{key} was not moved to {target}: it is in {} (acli answered without an error)",
            now.name
        )),
        Err(read) => cut_writes::unknown(
            &format!("{key} was moved to {target}"),
            &format!("acli answered without an error, but it could not be read back ({read})"),
            "look at its status",
        )
        .into(),
    }
}

/// What `gh` says without the `project` scope, which `gh project` and the project items of an
/// issue need: how the user adds it. Flottille never runs it.
fn scoped(why: String) -> String {
    if why.contains("missing required scope") {
        "gh has no project scope: run `gh auth refresh -s project` yourself, then ask again \
         (Flottille never runs it)"
            .into()
    } else {
        why
    }
}

/// `tickets status`: the Status of an issue on one of the GitHub Projects boards it is on, set
/// through `gh project item-edit` with the ids read from the issue and the board's fields.
async fn status(daemon: &Daemon, project: &Project, asked: &TicketsCall, key: &Key) -> Outcome {
    let Some(wanted) = asked
        .status
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return Outcome::Refused(
            "refused: tickets status needs status, the name of a column of the board".into(),
        );
    };
    let Key::Issue(number) = key else {
        return write(daemon, project, asked, key).await;
    };
    let forge = match issues_of(project).await {
        Ok(forge) => forge,
        Err(refusal) => return refusal,
    };
    if let Err(problem) = forge::signed_in_to_write().await {
        return Outcome::Failed(problem);
    }
    let (repo, slug, number) = (forge.gh_repository(), forge.slug(), number.to_string());
    let owner = slug
        .split_once('/')
        .map_or(slug.as_str(), |(owner, _)| owner);
    let viewed = match forge::gh_json(&[
        "issue",
        "view",
        &number,
        "-R",
        &repo,
        "--json",
        "projectItems",
    ])
    .await
    {
        Ok(viewed) => viewed,
        Err(why) => return Outcome::Failed(scoped(why)),
    };
    let items = viewed["projectItems"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let title = |item: &Value| said(&item["project"]["title"]);
    let boards = items.iter().map(title).collect::<Vec<_>>().join(", ");
    let item = match (items.len(), asked.project.as_deref().map(str::trim)) {
        (0, _) => {
            return Outcome::Refused(format!(
                "refused: #{number} of {slug} is on no project board: it has no status to set"
            ));
        }
        (1, None) => &items[0],
        (count, None) => {
            return Outcome::Refused(format!(
                "refused: #{number} of {slug} is on {count} project boards: {boards}: name one \
                 with project"
            ));
        }
        (_, Some(named)) => {
            let Some(item) = items.iter().find(|item| {
                title(item).eq_ignore_ascii_case(named) || item["project"]["id"] == named
            }) else {
                return Outcome::Refused(format!(
                    "refused: #{number} of {slug} is not on a project board named {named}: its \
                     boards are {boards}"
                ));
            };
            item
        }
    };
    let (board, board_id, item_id) = (title(item), said(&item["project"]["id"]), said(&item["id"]));
    // `gh project` takes a board's number and its owner; the issue only says the board's id, so
    // the repository's owner's boards are searched for it.
    let listed = match forge::gh_json(&[
        "project", "list", "--owner", owner, "--format", "json", "--limit", "100",
    ])
    .await
    {
        Ok(listed) => listed,
        Err(why) => return Outcome::Failed(scoped(why)),
    };
    let Some(at) = listed["projects"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|p| p["id"] == board_id.as_str())
        .and_then(|p| p["number"].as_u64())
    else {
        return Outcome::Failed(format!(
            "the board {board} is not one of {owner}'s: gh project cannot set a status on a \
             board of another owner"
        ));
    };
    let at = at.to_string();
    let fields = match forge::gh_json(&[
        "project",
        "field-list",
        &at,
        "--owner",
        owner,
        "--format",
        "json",
        "--limit",
        "100",
    ])
    .await
    {
        Ok(fields) => fields,
        Err(why) => return Outcome::Failed(scoped(why)),
    };
    let Some(field) = fields["fields"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|f| said(&f["name"]).eq_ignore_ascii_case("status") && f["options"].is_array())
    else {
        return Outcome::Failed(format!("the board {board} has no Status field to set"));
    };
    let options = field["options"].as_array().cloned().unwrap_or_default();
    let Some(option) = options
        .iter()
        .find(|o| said(&o["name"]).eq_ignore_ascii_case(wanted))
    else {
        let names: Vec<String> = options.iter().map(|o| said(&o["name"])).collect();
        return Outcome::Refused(format!(
            "refused: {wanted} is no status of {board}: its statuses are {}",
            names.join(", ")
        ));
    };
    let (field_id, option_id, now) = (
        said(&field["id"]),
        said(&option["id"]),
        said(&option["name"]),
    );
    let written = forge::gh_write(&[
        "project",
        "item-edit",
        "--id",
        &item_id,
        "--project-id",
        &board_id,
        "--field-id",
        &field_id,
        "--single-select-option-id",
        &option_id,
    ])
    .await
    .map(|_| ());
    let read = Box::pin(async {
        let viewed = forge::gh_json(&[
            "issue",
            "view",
            &number,
            "-R",
            &repo,
            "--json",
            "projectItems",
        ])
        .await?;
        let held = viewed["projectItems"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|item| said(&item["id"]) == item_id)
            .map(|item| said(&item["status"]["name"]) == now);
        Ok(Back::as_asked(&[("its status on the board", held)]))
    });
    let what = format!("#{number} of {slug} was moved to {now} on {board}");
    match settled(written, (&what, "look at the board"), read).await {
        Ok(((), note)) => Outcome::Done(format!(
            "{note}#{number} of {slug} is now {now} on {board}."
        )),
        Err(why) => why.failed_as(scoped).into(),
    }
}

/// What `gh issue list` is asked of each issue a round of the items lists: the cheap fields
/// alone; the comments are read one issue at a time (`Tickets::detail`).
const LIST_FIELDS: &str =
    "number,title,state,author,assignees,labels,milestone,url,updatedAt,createdAt";
/// What a round of the items asks Jira of each work item. `acli` refuses `updated` and `created`
/// in `--fields` (`docs/tickets.md`): a date is read when its output holds one, never asked for.
const ITEM_JIRA_FIELDS: &str = "key,summary,status,assignee,reporter,labels,issuetype,priority";
const ALL_COUNT: usize = 1000;
/// How many work items of a Jira project a round reads at most, page after page (`--paginate`):
/// a project of a few thousand is read whole, one beyond is cut, and its note says so.
const JIRA_ALL: usize = 10_000;

/// The tickets of a project's tracker as the items read them (`docs/items.md`): its sign-in
/// checked once.
pub enum Tickets {
    GitHub { forge: Forge, repository: String },
    Jira { site: String, projects: Vec<String> },
}

impl Tickets {
    /// Ready to read: GitHub's repository declared and agreeing with its remote, `gh` signed in;
    /// `acli` signed in to the tracker's site.
    pub async fn open(project: &Project, now: bool) -> Result<Tickets, String> {
        match project.tracker.as_ref().ok_or(NO_TRACKER)? {
            ProjectTracker::Github { repository } => {
                let forge = github_of(project, repository).await?;
                match now {
                    true => forge::signed_in().await?,
                    false => forge::shared::signed_in().await?,
                }
                Ok(Tickets::GitHub {
                    forge,
                    repository: repository.clone(),
                })
            }
            ProjectTracker::Jira { site, projects, .. } => {
                jira_site(site, "read").await?;
                Ok(Tickets::Jira {
                    site: site.clone(),
                    projects: projects.clone(),
                })
            }
        }
    }

    /// The forge whose user `mine` is said of: GitHub's; Jira says it in its own search.
    pub fn forge(&self) -> Option<&Forge> {
        match self {
            Tickets::GitHub { forge, .. } => Some(forge),
            Tickets::Jira { .. } => None,
        }
    }

    /// The tickets that changed since `since` (milliseconds), all of them without it, whatever
    /// their state and whoever opened them, with their cheap fields. An issue stored that GitHub
    /// now lists in another repository (transferred) is no longer the tracker's: it is closed.
    pub async fn list(
        &self,
        since: Option<u64>,
        now: u64,
        stored: &[flottille_core::item::Item],
    ) -> Result<crate::items::Listing, String> {
        let (forge, repository) = match self {
            Tickets::Jira { site, projects } => {
                let mut items = Vec::new();
                let mut notes = Vec::new();
                let mut log = Vec::new();
                for key in projects {
                    let (found, cut, said) = changed_work_items(site, key, since, now).await?;
                    items.extend(found);
                    log.push(said);
                    if cut {
                        notes.push(format!(
                            "only the {JIRA_ALL} most recently updated work items of {key} are \
                             listed, and which are yours among them"
                        ));
                    }
                }
                return Ok(crate::items::Listing {
                    items,
                    note: (!notes.is_empty()).then(|| notes.join("; ")),
                    details: true,
                    log,
                });
            }
            Tickets::GitHub { forge, repository } => (forge, repository),
        };
        let repo = forge.gh_repository();
        let search =
            since.map(|since| format!("updated:>={}", crate::session_read::shown_date(since)));
        let mut args = vec![
            "issue",
            "list",
            "-R",
            &repo,
            "--state",
            "all",
            "--limit",
            forge::ALL,
        ];
        if let Some(search) = &search {
            args.extend(["--search", search]);
        }
        args.extend(["--json", LIST_FIELDS]);
        let issues = forge::gh_json(&args).await?;
        let issues = issues.as_array().cloned().unwrap_or_default();
        let mut items = Vec::new();
        for issue in &issues {
            let Some(number) = issue["number"].as_u64() else {
                continue;
            };
            match listed_issue(&repo, repository, issue) {
                Some(fetched) => items.push(fetched),
                // Only the tracker's repository's issues are kept, whatever `gh` answered.
                None => {
                    let key = number.to_string();
                    if let Some(gone) = stored.iter().find(|item| item.key == key) {
                        items.push(crate::items::Fetched::removed(gone.clone()));
                    }
                }
            }
        }
        Ok(crate::items::Listing {
            items,
            note: (issues.len() >= ALL_COUNT).then(|| {
                format!(
                    "only the newest {ALL_COUNT} issues are listed; older ones, if any, are not"
                )
            }),
            details: true,
            log: Vec::new(),
        })
    }

    /// The issue `number` of GitHub as a list says it, read alone; none when it is no longer the
    /// tracker's.
    pub async fn one(&self, number: u64) -> Result<Option<crate::items::Fetched>, String> {
        let Tickets::GitHub { forge, repository } = self else {
            return Ok(None);
        };
        let (repo, number) = (forge.gh_repository(), number.to_string());
        let args = ["issue", "view", &number, "-R", &repo, "--json", LIST_FIELDS];
        match forge::gh_json(&args).await {
            Ok(issue) => Ok(listed_issue(&repo, repository, &issue)),
            Err(error) if forge::not_found(&error) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// The stored open issues that GitHub no longer lists open, each read alone (`forge::swept`):
    /// a deleted one is not found, a transferred one answers with another repository's url.
    /// Jira has none to find this way.
    pub async fn swept(
        &self,
        stored: &[flottille_core::item::Item],
        listed: &[crate::items::Fetched],
    ) -> Result<Vec<crate::items::Fetched>, String> {
        let Tickets::GitHub { forge, repository } = self else {
            return Ok(Vec::new());
        };
        let repo = forge.gh_repository();
        forge::swept("issue", &repo, LIST_FIELDS, stored, listed, |issue| {
            listed_issue(&repo, repository, issue)
        })
        .await
    }

    /// Reads the description and the comments of a listed issue; false when GitHub no longer has
    /// it.
    pub async fn detail(&self, fetched: &mut crate::items::Fetched) -> Result<bool, String> {
        let forge = match self {
            Tickets::GitHub { forge, .. } => forge,
            // Jira's list carries no comment: a work item's are read by itself, as its live read
            // does (`read_work_item`), only for the ones a subscription follows.
            Tickets::Jira { site, .. } => {
                let item = viewed(&fetched.item.key, site, "comment,attachment").await?;
                let comments = work_item_comments(&item["fields"]);
                fetched.comments = comments_said(&comments);
                fetched.item.details["comments"] = json!(comments.len());
                fetched.detailed = true;
                return Ok(true);
            }
        };
        let viewed = match forge::gh_json(&[
            "issue",
            "view",
            &fetched.item.key,
            "-R",
            &forge.gh_repository(),
            "--json",
            "comments,body",
        ])
        .await
        {
            Ok(viewed) => viewed,
            Err(error) if forge::not_found(&error) => return Ok(false),
            Err(error) => return Err(error),
        };
        fetched.item.details["description"] = json!(said(&viewed["body"]));
        fetched.comments = viewed["comments"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|comment| {
                crate::items::Said::of(&forge::Comment {
                    author: said(&comment["author"]["login"]),
                    handle: None,
                    state: None,
                    body: said(&comment["body"]),
                    bot: forge::is_bot(&comment["author"]),
                    at: comment["createdAt"]
                        .as_str()
                        .and_then(crate::session_read::form),
                    id: comment["url"].as_str().and_then(crate::posts::comment_id),
                    recorded: false,
                })
            })
            .collect();
        fetched.item.details["comments"] = json!(fetched.comments.len());
        fetched.detailed = true;
        Ok(true)
    }
}

/// An issue as `gh issue list --json LIST_FIELDS` says it, of the repository `repository` of the
/// project (`repo` for `gh`); none when it is another repository's (transferred there).
fn listed_issue(repo: &str, repository: &str, issue: &Value) -> Option<crate::items::Fetched> {
    let number = issue["number"].as_u64()?;
    let ours = format!("https://{repo}/issues/").to_lowercase();
    if !issue["url"]
        .as_str()
        .is_some_and(|url| url.to_lowercase().starts_with(&ours))
    {
        return None;
    }
    Some(crate::items::Fetched {
        item: flottille_core::item::Item {
            project: String::new(),
            kind: "ticket".into(),
            source: "github".into(),
            repository: repository.to_owned(),
            key: number.to_string(),
            title: said(&issue["title"]),
            state: said(&issue["state"]).to_lowercase(),
            author: Some(said(&issue["author"]["login"])).filter(|name| !name.is_empty()),
            assignees: forge::names_of(&issue["assignees"], "login"),
            labels: forge::names_of(&issue["labels"], "name"),
            url: issue["url"].as_str().map(masked),
            updated_at: issue["updatedAt"].as_str().map(masked),
            seen_at: 0,
            mine: false,
            details: match said(&issue["milestone"]["title"]).as_str() {
                "" => json!({}),
                milestone => json!({"milestone": milestone}),
            },
            checks: Vec::new(),
        },
        comments: Vec::new(),
        reviews: Vec::new(),
        created_at: issue["createdAt"]
            .as_str()
            .and_then(crate::session_read::form),
        detailed: false,
        merged_by: None,
    })
}

/// The work items of the Jira project `key` updated since `since`, and whether the list was cut
/// at its cap. The time is given to JQL as minutes before now (`updated >= "-12m"`), which Jira
/// reads the same whatever the time zone of the user's profile, where a date would be read in it.
/// The user's own are those a second search with `currentUser()` finds, in the same window: Jira
/// says who the user is without Flottille reading it. That search asks `summary` beside `key`:
/// asked `key` alone, `acli` prints `null` for each work item. With them, what the developer log
/// says of the two searches.
async fn changed_work_items(
    site: &str,
    key: &str,
    since: Option<u64>,
    now: u64,
) -> Result<(Vec<crate::items::Fetched>, bool, Value), String> {
    let mut query = format!("project = {}", jql_quoted(key));
    if let Some(since) = since {
        let minutes = now.saturating_sub(since).div_ceil(60_000).max(1);
        query.push_str(&format!(" AND updated >= \"-{minutes}m\""));
    }
    let (items, nulls) =
        jira_search(&format!("{query} ORDER BY updated DESC"), ITEM_JIRA_FIELDS).await?;
    // In the list's order: cut at the same bound, both keep the most recently updated, so that
    // each listed item of the user's is among those the second finds.
    let (theirs, mine_nulls) = jira_search(
        &format!(
            "{query} AND (assignee = currentUser() OR reporter = currentUser()) ORDER BY updated \
             DESC"
        ),
        "key,summary",
    )
    .await
    .map_err(|error| format!("{MINE_UNKNOWN}: {error}"))?;
    let mine: Vec<String> = theirs
        .iter()
        .filter_map(|item| item["key"].as_str().map(masked))
        .collect();
    // Those of the user's that are assigned to them, not only reported by them: one assigned to
    // someone else blocks the session that waits on it (`blocked`).
    let (assigned, assigned_nulls) = jira_search(
        &format!("{query} AND assignee = currentUser() ORDER BY updated DESC"),
        "key,summary",
    )
    .await
    .map_err(|error| format!("{MINE_UNKNOWN}: {error}"))?;
    let assigned: Vec<String> = assigned
        .iter()
        .filter_map(|item| item["key"].as_str().map(masked))
        .collect();
    let cut = items.len() >= JIRA_ALL || mine.len() >= JIRA_ALL;
    let logged = json!({"tracker": key, "listed": items.len(), "mine": mine.len(),
        "assigned": assigned.len(), "nulls": nulls + mine_nulls + assigned_nulls, "cut": cut,
        "bound": JIRA_ALL});
    let fetched = items
        .iter()
        // An item whose `self` names another site is not the tracker's (`list_work_items`).
        .filter(|item| {
            item.get("self").is_none_or(Value::is_null)
                || site_of(item).is_some_and(|from| answered_by(item, &from, site))
        })
        .filter_map(|item| {
            let fields = &item["fields"];
            let key = masked(item["key"].as_str()?);
            let name = |value: &Value| Some(said(value)).filter(|name| !name.is_empty());
            let mut details = json!({
                "status": name(&fields["status"]["name"]),
                "type": name(&fields["issuetype"]["name"]),
                "priority": name(&fields["priority"]["name"]),
                "category": name(&fields["status"]["statusCategory"]["key"]),
            });
            if mine.contains(&key) {
                details["assigned_to_me"] = json!(assigned.contains(&key));
            }
            Some(crate::items::Fetched {
                item: flottille_core::item::Item {
                    project: String::new(),
                    kind: "ticket".into(),
                    source: "jira".into(),
                    repository: String::new(),
                    url: Some(format!("https://{site}/browse/{key}")),
                    mine: mine.contains(&key),
                    key,
                    title: said(&fields["summary"]),
                    // Done, by its status's category, is closed; its status is in its details.
                    state: match fields["status"]["statusCategory"]["key"].as_str() {
                        Some("done") => "closed".into(),
                        _ => "open".into(),
                    },
                    author: name(&fields["reporter"]["displayName"]),
                    assignees: name(&fields["assignee"]["displayName"])
                        .into_iter()
                        .collect(),
                    labels: fields["labels"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(said)
                        .collect(),
                    updated_at: fields["updated"].as_str().map(masked),
                    seen_at: 0,
                    details,
                    checks: Vec::new(),
                },
                comments: Vec::new(),
                reviews: Vec::new(),
                created_at: fields["created"].as_str().and_then(crate::items::time_ms),
                detailed: false,
                merged_by: None,
            })
        })
        .collect();
    Ok((fetched, cut, logged))
}

/// What a failed read of the user's own work items begins with: then who the user is cannot be
/// told (`items::mine_unknown`).
pub const MINE_UNKNOWN: &str = "which work items are yours could not be read";

/// `acli jira workitem search` of `query`, every page of it up to `JIRA_ALL`: the items, and how
/// many it answered `null` (`searched`). `acli` documents no page size, nor whether `--limit`
/// alone reads past one page: `--paginate` is asked with it, assumed to stop at the limit, and
/// more than asked is cut here.
async fn jira_search(query: &str, fields: &str) -> Result<(Vec<Value>, usize), String> {
    let limit = JIRA_ALL.to_string();
    let (ok, stdout, stderr) = match acli(&[
        "jira",
        "workitem",
        "search",
        "--jql",
        query,
        "--fields",
        fields,
        "--json",
        "--paginate",
        "--limit",
        &limit,
    ])
    .await
    {
        Ok(output) => output,
        Err(Gh::Missing) => return Err("Flottille cannot find acli".into()),
        Err(Gh::Failed(why) | Gh::Cut(why)) => {
            return Err(format!("acli jira workitem search: {why}"));
        }
    };
    if !ok {
        let said = stderr.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
        return Err(format!(
            "acli jira workitem search failed: {}",
            masked_cut(said, 300)
        ));
    }
    let found: Value = serde_json::from_str(&stdout)
        .map_err(|error| format!("acli jira workitem search answered what is not JSON: {error}"))?;
    let (mut items, nulls) = searched(&found)?;
    items.truncate(JIRA_ALL);
    Ok((items, nulls))
}

/// The work items of a search's answer, and how many it said as `null`, which are left out:
/// `acli` prints `null` for a work item it was asked nothing of it can print (`--fields key`
/// alone). An answer of nothing but `null` is no answer, never "none".
fn searched(found: &Value) -> Result<(Vec<Value>, usize), String> {
    let all = found
        .as_array()
        .or(found["issues"].as_array())
        .cloned()
        .unwrap_or_default();
    let nulls = all.iter().filter(|item| item.is_null()).count();
    if nulls > 0 && nulls == all.len() {
        return Err(format!(
            "acli jira workitem search answered {nulls} work items, each as null: nothing of \
             them could be read"
        ));
    }
    Ok((
        all.into_iter().filter(|item| !item.is_null()).collect(),
        nulls,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_search_answer_counts_its_nulls_and_one_of_nothing_but_nulls_is_no_answer() {
        let (items, nulls) = searched(&json!([{"key": "ABC-1"}, null])).unwrap();
        assert_eq!((items, nulls), (vec![json!({"key": "ABC-1"})], 1));
        let (items, nulls) = searched(&json!({"issues": []})).unwrap();
        assert_eq!((items.len(), nulls), (0, 0));
        let refused = searched(&json!([null, null])).unwrap_err();
        assert!(refused.contains("2 work items, each as null"), "{refused}");
    }

    #[test]
    fn a_document_is_its_paragraphs_and_list_items_as_plain_text_and_its_media_as_lines() {
        let document = json!({"type": "doc", "version": 1, "content": [
            {"type": "heading", "attrs": {"level": 2}, "content": [{"type": "text", "text": "Goal"}]},
            {"type": "paragraph", "content": [
                {"type": "text", "text": "Let users "},
                {"type": "text", "text": "log in", "marks": [{"type": "strong"}]},
                {"type": "hardBreak"},
                {"type": "mention", "attrs": {"id": "1", "text": "@alice"}}
            ]},
            {"type": "bulletList", "content": [
                {"type": "listItem", "content": [{"type": "paragraph", "content": [{"type": "text", "text": "form"}]}]},
                {"type": "listItem", "content": [{"type": "paragraph", "content": [{"type": "text", "text": "session"}]}]}
            ]},
            {"type": "orderedList", "content": [
                {"type": "listItem", "content": [{"type": "paragraph", "content": [{"type": "text", "text": "ship"}]}]}
            ]},
            {"type": "mediaSingle", "content": [{"type": "media", "attrs": {"id": "x"}}]}
        ]});

        assert_eq!(
            document_text(&document),
            "## Goal\n\nLet users **log in**\n@alice\n\n- form\n- session\n\n1. ship\n\n\
             [file: unnamed, not shown]"
        );
        assert_eq!(
            document_text(&json!("plain <b>text</b>")),
            "plain <b>text</b>"
        );
        assert_eq!(document_text(&Value::Null), "");
    }

    #[test]
    fn the_site_of_acli_s_sign_in_is_its_site_line_alone() {
        let status =
            "✓ Authenticated\n  Site: Example.atlassian.net\n  Email: someone@example.com\n";
        assert_eq!(
            signed_in_site(status).as_deref(),
            Some("example.atlassian.net")
        );
        assert_eq!(
            signed_in_site("  site: https://other.atlassian.net/").as_deref(),
            Some("other.atlassian.net")
        );
        assert_eq!(signed_in_site("✓ Authenticated\n"), None);
    }

    #[test]
    fn a_self_link_on_the_site_or_an_atlassian_host_is_taken_and_another_site_is_not() {
        let taken = |link: &str| {
            let item = json!({"self": link});
            answered_by(&item, &site_of(&item).unwrap(), "acme.atlassian.net")
        };

        assert!(taken("https://Acme.atlassian.net/rest/api/3/issue/1"));
        assert!(taken(
            "https://jira-prod-xx-1-1.prod.atl-paas.net/rest/api/3/issue/1"
        ));
        assert!(taken(
            "https://api.atlassian.com/ex/jira/0f1e2d3c-aaaa-4bbb-8ccc-123456789abc/rest/api/3/issue/1"
        ));
        assert!(!taken("https://other.atlassian.net/rest/api/3/issue/1"));
        assert!(!taken(
            "https://api.atlassian.com/ex/confluence/0f1e/wiki/1"
        ));
        assert!(!taken(
            "https://atl-paas.net.example.com/rest/api/3/issue/1"
        ));
    }

    #[test]
    fn a_work_item_gives_its_title_status_description_and_comments() {
        let item = json!({
            "key": "ABC-123", "self": "https://acme.atlassian.net/rest/api/3/issue/10001",
            "fields": {
                "summary": "Add the login page", "status": {"name": "In Progress"},
                "description": {"type": "doc", "content": [{"type": "paragraph", "content": [{"type": "text", "text": "Do it"}]}]},
                "comment": {"comments": [
                    {"author": {"displayName": "Alice"}, "created": "2026-10-01T10:00:00.000+0000",
                     "body": {"type": "doc", "content": [{"type": "paragraph", "content": [{"type": "text", "text": "On it"}]}]}}
                ]}
            }
        });

        let ticket = work_item("ABC-123", &item, "acme.atlassian.net");

        assert_eq!(ticket.title, "Add the login page");
        assert_eq!(ticket.state, "In Progress");
        assert_eq!(ticket.description, "Do it");
        assert_eq!(
            ticket.url.as_deref(),
            Some("https://acme.atlassian.net/browse/ABC-123")
        );
        assert_eq!(ticket.comments[0].author, "Alice");
        assert_eq!(ticket.comments[0].body, "On it");
    }

    fn media(alt: &str) -> Value {
        json!({"type": "mediaSingle", "content": [
            {"type": "media", "attrs": {"alt": alt, "type": "file",
                "id": "00000000-0000-4000-8000-000000000001"}}]})
    }

    fn attachment(name: &str, mime: Option<&str>) -> Value {
        json!({"id": "10001", "filename": name, "mimeType": mime, "size": 97717,
            "created": "2026-01-01T12:00:00.000+0100", "author": {"displayName": "Ana Example"},
            "content": "https://example.atlassian.net/rest/api/3/attachment/content/10001"})
    }

    #[test]
    fn an_image_in_a_jira_description_is_named_where_it_stands() {
        let item = json!({"fields": {
            "description": {"type": "doc", "content": [
                {"type": "paragraph", "content": [{"type": "text", "text": "Mock-up:"}]},
                media("mock-up.png"),
            ]},
        }});

        let ticket = work_item("ABC-1", &item, "acme.atlassian.net");

        assert_eq!(
            ticket.description,
            "Mock-up:\n\n[image: mock-up.png, not shown: ask the user to paste it if it matters]"
        );
    }

    #[test]
    fn a_media_is_an_image_or_a_file_as_its_attachment_says() {
        let item = json!({"fields": {
            "comment": {"comments": [{"author": {"displayName": "Bob"}, "body":
                {"type": "doc", "content": [media("shot.bin"), media("scan.png")]}}]},
            "attachment": [attachment("shot.bin", Some("image/png")),
                attachment("scan.png", Some("application/pdf"))],
        }});

        let ticket = work_item("ABC-1", &item, "acme.atlassian.net");

        assert_eq!(
            ticket.comments[0].body,
            "[image: shot.bin, not shown: ask the user to paste it if it matters]\n\n\
             [file: scan.png, not shown]"
        );
    }

    #[test]
    fn a_jira_work_item_lists_its_attachments() {
        let item = json!({"fields": {
            "attachment": [attachment("image-20260101-120000.png", Some("image/png")),
                attachment("design.pdf", None)],
        }});

        let ticket = work_item("ABC-1", &item, "acme.atlassian.net");
        let text = ticket.text(false, None, None);

        assert_eq!(ticket.attachments.len(), 2);
        assert!(
            text.ends_with(
                "\nAttachments (2), named but not shown: the user can paste one into the \
                 conversation:\n\
                 - image-20260101-120000.png, image/png, 95.4 KiB, by Ana Example, \
                 2026-01-01T12:00:00.000+0100\n\
                 - design.pdf, 95.4 KiB, by Ana Example, 2026-01-01T12:00:00.000+0100\n"
            ),
            "{text}"
        );
        // Never the address that needs the user's credentials.
        assert!(!text.contains("attachment/content"), "{text}");
        assert!(!ticket.to_json().to_string().contains("attachment/content"));
    }

    #[test]
    fn a_work_item_lists_at_most_thirty_attachments_and_counts_the_rest() {
        let files = (1..=32)
            .map(|n| attachment(&format!("file-{n}.pdf"), None))
            .collect::<Vec<_>>();
        let item = json!({"fields": {"attachment": files}});

        let ticket = work_item("ABC-1", &item, "acme.atlassian.net");
        let text = ticket.text(false, None, None);

        assert!(text.contains("\nAttachments (32), named"), "{text}");
        assert!(text.contains("- file-30.pdf, "), "{text}");
        assert!(!text.contains("file-31.pdf"), "{text}");
        assert!(text.ends_with("- … and 2 more\n"), "{text}");
    }

    #[test]
    fn a_work_item_with_thirty_attachments_lists_them_all() {
        let files = (1..=30)
            .map(|n| attachment(&format!("file-{n}.pdf"), None))
            .collect::<Vec<_>>();
        let item = json!({"fields": {"attachment": files}});

        let text = work_item("ABC-1", &item, "acme.atlassian.net").text(false, None, None);

        assert!(text.contains("- file-30.pdf, "), "{text}");
        assert!(!text.contains(" more"), "{text}");
    }

    #[test]
    fn the_json_of_an_attachment_is_name_type_bytes_author_at() {
        let item = json!({"fields": {
            "attachment": [attachment("design.pdf", Some("application/pdf"))],
        }});

        let json = work_item("ABC-1", &item, "acme.atlassian.net").to_json();

        assert_eq!(
            json["attachments"],
            json!([{"name": "design.pdf", "type": "application/pdf", "bytes": 97717,
                "author": "Ana Example", "at": "2026-01-01T12:00:00.000+0100"}])
        );
    }

    #[test]
    fn a_work_item_with_no_attachment_says_nothing_of_them() {
        let item = json!({"fields": {"summary": "x"}});

        let text = work_item("ABC-1", &item, "acme.atlassian.net").text(false, None, None);

        assert!(!text.contains("Attachments"), "{text}");
    }

    #[test]
    fn a_work_item_gives_its_status_category_in_lower_case() {
        let item = json!({"fields": {"status": {"name": "Done",
            "statusCategory": {"key": "DONE"}}}});
        let none = json!({"fields": {"status": {"name": "Done"}}});

        let status = status_of(&item);

        assert_eq!(
            (status.name.as_str(), status.category.as_str()),
            ("Done", "done")
        );
        assert_eq!(
            work_item("ABC-1", &item, "acme.atlassian.net").category,
            "done"
        );
        assert_eq!(status_of(&none).category, "");
    }
}

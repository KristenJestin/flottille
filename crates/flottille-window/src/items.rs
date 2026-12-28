//! A project's pull requests and tickets (`docs/items.md`), as the daemon keeps them: the project
//! page's "Pull requests and tickets", two tabs, each a list with its filters (open, closed or
//! all, the user's own, a repository), and the detail of one in a dialog. Everything comes from
//! `items.list` and `items.show`, read again once the `item.*` and `items.forgotten` events that
//! say the project's changed go quiet: the window never asks a forge or a tracker itself. A row unfolds when it
//! comes, folds away when it goes (a filter, a round), and moves to its place.

use crate::a11y::Told as _;
use crate::glyphs;
use crate::state::{AgentState, StateIcon, Status};
use std::collections::HashMap;
use std::time::Duration;

use gpui_design_system::fuzzy;
use gpui_design_system::motion::PANEL;
use gpui_design_system::{
    Block, Button, Card, EmptyLine, Field, FlatRow, Icon, LINE_GAP, LabelledLine, ListCard,
    ListRow, Listing, Segmented, Select, SelectOption, Switch, Type, changing, fade, icon, palette,
    presence, presence_of, space, tipped,
};
use gpui_kit::base::input::{InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, InteractiveElement, IntoElement,
    ParentElement, Pixels, Render, ScrollHandle, SharedString, Styled, Subscription, Task,
    TestSupportExt as _, WeakEntity, Window, div, point, px,
};
use serde_json::Value;

use crate::actions::Command;
use crate::commands::{perform_later, spaced, stack};
use crate::extensions::specs::{self, SpecsTab, WriteSpec};
use crate::model::ago;
use crate::project::repository_label;
use crate::project_settings::{Reveal, field_frame, styled_input};
use crate::session::MarkdownText;
use crate::shell::now_ms;

/// Which list a tab shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Pulls,
    Tickets,
}

impl Kind {
    /// The kind of an item, as the daemon says it.
    fn word(self) -> &'static str {
        match self {
            Kind::Pulls => "pull",
            Kind::Tickets => "ticket",
        }
    }

    fn index(self) -> usize {
        match self {
            Kind::Pulls => 0,
            Kind::Tickets => 1,
        }
    }
}

/// Which states the lists show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
    Open,
    Closed,
    All,
}

/// Since when a pull request was merged, as the filter offers it, in days; none for any.
pub const MERGED: [(&str, &str); 4] = [
    ("any", "Any time"),
    ("7", "Last 7 days"),
    ("30", "Last 30 days"),
    ("90", "Last 90 days"),
];

const SHOWN: [(&str, &str); 3] = [("open", "Open"), ("closed", "Closed"), ("all", "All")];

/// How long the `item.*` events must stop before the items are read again: a round says many at
/// once, and one read answers them all.
const QUIET: Duration = Duration::from_millis(300);

/// The most the list of a section is tall: about ten rows. A longer one scrolls inside itself.
pub const LIST_HEIGHT: Pixels = px(560.);

/// An item an event names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemKey {
    pub kind: String,
    /// Empty for a Jira work item.
    pub repository: String,
    pub key: String,
}

/// A pull request or a ticket, as `items.list` gives it.
#[derive(Clone, Debug, PartialEq)]
pub struct ItemRow {
    /// `pull` or `ticket`.
    pub kind: String,
    pub repository: String,
    /// Its number, or its Jira key.
    pub key: String,
    pub title: String,
    /// `open`, `draft`, `merged` or `closed`.
    pub state: String,
    /// A Jira work item's own status (`In Progress`).
    pub status: Option<String>,
    pub author: Option<String>,
    pub assignees: Vec<String>,
    pub url: Option<String>,
    /// When the forge says it last changed, RFC 3339 in UTC.
    pub updated_at: Option<String>,
    pub mine: bool,
    /// When a pull request was merged, as `updated_at`, and by whom, when its forge said it.
    pub merged_at: Option<String>,
    pub merged_by: Option<String>,
    /// A pull request's checks as one mark: `passing`, `failing` or `pending`; none without.
    pub ci: Option<String>,
}

impl ItemRow {
    pub fn of(value: &Value) -> Self {
        let text = |key: &str| value[key].as_str().unwrap_or_default().to_owned();
        let names = |key: &str| {
            value[key]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|name| name.as_str().map(str::to_owned))
                .collect()
        };
        Self {
            kind: text("kind"),
            repository: text("repository"),
            key: text("key"),
            title: text("title"),
            state: text("state"),
            status: value["details"]["status"].as_str().map(str::to_owned),
            author: value["author"].as_str().map(str::to_owned),
            assignees: names("assignees"),
            url: value["url"].as_str().map(str::to_owned),
            updated_at: value["updated_at"].as_str().map(str::to_owned),
            mine: value["mine"] == true,
            merged_at: value["details"]["merged_at"].as_str().map(str::to_owned),
            merged_by: value["details"]["merged_by"].as_str().map(str::to_owned),
            ci: ci_of(&value["checks"]),
        }
    }

    /// Its row's element id, the same while it is the same item.
    pub fn id(&self) -> String {
        let slug: String = format!("{}-{}-{}", self.kind, self.repository, self.key)
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        format!("item-{slug}")
    }

    /// `#12`, or a Jira key as it is.
    pub fn label(&self) -> String {
        match self.key.bytes().all(|b| b.is_ascii_digit()) {
            true => format!("#{}", self.key),
            false => self.key.clone(),
        }
    }

    pub(crate) fn closed(&self) -> bool {
        matches!(self.state.as_str(), "merged" | "closed")
    }

    /// What a search finds beside the title: the number with its hash, as it is typed or said.
    pub(crate) fn context(&self) -> String {
        format!("{} {}", self.label(), self.key)
    }

    /// Its state in words: a Jira status when it has one.
    pub(crate) fn state_said(&self) -> String {
        self.status.clone().unwrap_or_else(|| self.state.clone())
    }

    fn is(&self, item: &ItemKey) -> bool {
        self.kind == item.kind && self.repository == item.repository && self.key == item.key
    }

    /// Whether its state tells it apart from the other rows `shown` lists: a draft among open
    /// pull requests, merged or closed among closed ones, any among all; a Jira status always.
    fn says_state(&self, shown: Shown) -> bool {
        self.status.is_some()
            || match shown {
                Shown::Open => self.state == "draft",
                Shown::Closed => self.kind == "pull",
                Shown::All => true,
            }
    }

    /// The labelled values of its row: its number, its state where it tells the rows apart, who
    /// opened it, who it is assigned to, its repository when the project has several, and when
    /// it last changed.
    fn facts(
        &self,
        project: &str,
        repositories: usize,
        shown: Shown,
        now: u64,
    ) -> Vec<(&'static str, String)> {
        let mut facts = vec![("", self.label())];
        if self.says_state(shown) {
            facts.push(("State", self.state_said()));
        }
        if let Some(author) = &self.author {
            facts.push(("Author", author.clone()));
        }
        if !self.assignees.is_empty() {
            facts.push(("Assignee", self.assignees.join(", ")));
        }
        if repositories > 1 && !self.repository.is_empty() {
            facts.push(("Repository", repository_label(project, &self.repository)));
        }
        let merged = self.merged_at.as_deref().and_then(utc_ms);
        if merged.is_some() || self.merged_by.is_some() {
            let at = merged.map(|at| ago_said(now, at));
            let by = self.merged_by.as_ref().map(|by| format!("by {by}"));
            let said: Vec<String> = at.into_iter().chain(by).collect();
            facts.push(("Merged", said.join(" ")));
        }
        if let Some(at) = self.updated_at.as_deref().and_then(utc_ms) {
            facts.push(("Updated", ago_said(now, at)));
        }
        facts
    }
}

/// The checks as one mark: `failing` when one fails, else `pending` while one runs, else
/// `passing`; none without checks.
fn ci_of(checks: &Value) -> Option<String> {
    let states: Vec<&str> = checks
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|check| check["state"].as_str())
        .collect();
    let any = |state: &str| states.contains(&state);
    match () {
        _ if states.is_empty() => None,
        _ if any("failing") => Some("failing".into()),
        _ if any("pending") => Some("pending".into()),
        _ if any("stopped") => Some("stopped".into()),
        _ => Some("passing".into()),
    }
}

/// The state that draws one check: a skipped one is stopped.
fn check_state(state: &str) -> AgentState {
    match state {
        "skipped" => AgentState::Stopped,
        state => ci_state(state),
    }
}

/// The state that draws a CI mark: a spinner, a check, a cross.
fn ci_state(ci: &str) -> AgentState {
    match ci {
        "failing" => AgentState::Failed,
        "pending" => AgentState::Running,
        "stopped" => AgentState::Stopped,
        _ => AgentState::Completed,
    }
}

/// `3h ago`, `now`.
fn ago_said(now: u64, then: u64) -> String {
    match ago(now, then) {
        now if now == "now" => now,
        ago => format!("{ago} ago"),
    }
}

/// An RFC 3339 time in UTC, as the daemon stores `updated_at` (`2026-11-01T10:00:00Z`, with its
/// milliseconds when it has some), in milliseconds since 1970.
fn utc_ms(text: &str) -> Option<u64> {
    let (day, clock) = text.strip_suffix('Z')?.split_once('T')?;
    let mut day = day.split('-').map(|n| n.parse::<i64>().ok());
    let (year, month, mday) = (day.next()??, day.next()??, day.next()??);
    let (clock, millis) = match clock.split_once('.') {
        Some((clock, fraction)) => (
            clock,
            format!("{fraction:0<3}").get(..3)?.parse::<i64>().ok()?,
        ),
        None => (clock, 0),
    };
    let mut clock = clock.split(':').map(|n| n.parse::<i64>().ok());
    let (hours, minutes, seconds) = (clock.next()??, clock.next()??, clock.next()??);
    // Howard Hinnant's `days_from_civil`.
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + mday - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    let ms = ((days * 86_400 + hours * 3600 + minutes * 60 + seconds) * 1000) + millis;
    u64::try_from(ms).ok()
}

/// A source of the project's items, as `items.list` says it.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    /// `pull` or `ticket`.
    pub kind: String,
    /// A repository's path, or `tracker`.
    pub target: String,
    /// Why its last round failed.
    pub problem: Option<String>,
    /// Why it cannot tell which of its items are the user's.
    pub mine_unknown: Option<String>,
}

/// What a read of the project's items gave: the items, their sources, and what the project
/// declares (the repositories whose forge is set, whether a tracker is).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Read {
    pub items: Vec<ItemRow>,
    pub sources: Vec<Source>,
    pub forges: Vec<String>,
    pub tracker: bool,
    /// Every repository of the project, by its path.
    pub repositories: Vec<String>,
}

impl Read {
    /// `items.list`'s answer and `project.settings`'.
    pub fn of(listed: &Value, settings: &Value) -> Self {
        Self {
            items: listed["items"]
                .as_array()
                .into_iter()
                .flatten()
                .map(ItemRow::of)
                .collect(),
            sources: listed["sources"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|source| Source {
                    kind: source["kind"].as_str().unwrap_or_default().to_owned(),
                    target: source["target"].as_str().unwrap_or_default().to_owned(),
                    problem: source["problem"].as_str().map(str::to_owned),
                    mine_unknown: source["mine_unknown"].as_str().map(str::to_owned),
                })
                .collect(),
            forges: settings["repositories"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|repository| !repository["forge"].is_null())
                .filter_map(|repository| repository["path"].as_str().map(str::to_owned))
                .collect(),
            tracker: !settings["tracker"].is_null(),
            repositories: settings["repositories"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|repository| repository["path"].as_str().map(str::to_owned))
                .collect(),
        }
    }
}

/// A comment or a review of an item's detail.
pub struct Said {
    /// `dana: Looks good`, what the line says to a reader.
    pub said: String,
    pub author: String,
    /// `changes requested`: a review's verdict.
    pub verdict: Option<String>,
    pub by_agent: bool,
    text: MarkdownText,
}

/// A check of an item's detail, its state drawn with the mark of the rows.
pub struct CheckLine {
    pub name: String,
    pub state: String,
    pub link: Option<String>,
    pub status: Entity<Status>,
    mark: Entity<StateIcon>,
}

/// What an item's detail says of its description.
pub enum Description {
    /// The item was never read in full (closed at a first round, stored before descriptions
    /// were kept, a Jira work item): what its author wrote is not known.
    NotRead,
    /// Read, and its author wrote nothing.
    Empty,
    Text(String, MarkdownText),
}

/// What `items.show` gave of one item, and its texts drawn.
pub struct Full {
    pub head: Option<String>,
    pub base: Option<String>,
    pub labels: Vec<String>,
    pub description: Description,
    pub checks: Vec<CheckLine>,
    pub said: Vec<Said>,
    /// The comments and reviews older than those kept.
    pub older: u64,
}

impl Full {
    fn of(item: &Value, cx: &mut App) -> Self {
        let details = &item["details"];
        let text = |value: &Value| {
            value
                .as_str()
                .filter(|text| !text.trim().is_empty())
                .map(str::to_owned)
        };
        let said = details["discussion"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|said| {
                let author = said["author"].as_str().unwrap_or_default().to_owned();
                let verdict = said["state"].as_str().map(str::to_owned);
                let by_agent = said["by_agent"] == true;
                let body = said["body"].as_str().unwrap_or_default();
                let mut who = author.clone();
                if by_agent {
                    who = format!("{who}, posted by an agent");
                }
                if let Some(verdict) = &verdict {
                    who = format!("{who}, {verdict}");
                }
                Said {
                    said: format!("{who}: {body}"),
                    author,
                    verdict,
                    by_agent,
                    text: MarkdownText::new(body, cx),
                }
            })
            .collect();
        Self {
            head: text(&details["head"]),
            base: text(&details["base"]),
            labels: item["labels"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|label| label.as_str().map(str::to_owned))
                .collect(),
            description: match (details.get("description"), text(&details["description"])) {
                (None, _) => Description::NotRead,
                (Some(_), None) => Description::Empty,
                (Some(_), Some(description)) => {
                    let drawn = MarkdownText::new(&description, cx);
                    Description::Text(description, drawn)
                }
            },
            checks: item["checks"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|check| {
                    let state = check["state"].as_str().unwrap_or_default().to_owned();
                    let status = cx.new(|_| Status::new(check_state(&state)));
                    let mark = cx.new(|cx| StateIcon::new(status.clone(), cx));
                    CheckLine {
                        name: check["name"].as_str().unwrap_or_default().to_owned(),
                        state,
                        link: check["link"].as_str().map(str::to_owned),
                        status,
                        mark,
                    }
                })
                .collect(),
            said,
            older: details["discussion_older"].as_u64().unwrap_or(0),
        }
    }
}

/// The item whose detail is shown: its row at once, the rest once `items.show` answers.
pub struct Detail {
    pub row: ItemRow,
    pub full: Option<Result<Full, String>>,
    /// The last `items.show` asked of it: an older answer is dropped.
    asked: u64,
    /// It is no longer in what `items.list` answers.
    pub gone: bool,
}

impl Detail {
    /// Whether `items.show` answered.
    pub fn read(&self) -> bool {
        self.full.is_some()
    }
}

/// The project page's Pull requests, Tickets and Specs tabs: the page draws the tabs, this the
/// one chosen.
pub struct ProjectItems {
    shell: crate::commands::ShellOf,
    project: String,
    read: Option<Result<Read, String>>,
    tab: Kind,
    shown: Shown,
    mine: bool,
    /// What the search field holds: the rows whose key or title do not match it are not listed.
    query: String,
    /// The search field, made on the first frame (a text field needs the window).
    search: Option<Entity<Search>>,
    /// The repository whose pull requests alone are listed.
    repository: Option<String>,
    /// Whose pull requests alone are listed.
    author: Option<String>,
    /// Since when those listed were merged, an index of [`MERGED`].
    merged: usize,
    /// The workspace each pull request is of, by its repository and number, as the page last read
    /// the workspaces: its row says `in <workspace>`.
    workspaces: HashMap<(String, String), String>,
    /// The rows as drawn, one list per tab: a row that leaves folds away before it is gone.
    lists: [Listing<ItemRow>; 2],
    /// The CI mark of each pull request that has or had checks, by its row's id: its own view,
    /// so a spinner turning redraws it alone; kept while the row is, so it fades out when its
    /// checks go.
    marks: HashMap<String, CiMark>,
    /// The list's scroll, which a read keeps and a change of tab or filter takes back to the top.
    scroll: ScrollHandle,
    detail: Option<Detail>,
    detail_open: bool,
    /// The Specs tab is the one chosen, while Specs is on in the project.
    specs_chosen: bool,
    /// The Specs tab, made the first time it is drawn.
    specs: Option<Entity<SpecsTab>>,
    /// "Write the spec" of a ticket.
    write_spec: Entity<WriteSpec>,
    /// The last read asked (`items.list` or `items.show`), and the `items.list` last applied.
    asked: u64,
    listed_at: u64,
    /// An item asked from elsewhere (a bot's task, a memory's source) before the list was read:
    /// its kind's word (`pull`, `ticket`) and its number or key; opened once it is listed.
    wanted: Option<(String, String)>,
    lists_asked: usize,
    /// An event came: what it changed is read again once they go quiet.
    stale_list: bool,
    stale_detail: bool,
    quiet: Option<Task<()>>,
}

struct CiMark {
    status: Entity<Status>,
    icon: Entity<StateIcon>,
    /// The pull request has checks now.
    on: bool,
}

impl ProjectItems {
    pub fn new(shell: crate::commands::ShellOf, project: String, cx: &mut Context<Self>) -> Self {
        let write_spec = {
            let (shell, project) = (shell.clone(), project.clone());
            cx.new(|_| WriteSpec::new(shell, project))
        };
        Self {
            shell,
            project,
            read: None,
            tab: Kind::Pulls,
            shown: Shown::Open,
            mine: true,
            query: String::new(),
            search: None,
            repository: None,
            author: None,
            merged: 0,
            workspaces: HashMap::new(),
            lists: [Listing::default(), Listing::default()],
            marks: HashMap::new(),
            scroll: ScrollHandle::new(),
            detail: None,
            detail_open: false,
            specs_chosen: false,
            specs: None,
            write_spec,
            asked: 0,
            listed_at: 0,
            wanted: None,
            lists_asked: 0,
            stale_list: false,
            stale_detail: false,
            quiet: None,
        }
    }

    pub fn project(&self) -> &str {
        &self.project
    }

    /// The scroll of the list.
    pub fn list_scroll(&self) -> &ScrollHandle {
        &self.scroll
    }

    /// The search field, once the section has been drawn.
    pub fn search_field(&self, cx: &App) -> Option<Entity<InputState>> {
        Some(self.search.as_ref()?.read(cx).field.clone())
    }

    /// Asks the daemon for the items.
    pub fn read(&mut self, cx: &mut App) {
        self.asked += 1;
        self.lists_asked += 1;
        let (project, asked) = (self.project.clone(), self.asked);
        perform_later(&self.shell, Command::Items { project, asked }, cx);
    }

    /// How many times the items were asked of the daemon.
    pub fn lists_asked(&self) -> usize {
        self.lists_asked
    }

    /// An event says the project's items changed, and which when it names one: the items, and
    /// the detail shown when it is that one, are read again once the events go quiet.
    pub fn changed(&mut self, item: Option<ItemKey>, cx: &mut Context<Self>) {
        self.stale_list = true;
        if let (Some(item), Some(detail)) = (&item, &self.detail)
            && self.detail_open
            && detail.row.is(item)
        {
            self.stale_detail = true;
        }
        self.quiet = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(QUIET).await;
            this.update(cx, |this, cx| this.quieted(cx)).ok();
        }));
    }

    fn quieted(&mut self, cx: &mut Context<Self>) {
        self.quiet = None;
        if std::mem::take(&mut self.stale_list) {
            self.read(cx);
        }
        if std::mem::take(&mut self.stale_detail) && self.detail_open {
            self.ask_detail(cx);
        }
    }

    /// Asks the daemon for the detail shown.
    fn ask_detail(&mut self, cx: &mut App) {
        let Some(detail) = &mut self.detail else {
            return;
        };
        self.asked += 1;
        detail.asked = self.asked;
        let row = &detail.row;
        let command = Command::Item {
            project: self.project.clone(),
            kind: row.kind.clone(),
            key: row.key.clone(),
            repository: Some(row.repository.clone()).filter(|path| !path.is_empty()),
            asked: self.asked,
        };
        perform_later(&self.shell, command, cx);
    }

    /// Whether the daemon answered a read.
    pub fn is_read(&self) -> bool {
        self.read.is_some()
    }

    /// What the daemon answered to the read `asked`: dropped when a later one was applied, and
    /// nothing is drawn again when it is what was drawn.
    pub fn listed(&mut self, asked: u64, read: Result<Read, String>, cx: &mut Context<Self>) {
        if asked < self.listed_at {
            return;
        }
        self.listed_at = asked;
        if self.read.as_ref() == Some(&read) {
            return;
        }
        if let Ok(read) = &read {
            for row in &read.items {
                let id = row.id();
                let Some(ci) = &row.ci else {
                    if let Some(mark) = self.marks.get_mut(&id) {
                        mark.on = false;
                    }
                    continue;
                };
                let state = ci_state(ci);
                let mark = self.marks.entry(id).or_insert_with(|| {
                    let status = cx.new(|_| Status::new(state));
                    let icon = cx.new(|cx| StateIcon::new(status.clone(), cx));
                    CiMark {
                        status,
                        icon,
                        on: true,
                    }
                });
                mark.on = true;
                mark.status.update(cx, |status, cx| status.set(state, cx));
            }
            self.marks
                .retain(|id, _| read.items.iter().any(|row| &row.id() == id));
            if let Some(detail) = &mut self.detail {
                match read.items.iter().find(|row| row.id() == detail.row.id()) {
                    Some(row) => {
                        detail.row = row.clone();
                        detail.gone = false;
                    }
                    None => detail.gone = true,
                }
            }
            if self
                .repository
                .as_ref()
                .is_some_and(|path| !read.forges.contains(path))
            {
                self.repository = None;
            }
            if self.author.as_ref().is_some_and(|author| {
                !read
                    .items
                    .iter()
                    .any(|row| row.author.as_ref() == Some(author))
            }) {
                self.author = None;
            }
        }
        self.read = Some(read);
        self.open_wanted(cx);
        cx.notify();
    }

    /// Opens the detail of the pull request or the ticket `key` (`#212`, `api#212`, `ABC-41`), of
    /// the kind `word`, now when its list holds it, else once it is read.
    pub fn open_when_listed(&mut self, word: &str, key: &str, cx: &mut Context<Self>) {
        self.wanted = Some((word.to_owned(), key.to_owned()));
        self.open_wanted(cx);
    }

    fn open_wanted(&mut self, cx: &mut Context<Self>) {
        let Some((word, key)) = self.wanted.clone() else {
            return;
        };
        let number = key.rsplit('#').next().unwrap_or(&key).to_owned();
        // Among all that was read, whatever the filters and the search hide: the user asked for
        // this one.
        let found = match &self.read {
            Some(Ok(read)) => read
                .items
                .iter()
                .find(|row| row.kind == word && (row.key == number || row.label() == key))
                .cloned(),
            _ => None,
        };
        if let Some(row) = found {
            self.open_detail(row, cx);
        }
    }

    /// The item asked by `open_when_listed` is no longer waited for: the user went elsewhere.
    pub fn forget_wanted(&mut self) {
        self.wanted = None;
    }

    pub fn tab(&self) -> Kind {
        self.tab
    }

    /// Another list is read: from its top.
    fn to_the_top(&self) {
        self.scroll.set_offset(point(px(0.), px(0.)));
    }

    pub fn choose(&mut self, tab: Kind, cx: &mut Context<Self>) {
        self.wanted = None;
        self.tab = tab;
        self.specs_chosen = false;
        self.to_the_top();
        cx.notify();
    }

    /// How many rows each list keeps: the pull requests', the tickets'.
    pub fn counts(&self) -> [usize; 2] {
        [self.kept(Kind::Pulls).len(), self.kept(Kind::Tickets).len()]
    }

    /// How many specs the project has, while Specs is on in it: its tab shows then.
    pub fn specs_count(&self, cx: &App) -> Option<usize> {
        self.specs_on(cx).then(|| {
            self.shell
                .upgrade()
                .map(|shell| {
                    let registry = shell.read(cx).extensions().clone();
                    registry.read(cx).specs().of(&self.project).len()
                })
                .unwrap_or_default()
        })
    }

    /// The list chosen; none while it is Specs.
    pub fn chosen(&self, cx: &App) -> Option<Kind> {
        (!self.specs_shown(cx)).then_some(self.tab)
    }

    /// Which workspace each pull request is of: its row says it.
    pub fn set_workspaces(
        &mut self,
        workspaces: HashMap<(String, String), String>,
        cx: &mut Context<Self>,
    ) {
        if self.workspaces != workspaces {
            self.workspaces = workspaces;
            cx.notify();
        }
    }

    /// Chooses the Specs tab.
    pub fn choose_specs(&mut self, cx: &mut Context<Self>) {
        self.wanted = None;
        self.specs_chosen = true;
        cx.notify();
    }

    /// Whether the Specs tab is the one shown.
    pub fn specs_shown(&self, cx: &App) -> bool {
        self.specs_chosen && self.specs_on(cx)
    }

    /// Whether Specs is on in the project: its tab and the tickets' action show.
    fn specs_on(&self, cx: &App) -> bool {
        self.shell.upgrade().is_some_and(|shell| {
            shell
                .read(cx)
                .extensions()
                .read(cx)
                .active(specs::NAME, &self.project)
        })
    }

    /// What Specs lists changed: drawn again.
    pub fn extensions_moved(&mut self, cx: &mut Context<Self>) {
        if let Some(specs) = &self.specs {
            specs.update(cx, |_, cx| cx.notify());
        }
        cx.notify();
    }

    pub fn show(&mut self, shown: Shown, cx: &mut Context<Self>) {
        self.shown = shown;
        self.to_the_top();
        cx.notify();
    }

    pub fn toggle_mine(&mut self, cx: &mut Context<Self>) {
        self.mine = !self.mine;
        // "Mine" and an author are one choice, whose: the last one made.
        if self.mine {
            self.author = None;
        }
        self.to_the_top();
        cx.notify();
    }

    pub fn filter_repository(&mut self, repository: Option<String>, cx: &mut Context<Self>) {
        self.repository = repository;
        self.to_the_top();
        cx.notify();
    }

    /// Keeps the pull requests of `author` alone. Another's are none of the user's: "Mine" goes off.
    pub fn filter_author(&mut self, author: Option<String>, cx: &mut Context<Self>) {
        self.mine &= author.is_none();
        self.author = author;
        self.to_the_top();
        cx.notify();
    }

    /// Keeps the pull requests merged within the days of [`MERGED`] at `at`.
    pub fn filter_merged(&mut self, at: usize, cx: &mut Context<Self>) {
        self.merged = at.min(MERGED.len() - 1);
        self.to_the_top();
        cx.notify();
    }

    /// The merged pull requests read, and those of them whose forge said when (Bitbucket Cloud's
    /// list never does).
    fn merges(&self) -> (usize, usize) {
        let Some(Ok(read)) = &self.read else {
            return (0, 0);
        };
        let merged = || read.items.iter().filter(|row| row.state == "merged");
        let dated = merged().filter(|row| row.merged_at.is_some()).count();
        (merged().count(), dated)
    }

    /// Whether the filter of the merge's date is there: no open pull request has one, and where no
    /// date is known it would keep nothing.
    pub fn offers_merged(&self) -> bool {
        self.tab == Kind::Pulls && self.shown != Shown::Open && self.merges().1 > 0
    }

    /// Whether the pull requests are kept by the date of their merge now.
    fn keeps_merged(&self) -> bool {
        self.merged > 0 && self.offers_merged()
    }

    /// How many merged pull requests the filter leaves out for want of a date.
    fn undated_said(&self) -> Option<SharedString> {
        let (merged, dated) = self.merges();
        match merged - dated {
            _ if !self.keeps_merged() => None,
            0 => None,
            1 => Some("1 merged pull request has no known date: it is left out.".into()),
            n => Some(
                format!("{n} merged pull requests have no known date: they are left out.").into(),
            ),
        }
    }

    /// Those who opened the project's pull requests, by name.
    fn authors(&self) -> Vec<String> {
        let Some(Ok(read)) = &self.read else {
            return Vec::new();
        };
        let mut authors: Vec<String> = read
            .items
            .iter()
            .filter(|row| row.kind == Kind::Pulls.word())
            .filter_map(|row| row.author.clone())
            .collect();
        authors.sort_by_key(|author| author.to_lowercase());
        authors.dedup();
        authors
    }

    /// Why "Mine only" means nothing on the tab of `kind`: none of its sources can tell the
    /// user's items, each saying why. None while one of them can, or none was read yet.
    pub fn mine_unknown(&self, kind: Kind) -> Option<String> {
        let Some(Ok(read)) = &self.read else {
            return None;
        };
        let sources: Vec<&Source> = read
            .sources
            .iter()
            .filter(|source| source.kind == kind.word())
            .collect();
        let mut why: Vec<&str> = Vec::new();
        for source in &sources {
            let reason = source.mine_unknown.as_deref()?;
            if !why.contains(&reason) {
                why.push(reason);
            }
        }
        (!why.is_empty()).then(|| format!("Who you are is not known: {}", why.join("; ")))
    }

    /// The search field says `query`: only the rows whose key or title match it are listed.
    fn search(&mut self, query: String, cx: &mut Context<Self>) {
        if self.query == query {
            return;
        }
        self.query = query;
        self.to_the_top();
        cx.notify();
    }

    /// The rows of `kind` the filters keep, before the search, the most recently changed first.
    fn narrowed(&self, kind: Kind) -> impl Iterator<Item = &ItemRow> {
        let read = match &self.read {
            Some(Ok(read)) => Some(read),
            _ => None,
        };
        // Left as chosen while the open ones are shown, which it says nothing of.
        let since = MERGED[self.merged]
            .0
            .parse::<u64>()
            .ok()
            .filter(|_| self.keeps_merged())
            .map(|days| now_ms().saturating_sub(days * 24 * 3_600_000));
        read.into_iter()
            .flat_map(|read| read.items.iter())
            .filter(move |row| row.kind == kind.word())
            .filter(|row| match self.shown {
                Shown::Open => !row.closed(),
                Shown::Closed => row.closed(),
                Shown::All => true,
            })
            .filter(move |row| !self.mine || self.mine_unknown(kind).is_some() || row.mine)
            .filter(move |row| {
                kind == Kind::Tickets
                    || self
                        .repository
                        .as_ref()
                        .is_none_or(|path| &row.repository == path)
            })
            .filter(move |row| {
                kind == Kind::Tickets
                    || self.author.is_none()
                    || self.author.as_ref() == row.author.as_ref()
            })
            .filter(move |row| match since {
                Some(since) if kind == Kind::Pulls => row
                    .merged_at
                    .as_deref()
                    .and_then(utc_ms)
                    .is_some_and(|at| at >= since),
                _ => true,
            })
    }

    /// What the search found of `row`: nothing when it does not match.
    fn found(&self, row: &ItemRow) -> Option<fuzzy::Match> {
        fuzzy::find(&self.query, &row.title, &row.context())
    }

    /// The rows of `kind` the filters and the search keep.
    fn kept(&self, kind: Kind) -> Vec<ItemRow> {
        self.narrowed(kind)
            .filter(|row| self.found(row).is_some())
            .cloned()
            .collect()
    }

    /// The rows the chosen tab lists now.
    pub fn rows(&self) -> Vec<ItemRow> {
        self.kept(self.tab)
    }

    /// The state the CI mark of the row `id` draws; none while its pull request has no checks.
    pub fn ci_state(&self, id: &str, cx: &App) -> Option<AgentState> {
        self.marks
            .get(id)
            .filter(|mark| mark.on)
            .map(|mark| mark.status.read(cx).state())
    }

    pub fn detail(&self) -> Option<&Detail> {
        self.detail.as_ref()
    }

    pub fn is_detail_open(&self) -> bool {
        self.detail_open
    }

    /// Opens the detail of `row`, and asks the daemon for the rest of it.
    pub fn open_detail(&mut self, row: ItemRow, cx: &mut Context<Self>) {
        self.wanted = None;
        self.detail = Some(Detail {
            row,
            full: None,
            asked: 0,
            gone: false,
        });
        self.detail_open = true;
        self.stale_detail = false;
        self.ask_detail(cx);
        cx.notify();
    }

    /// What the read `asked` of `items.show` answered of the item `key` of `kind` of
    /// `repository`, when its detail is still the one shown and no later read was asked of it.
    pub fn shown(
        &mut self,
        kind: &str,
        key: &str,
        repository: Option<String>,
        asked: u64,
        shown: Result<Value, String>,
        cx: &mut Context<Self>,
    ) {
        let Some(detail) = &self.detail else { return };
        let item = ItemKey {
            kind: kind.to_owned(),
            repository: repository.unwrap_or_default(),
            key: key.to_owned(),
        };
        if !detail.row.is(&item) || asked < detail.asked {
            return;
        }
        let full = shown.map(|item| Full::of(&item, cx));
        if let Some(detail) = &mut self.detail {
            detail.full = Some(full);
        }
        cx.notify();
    }

    pub fn close_detail(&mut self, cx: &mut Context<Self>) {
        self.wanted = None;
        self.detail_open = false;
        cx.notify();
    }

    fn open_link(&self, url: &str, cx: &mut App) {
        if let Some(shell) = self.shell.upgrade() {
            shell.read(cx).open_link(url);
        }
    }

    /// One row: what it is, or its CI mark over it while its pull request has checks (one fades
    /// into the other), its title, its labelled values.
    fn row(
        &self,
        row: &ItemRow,
        repositories: usize,
        now: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> ListRow {
        let p = palette(cx);
        let id = row.id();
        let plain = icon(match row.kind.as_str() {
            "pull" => glyphs::PULL_REQUEST,
            _ => glyphs::TICKET,
        })
        .size(px(14.))
        .text_color(p.faint);
        let leading: AnyElement = match row.kind.as_str() {
            "pull" => {
                let mark = self.marks.get(&id);
                let on = mark.is_some_and(|mark| mark.on);
                let t = fade(
                    SharedString::from(format!("{id}-ci-fade")),
                    on,
                    PANEL,
                    window,
                    cx,
                );
                let layer = || {
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                };
                div()
                    .relative()
                    .size(px(14.))
                    .child(layer().opacity(1.0 - t).child(plain))
                    .when_some(mark.filter(|_| t > 0.0), |d, mark| {
                        d.child(
                            layer()
                                .id(SharedString::from(format!("{id}-ci")))
                                .opacity(t)
                                .child(mark.icon.clone())
                                .test_support(),
                        )
                    })
                    .into_any_element()
            }
            _ => plain.into_any_element(),
        };
        let mut facts = row.facts(&self.project, repositories, self.shown, now);
        if let Some(workspace) = self
            .workspaces
            .get(&(row.repository.clone(), row.key.clone()))
            .filter(|_| row.kind == "pull")
        {
            facts.push(("in", workspace.clone()));
        }
        let said = facts
            .iter()
            .map(|(label, value)| match label {
                &"" => value.clone(),
                label => format!("{label} {value}"),
            })
            .collect::<Vec<_>>()
            .join(", ");
        let below = div()
            .id(SharedString::from(format!("{id}-facts")))
            .reads(SharedString::from(said))
            .flex()
            .flex_wrap()
            .gap_x(space::MD)
            .text_size(px(12.))
            .children(facts.into_iter().map(|(label, value)| {
                div()
                    .flex()
                    .gap(space::XS)
                    .when(!label.is_empty(), |d| {
                        d.child(div().text_color(p.faint).child(label))
                    })
                    .child(
                        div()
                            .text_color(p.mute)
                            .when(label.is_empty(), |d| d.mono(11.5))
                            .child(SharedString::from(value)),
                    )
            }))
            .test_support();
        let this = cx.weak_entity();
        let clicked = row.clone();
        let writes = row.kind == "ticket" && self.specs_on(cx);
        let action = writes.then(|| {
            specs::ticket_action(
                &self.shell,
                &self.write_spec,
                &self.project,
                id.clone(),
                row.label(),
                cx,
            )
        });
        let menu = writes
            .then(|| {
                specs::ticket_menu(
                    &self.shell,
                    &self.write_spec,
                    &self.project,
                    &id,
                    &row.label(),
                    &row.title,
                    cx,
                )
            })
            .flatten();
        let found = self.found(row).filter(|_| !self.query.trim().is_empty());
        ListRow::new(ElementId::Name(id.into()), row.title.clone())
            .leading(leading)
            .below(below)
            .when_some(action, |r, action| r.trailing(action))
            .when_some(menu, |r, menu| r.more(menu))
            .when_some(found, |r, found| r.pieces(found.pieces(&row.title)))
            .on_click(move |_, _, cx| {
                this.update(cx, |this, cx| this.open_detail(clicked.clone(), cx))
                    .ok();
            })
    }

    /// The filters of the chosen tab, on one row: the states, the user's own, a repository for
    /// the pull requests of a project of several, and the search.
    fn filters(
        &self,
        forges: &[String],
        search: Entity<Search>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        let this = cx.weak_entity();
        let chosen = SHOWN
            .iter()
            .position(|(key, _)| {
                *key == match self.shown {
                    Shown::Open => "open",
                    Shown::Closed => "closed",
                    Shown::All => "all",
                }
            })
            .unwrap_or(0);
        let states = Segmented::new("project-items-state", "Show", SHOWN, chosen).on_choose({
            let this = this.clone();
            move |at, _, cx| {
                let shown = [Shown::Open, Shown::Closed, Shown::All][at];
                this.update(cx, |this, cx| this.show(shown, cx)).ok();
            }
        });
        let unknown = self.mine_unknown(self.tab);
        let mine = Switch::new("project-items-mine", self.mine && unknown.is_none(), "Mine")
            .disabled(unknown.is_some())
            .on_click({
                let this = this.clone();
                move |_, _, cx| {
                    this.update(cx, |this, cx| this.toggle_mine(cx)).ok();
                }
            });
        let mine = div().id("project-items-mine-switch").child(mine);
        let mine = match unknown {
            Some(why) => tipped(mine, why, 32., window, cx).into_any_element(),
            None => mine.into_any_element(),
        };
        let labelled = move |id: &'static str, label: &'static str, select: Select| {
            div()
                .flex()
                .items_center()
                .gap(space::SM)
                .child(
                    div()
                        .id(id)
                        .reads(label)
                        .text_size(px(13.))
                        .text_color(p.mute)
                        .child(label)
                        .test_support(),
                )
                .child(select)
        };
        let authors = self.authors();
        let author = (self.tab == Kind::Pulls && authors.len() > 1).then(|| {
            let options = std::iter::once(SelectOption::new("anyone", "Anyone")).chain(
                authors
                    .iter()
                    .map(|author| SelectOption::new(author.clone(), author.clone())),
            );
            let chosen = self
                .author
                .as_ref()
                .and_then(|author| authors.iter().position(|a| a == author))
                .map_or(0, |at| at + 1);
            let (this, authors) = (this.clone(), authors.clone());
            let select = Select::new("project-items-author", options, chosen)
                .fit()
                .on_choose(move |at, _, cx| {
                    let author = at.checked_sub(1).and_then(|at| authors.get(at).cloned());
                    this.update(cx, |this, cx| this.filter_author(author, cx))
                        .ok();
                });
            labelled("project-items-author-label", "Author", select)
        });
        let merged = Select::new(
            "project-items-merged",
            MERGED.map(|(key, title)| SelectOption::new(key, title)),
            self.merged,
        )
        .fit()
        .on_choose({
            let this = this.clone();
            move |at, _, cx| {
                this.update(cx, |this, cx| this.filter_merged(at, cx)).ok();
            }
        });
        let merged = presence(
            "project-items-merged-block",
            self.offers_merged(),
            labelled("project-items-merged-label", "Merged", merged),
        );
        let repository = (self.tab == Kind::Pulls && forges.len() > 1).then(|| {
            let options = std::iter::once(SelectOption::new("all", "All repositories")).chain(
                forges.iter().map(|path| {
                    SelectOption::new(path.clone(), repository_label(&self.project, path))
                }),
            );
            let chosen = self
                .repository
                .as_ref()
                .and_then(|path| forges.iter().position(|p| p == path))
                .map_or(0, |at| at + 1);
            let forges = forges.to_vec();
            let select = Select::new("project-items-repository", options, chosen)
                .fit()
                .on_choose(move |at, _, cx| {
                    let repository = at.checked_sub(1).map(|at| forges[at].clone());
                    this.update(cx, |this, cx| this.filter_repository(repository, cx))
                        .ok();
                });
            labelled("project-items-repository-label", "Repository", select)
        });
        div()
            .flex()
            .flex_wrap()
            .items_end()
            .gap(space::LG)
            .child(states)
            .child(mine)
            .children(repository)
            .children(author)
            .child(merged)
            .child(
                div()
                    .w(px(240.))
                    .child(Field::new("project-items-search", "Search", search)),
            )
            .into_any_element()
    }

    /// The detail of the item clicked, in a dialog; drawn while it closes too. What `items.show`
    /// brings unfolds into it, the dialog growing along, and folds away when the item leaves.
    fn detail_modal(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let detail = self.detail.as_ref()?;
        let p = palette(cx);
        let row = &detail.row;
        let this = cx.weak_entity();
        let kind = match row.kind.as_str() {
            "pull" => "Pull request",
            _ => "Ticket",
        };
        let mut sentence = kind.to_owned();
        if !row.repository.is_empty() {
            sentence = format!(
                "{sentence} of {}",
                repository_label(&self.project, &row.repository)
            );
        }
        let mut modal = crate::dialogs::modal(
            "item-detail",
            format!("{} {}", row.label(), row.title),
            self.detail_open,
            cx,
        )
        .sentence(format!("{sentence}, {}.", row.state_said()))
        .wide()
        .takes_focus()
        .cancel_label("Close")
        .on_close({
            let this = this.clone();
            move |_, cx| {
                this.update(cx, |this, cx| this.close_detail(cx)).ok();
            }
        });
        if let Some(url) = row.url.clone() {
            let this = this.clone();
            modal = modal.action(
                Button::primary("item-detail-browser", "Open in browser")
                    .leading(Icon::OpenInEditor)
                    .on_click(move |_, _, cx| {
                        this.update(cx, |this, cx| this.open_link(&url, cx)).ok();
                    }),
            );
        }
        let full = detail.full.as_ref().and_then(|full| full.as_ref().ok());
        // What `items.show` brought shows while the item is still listed; it folds away with
        // what it says when the item leaves.
        let listed = !detail.gone;
        let fact = |id: &str, glyph: Icon, label: &str, value: String| {
            LabelledLine::new(
                SharedString::from(id.to_owned()),
                glyph,
                SharedString::from(label.to_owned()),
                SharedString::from(value.clone()),
            )
            .child(SharedString::from(value))
            .into_any_element()
        };
        let mut facts: Vec<AnyElement> = Vec::new();
        if let Some(author) = &row.author {
            facts.push(
                spaced(
                    LINE_GAP,
                    fact(
                        "item-detail-author",
                        glyphs::AGENTS,
                        "Author",
                        author.clone(),
                    ),
                )
                .into_any_element(),
            );
        }
        if !row.assignees.is_empty() {
            facts.push(
                spaced(
                    LINE_GAP,
                    fact(
                        "item-detail-assignees",
                        glyphs::AGENTS,
                        "Assignees",
                        row.assignees.join(", "),
                    ),
                )
                .into_any_element(),
            );
        }
        let branches = full.and_then(|full| {
            Some(format!(
                "{} into {}",
                full.head.as_ref()?,
                full.base.as_ref()?
            ))
        });
        facts.push(
            presence(
                "item-detail-branches-block",
                branches.is_some() && listed,
                fact(
                    "item-detail-branches",
                    Icon::Branch,
                    "Branches",
                    branches.unwrap_or_default(),
                ),
            )
            .space(LINE_GAP)
            .into_any_element(),
        );
        let labels = full
            .map(|full| full.labels.join(", "))
            .filter(|labels| !labels.is_empty());
        facts.push(
            presence(
                "item-detail-labels-block",
                labels.is_some() && listed,
                fact(
                    "item-detail-labels",
                    Icon::Text,
                    "Labels",
                    labels.unwrap_or_default(),
                ),
            )
            .space(LINE_GAP)
            .into_any_element(),
        );
        // In a column of its own: a flex container is never below zero, so that no fact shown
        // leaves the pull of the stack (`-LINE_GAP`) out of the body's height.
        let facts = div()
            .flex()
            .flex_col()
            .child(stack(LINE_GAP).children(facts));
        let quiet = |said: &'static str| {
            div()
                .id("item-detail-description")
                .reads(said)
                .text_size(px(13.))
                .text_color(p.faint)
                .child(said)
                .test_support()
                .into_any_element()
        };
        let description = match full.map(|full| &full.description) {
            Some(Description::Text(text, drawn)) => div()
                .id("item-detail-description")
                .reads(SharedString::from(text.clone()))
                .text_size(px(13.))
                .child(drawn.view("item-detail-description-text"))
                .test_support()
                .into_any_element(),
            Some(Description::Empty) => quiet("No description."),
            Some(Description::NotRead) => quiet("Not read in full yet."),
            None => div().into_any_element(),
        };
        let checks = full.map(|full| full.checks.as_slice()).unwrap_or_default();
        let checks_card = Card::new()
            .id("item-detail-checks")
            .title("Checks")
            .meta(checks.len().to_string())
            .child(div().flex().flex_col().children(checks.iter().map(|check| {
                let mut line = FlatRow::new(
                    SharedString::from(format!("item-detail-check-{}", check.name)),
                    check.name.clone(),
                )
                .leading(check.mark.clone())
                .meta(SharedString::from(check.state.clone()));
                if let Some(link) = check.link.clone() {
                    let this = this.clone();
                    line = line.on_click(move |_, _, cx| {
                        this.update(cx, |this, cx| this.open_link(&link, cx)).ok();
                    });
                }
                line
            })));
        let said = full.map(|full| full.said.as_slice()).unwrap_or_default();
        let older = full.map_or(0, |full| full.older);
        let count = match older {
            0 => said.len().to_string(),
            older => format!("{} of {}", said.len(), said.len() as u64 + older),
        };
        let mut discussion = Card::new()
            .id("item-detail-discussion")
            .title("Reviews and comments")
            .meta(count);
        if older > 0 {
            discussion = discussion.block(
                Block::new().child(
                    div()
                        .p(space::MD)
                        .text_size(px(12.5))
                        .text_color(p.faint)
                        .child(format!("{older} older are not kept.")),
                ),
            );
        }
        for (at, said) in said.iter().enumerate() {
            let mut who = vec![
                div()
                    .medium()
                    .child(SharedString::from(said.author.clone()))
                    .into_any_element(),
            ];
            if said.by_agent {
                who.push(
                    div()
                        .text_color(p.faint)
                        .child("posted by an agent")
                        .into_any_element(),
                );
            }
            if let Some(verdict) = &said.verdict {
                who.push(
                    div()
                        .text_color(p.mute)
                        .child(SharedString::from(verdict.clone()))
                        .into_any_element(),
                );
            }
            discussion = discussion.block(
                Block::new().child(
                    div()
                        .id(SharedString::from(format!("item-detail-said-{at}")))
                        .reads(SharedString::from(said.said.clone()))
                        .flex()
                        .flex_col()
                        .gap(space::XS)
                        .p(space::MD)
                        .text_size(px(13.))
                        .child(div().flex().gap(space::SM).text_size(px(12.)).children(who))
                        .child(said.text.view(format!("item-detail-said-{at}-text")))
                        .test_support(),
                ),
            );
        }
        let left = match kind {
            "Pull request" => "This pull request is no longer among the project's.",
            _ => "This ticket is no longer among the project's.",
        };
        let gone = div()
            .id("item-detail-gone")
            .reads(left)
            .flex()
            .items_center()
            .gap(space::SM)
            .text_size(px(12.5))
            .text_color(p.mute)
            .child(icon(Icon::Warning).size(px(14.)).text_color(p.faint))
            .child(left)
            .test_support();
        let failed = detail
            .full
            .as_ref()
            .and_then(|full| full.as_ref().err())
            .map(|why| SharedString::from(why.clone()));
        let refused = presence_of("item-detail-refused-block", failed, move |why| {
            div()
                .id("item-detail-refused")
                .reads(why.clone())
                .text_size(px(12.5))
                .text_color(p.fail)
                .child(why)
                .test_support()
                .into_any_element()
        });
        let body = div()
            .flex()
            .flex_col()
            .child(facts)
            .child(presence("item-detail-gone-block", detail.gone, gone).space(space::LG))
            .child(
                presence(
                    "item-detail-description-block",
                    full.is_some() && listed,
                    description,
                )
                .space(space::LG),
            )
            .child(
                presence(
                    "item-detail-checks-block",
                    !checks.is_empty() && listed,
                    checks_card,
                )
                .space(space::LG),
            )
            .child(
                presence(
                    "item-detail-discussion-block",
                    !said.is_empty() && listed,
                    discussion,
                )
                .space(space::LG),
            );
        Some(modal.child(body).kept(refused).into_any_element())
    }
}

/// The search field of the section, in its own view: a text input notifies on every caret blink,
/// and only this view should be drawn again for it.
pub struct Search {
    field: Entity<InputState>,
    _subscription: Subscription,
}

impl Search {
    fn new(items: WeakEntity<ProjectItems>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let field = cx.new(|cx| styled_input("a title, a number or a key", window, cx));
        let subscription = cx.subscribe_in(&field, window, move |_, field, event, _, cx| {
            if matches!(event, InputEvent::Change) {
                let query = field.read(cx).value().to_string();
                items.update(cx, |items, cx| items.search(query, cx)).ok();
            }
        });
        Self {
            field,
            _subscription: subscription,
        }
    }
}

impl Render for Search {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .w_full()
            .child(field_frame("project-items-search-field", &self.field, cx))
    }
}

/// How many rows are listed: `128 open`, and `3 of 128 open` when a search leaves only some.
fn count_said(shown: Shown, total: usize, listed: usize, searching: bool) -> String {
    let word = match shown {
        Shown::Open => "open",
        Shown::Closed => "closed",
        Shown::All => "listed",
    };
    match searching {
        true => format!("{listed} of {total} {word}"),
        false => format!("{total} {word}"),
    }
}

impl Render for ProjectItems {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let now = now_ms();
        let at = cx.background_executor().now();
        let reduce = cx.reduce_motion();
        let tab = self.tab;
        let search = match &self.search {
            Some(search) => search.clone(),
            None => {
                let items = cx.weak_entity();
                let search = cx.new(|cx| Search::new(items, window, cx));
                self.search = Some(search.clone());
                search
            }
        };
        let mut counts = [0; 2];
        // The hidden tab's list too: shown again, it holds what it lists now, not rows that left
        // while it was hidden folding away then.
        for kind in [Kind::Pulls, Kind::Tickets] {
            let kept = self.kept(kind);
            counts[kind.index()] = kept.len();
            self.lists[kind.index()].sync(
                kept.into_iter()
                    .map(|row| (row.id(), row))
                    .collect::<Vec<_>>(),
                at,
                reduce,
            );
        }
        let (read, failed) = match &self.read {
            Some(Ok(read)) => (Some(read.clone()), None),
            Some(Err(why)) => (None, Some(why.clone())),
            None => (None, None),
        };
        let forges = read
            .as_ref()
            .map(|read| read.forges.clone())
            .unwrap_or_default();
        let set = read.as_ref().map(|read| match tab {
            Kind::Pulls => !read.forges.is_empty(),
            Kind::Tickets => read.tracker,
        });
        let problems: Vec<String> = read
            .as_ref()
            .map(|read| {
                read.sources
                    .iter()
                    .filter(|source| source.kind == tab.word())
                    .filter_map(|source| {
                        let problem = source.problem.as_ref()?;
                        Some(match source.target.as_str() {
                            "tracker" => format!("The tracker cannot be read: {problem}"),
                            path => format!(
                                "{} cannot be read: {problem}",
                                repository_label(&self.project, path)
                            ),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let problem = failed
            .or_else(|| (!problems.is_empty()).then(|| problems.join("\n")))
            .map(SharedString::from);
        let listed: Vec<(String, ItemRow, gpui_design_system::Placement)> = self.lists[tab.index()]
            .rows()
            .map(|listed| {
                (
                    listed.key.to_owned(),
                    listed.value.clone(),
                    listed.placement,
                )
            })
            .collect();
        let present = !self.lists[tab.index()].is_empty();
        // The list crossfades into the one a tab or a filter chooses; a search narrows it in place.
        let list_key = format!(
            "{tab:?}-{:?}-{}-{:?}-{:?}-{}",
            self.shown, self.mine, self.repository, self.author, self.merged
        );
        self.write_spec.update(cx, |write, _| write.begin_draw());
        let card = listed.into_iter().fold(
            ListCard::new("project-items-list").scrolling(&self.scroll, LIST_HEIGHT),
            |card, (key, row, placement)| {
                let drawn = self.row(&row, forges.len(), now, window, cx);
                card.item(
                    ElementId::Name(format!("{key}-item").into()),
                    placement,
                    drawn,
                )
            },
        );
        self.write_spec.update(cx, |write, _| write.end_draw());
        // Specs' tab, while Specs is on in the project.
        let specs_shown = self.specs_shown(cx);
        let not_set = {
            let (shell, project) = (self.shell.clone(), self.project.clone());
            let first = read
                .as_ref()
                .and_then(|read| read.repositories.first().cloned())
                .unwrap_or_default();
            let (glyph, text) = match tab {
                Kind::Pulls => (glyphs::PULL_REQUEST, "No forge set for this project."),
                Kind::Tickets => (glyphs::TICKET, "No tracker set for this project."),
            };
            EmptyLine::new("project-items-not-set", glyph, text).action(
                Button::secondary("project-items-settings", "Choose one in Settings").on_click(
                    move |_, window, cx| {
                        let at = match tab {
                            Kind::Pulls => Reveal::Repository(first.clone()),
                            Kind::Tickets => Reveal::Tracker,
                        };
                        shell
                            .update(cx, |shell, cx| {
                                shell.open_project_settings_at(&project, at, window, cx)
                            })
                            .ok();
                    },
                ),
            )
        };
        let searching = !self.query.trim().is_empty();
        let total = self.narrowed(tab).count();
        let count = count_said(self.shown, total, counts[tab.index()], searching);
        let count_line = changing("project-items-count-fade", count, move |count| {
            div()
                .id("project-items-count")
                .reads(count.clone())
                .text_size(px(13.))
                .text_color(p.mute)
                .child(count)
                .test_support()
                .into_any_element()
        });
        let empty_said = match (tab, self.shown) {
            (Kind::Pulls, Shown::Open) => "No open pull request.",
            (Kind::Pulls, Shown::Closed) => "No closed or merged pull request.",
            (Kind::Pulls, Shown::All) => "No pull request.",
            (Kind::Tickets, Shown::Open) => "No open ticket.",
            (Kind::Tickets, Shown::Closed) => "No closed ticket.",
            (Kind::Tickets, Shown::All) => "No ticket.",
        };
        let empty_said = if searching {
            "Nothing matches the search.".to_owned()
        } else if tab == Kind::Pulls && self.keeps_merged() {
            format!(
                "No pull request merged in the {}.",
                MERGED[self.merged].1.to_lowercase()
            )
        } else {
            empty_said.to_owned()
        };
        let empty = set == Some(true) && !present;
        let body = div()
            .flex()
            .flex_col()
            .child(presence(
                "project-items-filters-block",
                set == Some(true),
                {
                    let filters = self.filters(&forges, search.clone(), window, cx);
                    div()
                        .pb(space::MD)
                        .flex()
                        .flex_col()
                        .gap(space::SM)
                        .child(filters)
                        .child(count_line)
                        .child(presence_of(
                            "project-items-undated-block",
                            self.undated_said(),
                            move |said| {
                                div()
                                    .id("project-items-undated")
                                    .reads(said.clone())
                                    .text_size(px(12.5))
                                    .text_color(p.mute)
                                    .child(said)
                                    .test_support()
                                    .into_any_element()
                            },
                        ))
                },
            ))
            .child(presence_of(
                "project-items-problem-block",
                problem,
                move |problem| {
                    div()
                        .id("project-items-problem")
                        .pb(space::MD)
                        .reads(problem.clone())
                        .flex()
                        .items_start()
                        .gap(space::SM)
                        .text_size(px(12.5))
                        .text_color(p.fail)
                        .child(icon(Icon::Warning).size(px(14.)).text_color(p.fail))
                        .child(div().flex_1().min_w_0().child(problem))
                        .test_support()
                        .into_any_element()
                },
            ))
            .child(presence(
                "project-items-not-set-block",
                set == Some(false),
                not_set,
            ))
            .child(presence(
                "project-items-empty-block",
                empty,
                EmptyLine::new(
                    "project-items-empty",
                    match tab {
                        Kind::Pulls => glyphs::PULL_REQUEST,
                        Kind::Tickets => glyphs::TICKET,
                    },
                    empty_said,
                ),
            ))
            .child(presence(
                "project-items-list-block",
                present,
                changing("project-items-list-fade", list_key, move |_| {
                    card.into_any_element()
                }),
            ));
        let body = match specs_shown {
            true => {
                let (shell, project) = (self.shell.clone(), self.project.clone());
                self.specs
                    .get_or_insert_with(|| cx.new(|cx| SpecsTab::new(shell, project, window, cx)))
                    .clone()
                    .into_any_element()
            }
            false => body.into_any_element(),
        };
        let modal = self.detail_modal(cx);
        let specs_on = self.specs_on(cx);
        div()
            .id("project-items")
            .flex()
            .flex_col()
            .child(body)
            .children(modal)
            .when(specs_on, |d| d.child(self.write_spec.clone()))
            .test_support()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_checks_say_one_mark_failing_before_pending_before_passing() {
        let checks = |states: &[&str]| {
            ci_of(&Value::Array(
                states.iter().map(|s| json!({"state": s})).collect(),
            ))
        };
        assert_eq!(checks(&[]), None);
        assert_eq!(checks(&["passing", "skipped"]).as_deref(), Some("passing"));
        assert_eq!(checks(&["passing", "pending"]).as_deref(), Some("pending"));
        // A stop is neither a failure nor a run that goes on.
        assert_eq!(checks(&["passing", "stopped"]).as_deref(), Some("stopped"));
        assert_eq!(checks(&["stopped", "pending"]).as_deref(), Some("pending"));
        assert_eq!(checks(&["stopped", "failing"]).as_deref(), Some("failing"));
        assert_eq!(
            checks(&["pending", "failing", "passing"]).as_deref(),
            Some("failing")
        );
    }

    #[test]
    fn an_updated_at_in_utc_is_read_with_its_milliseconds() {
        assert_eq!(utc_ms("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(utc_ms("1970-01-02T00:00:01.5Z"), Some(86_401_500));
        assert_eq!(utc_ms("2026-11-01T10:00:00Z"), Some(1_793_527_200_000));
        assert_eq!(utc_ms("2026-11-01"), None);
    }

    #[test]
    fn an_updated_at_whose_fraction_holds_an_accent_is_no_time() {
        assert_eq!(utc_ms("2026-11-01T10:00:00.12éZ"), None);
    }

    #[test]
    fn a_number_is_said_with_a_hash_and_a_jira_key_as_it_is() {
        let row = |key: &str| ItemRow::of(&json!({"kind": "ticket", "key": key}));
        assert_eq!(row("12").label(), "#12");
        assert_eq!(row("ABC-1").label(), "ABC-1");
        assert_eq!(row("ABC-1").id(), "item-ticket--ABC-1");
    }
}

//! A document sent to a ticket or a pull request (`docs/documents.md`, "Out of its page"), from
//! Share: the item is found among those of its project (a bot's document has none: the project is
//! chosen first), then one dialog shows the exact text that goes, as the daemon of the project's
//! machine answers it, and the user confirms it there. It is asked once: an answer that did not come
//! is said, and nothing is sent again by itself.

use std::rc::Rc;

use gpui_design_system::fuzzy;
use gpui_design_system::{
    Button, EmptyLine, Field, Icon, Item, ListRow, Listing, Modal, Skeleton, Toast, Type as _,
    awaiting, icon, palette, presence, quoted_title, section_label, space, toast,
};
use gpui_kit::base::input::{InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, Focusable as _,
    InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Render, ScrollHandle,
    SharedString, StatefulInteractiveElement as _, Styled, Subscription, TestSupportExt as _,
    WeakEntity, Window, div, px,
};
use serde_json::{Value, json};

use crate::a11y::Told as _;
use crate::commands::problem_line;
use crate::glyphs;
use crate::items::ItemRow;
use crate::opening::{For, Opened};
use crate::project::repository_label;
use crate::project_settings::{field_frame, styled_input};
use crate::shell::Shell;

/// The search of the ticket or the pull request, its field, and the dialog that shows what goes.
pub const PICK: &str = "document-send";
pub const FIELD: &str = "document-send-field";
pub const CONFIRM: &str = "document-send-confirm";
/// The exact text, and why it cannot go or did not.
pub const TEXT: &str = "document-send-text";
pub const PROBLEM: &str = "document-send-problem";
/// What the dialog's button does: sends it, opens the item to look at, or saves the text.
pub const POST: &str = "document-send-post";
pub const LOOK: &str = "document-send-look";
pub const SAVE: &str = "document-send-save";

const WHERE: &str = "Send to a ticket or a pull request";
/// The most rows of a group, with nothing typed and with something.
const LISTED: usize = 8;
const FOUND: usize = 20;
/// How tall the text is at most: it scrolls inside.
const TALL: gpui_kit::Pixels = px(320.);

/// The element id of a row, by its key: [`item_key`] or [`project_key`].
pub fn row_id(key: &str) -> ElementId {
    ElementId::Name(format!("document-send-{key}").into())
}

pub fn item_key(kind: &str, repository: &str, key: &str) -> String {
    format!("{kind}-{repository}-{key}")
}

pub fn project_key(title: &str) -> String {
    format!("project-{title}")
}

/// A project whose tickets and pull requests are looked in: its name on the machine asked.
#[derive(Clone, Debug, PartialEq)]
pub struct At {
    pub project: String,
    /// As the window names it.
    pub title: String,
    pub machine: Option<String>,
}

type Save = Rc<dyn Fn(&mut Window, &mut App)>;

/// What is sent, as it was when Send was chosen.
#[derive(Clone)]
pub struct Subject {
    pub title: SharedString,
    pub version: u64,
    pub text: String,
    /// Saves it as Markdown instead, as Share does.
    pub save: Save,
}

/// What an answer is for.
#[derive(Clone, Debug, PartialEq)]
pub enum Then {
    /// The items of the project chosen.
    Items(For),
    /// The exact text that would go.
    Exact(For),
    /// It was posted, or not: where, and what it is of.
    Posted(For<(String, String)>),
}

/// The text that goes, as the daemon answered it.
struct Exact {
    text: String,
    lines: Vec<SharedString>,
    /// It cannot go as it is, and whether that is for its length.
    held: bool,
    long: bool,
}

/// The comment being confirmed.
struct Draft {
    at: At,
    kind: String,
    key: String,
    repository: String,
    label: String,
    url: Option<String>,
    exact: Option<Exact>,
    /// Why it cannot go, or did not.
    problem: Option<SharedString>,
    /// Nobody knows whether it went: it is looked at, never sent again from here.
    unknown: bool,
}

impl Draft {
    /// `the pull request #12`.
    fn named(&self) -> String {
        match self.kind.as_str() {
            "pull" => format!("the pull request {}", self.label),
            _ => format!("the ticket {}", self.label),
        }
    }

    fn params(&self, text: &str, post: bool) -> Value {
        let repository = (self.kind == "pull").then_some(&self.repository);
        json!({"project": self.at.project, "kind": self.kind, "id": self.key,
            "repository": repository, "text": text, "post": post})
    }
}

/// A row of the search: a heading, or what choosing it does.
#[derive(Clone, Debug, PartialEq)]
enum Entry {
    Heading(&'static str),
    Project(At, Vec<(String, bool)>),
    Item(Box<ItemRow>, Vec<(String, bool)>),
}

impl Entry {
    fn key(&self) -> String {
        match self {
            Entry::Heading(heading) => format!("heading-{heading}"),
            Entry::Project(at, _) => project_key(&at.title),
            Entry::Item(row, _) => item_key(&row.kind, &row.repository, &row.key),
        }
    }
}

pub struct DocumentSend {
    shell: WeakEntity<Shell>,
    about: Option<Subject>,
    picking: Opened,
    field: Entity<InputState>,
    query: String,
    /// The projects to choose from; one alone is not asked about.
    projects: Vec<At>,
    at: Option<At>,
    /// Those of the project, once read, or why they could not be.
    items: Option<Result<Vec<ItemRow>, String>>,
    entries: Vec<Entry>,
    list: Listing<Entry>,
    marked: Option<String>,
    scroll: ScrollHandle,
    confirming: Opened,
    /// What the dialog shows, which it keeps while it goes.
    draft: Option<Draft>,
    _typed: Subscription,
}

impl DocumentSend {
    pub fn new(shell: WeakEntity<Shell>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let field = cx.new(|cx| styled_input("A number or a few words", window, cx));
        let typed = cx.subscribe_in(
            &field,
            window,
            |this, field, event, window, cx| match event {
                InputEvent::Change => {
                    this.query = field.read(cx).value().to_string();
                    this.search(cx);
                }
                InputEvent::PressEnter { .. } => {
                    if let Some(key) = this.marked.clone() {
                        this.choose(&key, window, cx);
                    }
                }
                _ => {}
            },
        );
        Self {
            shell,
            about: None,
            picking: Opened::default(),
            field,
            query: String::new(),
            projects: Vec::new(),
            at: None,
            items: None,
            entries: Vec::new(),
            list: Listing::default(),
            marked: None,
            scroll: ScrollHandle::new(),
            confirming: Opened::default(),
            draft: None,
            _typed: typed,
        }
    }

    pub fn is_open(&self) -> bool {
        self.picking.is_open() || self.confirming.is_open()
    }

    /// The rows found, as they are said, under their headings.
    pub fn said(&self) -> Vec<String> {
        let said = |entry: &Entry| match entry {
            Entry::Heading(heading) => (*heading).to_owned(),
            Entry::Project(at, _) => at.title.clone(),
            Entry::Item(row, _) => format!("{} {}", row.label(), row.title),
        };
        self.entries.iter().map(said).collect()
    }

    /// Asks where `about` goes: among the items of the one project there is, or of the one chosen.
    pub fn open(
        &mut self,
        about: Subject,
        projects: Vec<At>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.about = Some(about);
        self.projects = projects;
        self.at = None;
        self.items = None;
        self.picking.open(());
        self.clear(window, cx);
        if let [only] = self.projects.as_slice() {
            self.look_in(only.clone(), window, cx);
        }
        let focus = self.field.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
    }

    fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.field
            .update(cx, |field, cx| field.set_value("", window, cx));
        self.query.clear();
        self.search(cx);
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.picking.close();
        cx.notify();
    }

    fn close_confirm(&mut self, cx: &mut Context<Self>) {
        self.confirming.close();
        cx.notify();
    }

    /// Reads the items of `at`, on its machine.
    fn look_in(&mut self, at: At, window: &mut Window, cx: &mut Context<Self>) {
        let then = Then::Items(self.picking.ask(()));
        let params = json!({"project": at.project});
        self.ask(at.machine.clone(), "items.list", params, then, window, cx);
        self.at = Some(at);
        self.items = None;
        self.search(cx);
    }

    /// Asks the machine of a project, once this view is no longer being changed: the shell may be
    /// what opened it.
    fn ask(
        &self,
        machine: Option<String>,
        method: &'static str,
        params: Value,
        then: Then,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shell = self.shell.clone();
        window.defer(cx, move |window, cx| {
            shell
                .update(cx, |shell, cx| {
                    shell.ask_to_send(machine, method, params, then, window, cx)
                })
                .ok();
        });
    }

    /// What is typed found among the projects, or the items of the one chosen: the open ones first,
    /// the last changed first, and the best match once something is typed.
    fn search(&mut self, cx: &mut Context<Self>) {
        let query = self.query.trim().to_owned();
        let most = if query.is_empty() { LISTED } else { FOUND };
        let mut entries = Vec::new();
        if self.at.is_none() {
            let mut found: Vec<(u32, Entry)> = (self.projects.iter())
                .filter_map(|at| {
                    let found = fuzzy::find(&query, &at.title, "")?;
                    let pieces = found.pieces(&at.title);
                    Some((found.score, Entry::Project(at.clone(), pieces)))
                })
                .collect();
            found.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
            if !found.is_empty() {
                entries.push(Entry::Heading("Projects"));
            }
            entries.extend(found.into_iter().map(|(_, entry)| entry));
        }
        let rows = self.items.as_ref().and_then(|read| read.as_ref().ok());
        for (kind, heading) in [("ticket", "Tickets"), ("pull", "Pull requests")] {
            let mut found: Vec<((bool, bool, u32), Entry)> = rows
                .into_iter()
                .flatten()
                .filter(|row| row.kind == kind)
                .filter_map(|row| {
                    let found = fuzzy::find(&query, &row.title, &row.context())?;
                    let named = [&row.key, &row.label()].contains(&&query);
                    let pieces = found.pieces(&row.title);
                    let first = (named, !row.closed(), found.score);
                    Some((first, Entry::Item(Box::new(row.clone()), pieces)))
                })
                .collect();
            found.sort_by_key(|(first, _)| std::cmp::Reverse(*first));
            found.truncate(most);
            if !found.is_empty() {
                entries.push(Entry::Heading(heading));
            }
            entries.extend(found.into_iter().map(|(_, entry)| entry));
        }
        self.entries = entries;
        let exact = self.rows().find(|entry| match entry {
            Entry::Item(row, _) => row.key == query || row.label() == query,
            _ => false,
        });
        let first = exact.or_else(|| self.rows().next()).map(Entry::key);
        self.marked = first;
        self.scroll.scroll_to_item(0);
        cx.notify();
    }

    fn rows(&self) -> impl Iterator<Item = &Entry> {
        (self.entries.iter()).filter(|entry| !matches!(entry, Entry::Heading(_)))
    }

    fn mark(&mut self, key: &str, cx: &mut Context<Self>) {
        if self.marked.as_deref() != Some(key) {
            self.marked = Some(key.to_owned());
            cx.notify();
        }
    }

    /// The arrows: the mark moves by `by` rows, and stops at the first and the last.
    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let keys: Vec<String> = self.rows().map(Entry::key).collect();
        if keys.is_empty() {
            return;
        }
        let at = keys
            .iter()
            .position(|key| Some(key) == self.marked.as_ref());
        let at = at.map_or(0, |at| {
            (at as isize + by).clamp(0, keys.len() as isize - 1) as usize
        });
        let drawn = self.list.rows().position(|row| row.key == keys[at]);
        // The heading over the first row stays in sight with it.
        self.scroll
            .scroll_to_item(if at == 0 { 0 } else { drawn.unwrap_or(0) });
        self.marked = Some(keys[at].clone());
        cx.notify();
    }

    /// A project chosen: its items are read. An item: the exact text that goes there is asked for.
    fn choose(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let entry = self.rows().find(|entry| entry.key() == key).cloned();
        let row = match entry {
            Some(Entry::Project(at, _)) => {
                self.look_in(at, window, cx);
                return self.clear(window, cx);
            }
            Some(Entry::Item(row, _)) => row,
            _ => return,
        };
        let (Some(at), Some(about)) = (self.at.clone(), &self.about) else {
            return;
        };
        let draft = Draft {
            at,
            label: row.label(),
            url: row.url,
            kind: row.kind,
            key: row.key,
            repository: row.repository,
            exact: None,
            problem: None,
            unknown: false,
        };
        let (machine, params) = (draft.at.machine.clone(), draft.params(&about.text, false));
        self.draft = Some(draft);
        self.picking.close();
        self.confirming.open(());
        let then = Then::Exact(self.confirming.ask(()));
        self.ask(machine, "items.comment", params, then, window, cx);
        cx.notify();
    }

    /// The user confirmed the text shown: that one goes, once.
    fn post(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.confirming.is_waiting() {
            return;
        }
        let (Some(draft), Some(about)) = (&mut self.draft, &self.about) else {
            return;
        };
        let Some(exact) = (draft.exact.as_ref()).filter(|exact| !draft.unknown && !exact.held)
        else {
            return;
        };
        draft.problem = None;
        let (machine, params) = (draft.at.machine.clone(), draft.params(&exact.text, true));
        let of = format!("{}, version {}", quoted_title(&about.title), about.version);
        let then = Then::Posted(self.confirming.ask((draft.label.clone(), of)));
        self.ask(machine, "items.comment", params, then, window, cx);
        cx.notify();
    }

    /// Opens the item in the browser, to look at what it holds.
    fn look(&mut self, cx: &mut Context<Self>) {
        let url = self.draft.as_ref().and_then(|draft| draft.url.clone());
        if let Some(url) = url {
            self.shell.update(cx, |shell, _| shell.open_link(&url)).ok();
        }
    }

    pub fn answered(&mut self, then: Then, answer: Result<Value, String>, cx: &mut Context<Self>) {
        // An answer that did not come: only a comment asked to be posted may have been.
        let unknown = answer.as_ref().ok().and_then(|answer| {
            let why = answer["unknown"].as_str()?;
            Some(why.to_owned())
        });
        match then {
            Then::Items(asked) => {
                if self.picking.answered(&asked, false) {
                    self.items = Some(match (unknown, answer) {
                        (Some(why), _) | (None, Err(why)) => Err(why),
                        (None, Ok(listed)) => Ok((listed["items"].as_array().into_iter())
                            .flatten()
                            .map(ItemRow::of)
                            .collect()),
                    });
                    self.search(cx);
                }
            }
            Then::Exact(asked) => {
                let Some(draft) =
                    (self.draft.as_mut()).filter(|_| self.confirming.answered(&asked, false))
                else {
                    return;
                };
                match (unknown, answer) {
                    (Some(why), _) | (None, Err(why)) => draft.problem = Some(why.into()),
                    (None, Ok(said)) => {
                        let text = said["text"].as_str().unwrap_or_default().to_owned();
                        let problem = said["problem"].as_str().map(crate::documents::capital);
                        draft.problem = problem.map(|why| format!("{why}.").into());
                        draft.url = draft.url.take().or(said["url"].as_str().map(str::to_owned));
                        draft.exact = Some(Exact {
                            // An empty line keeps its height: a row with no text has none.
                            lines: (text.lines())
                                .map(|line| if line.is_empty() { " " } else { line })
                                .map(|line| SharedString::from(line.to_owned()))
                                .collect(),
                            held: said["problem"].is_string(),
                            long: said["length"].as_u64() > said["limit"].as_u64(),
                            text,
                        });
                    }
                }
                cx.notify();
            }
            Then::Posted(asked) => {
                let (label, of) = asked.what.clone();
                let sent = unknown.is_none() && answer.is_ok();
                let shown = self.confirming.answered(&asked, sent);
                let failed = match (unknown, answer) {
                    (None, Ok(_)) => {
                        toast(Toast::success(format!("Sent to {label}")).detail(of), cx);
                        return cx.notify();
                    }
                    (Some(_), _) => (
                        true,
                        format!(
                            "It may have been sent: its answer was lost. Look at {label} before \
                             you send it again."
                        ),
                    ),
                    (None, Err(why)) => (false, crate::documents::capital(&why)),
                };
                let (unknown, why) = failed;
                match self.draft.as_mut().filter(|_| shown) {
                    Some(draft) => {
                        draft.problem = Some(why.into());
                        draft.unknown = unknown;
                    }
                    None => {
                        let title = match unknown {
                            true => format!("Look at {label}"),
                            false => format!("Not sent to {label}"),
                        };
                        toast(Toast::failure(title).detail(why), cx);
                    }
                }
                cx.notify();
            }
        }
    }

    /// The rows of the search as they are drawn, the ones that left still folding away.
    fn drawn(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = palette(cx);
        let (at, reduce) = (cx.background_executor().now(), cx.reduce_motion());
        // Closed, it keeps the rows it showed while it fades out.
        if self.picking.is_open() {
            let entries = self.entries.iter();
            let entries = entries.map(|entry| (entry.key(), entry.clone()));
            self.list.sync(entries, at, reduce);
        }
        let this = cx.entity().downgrade();
        let several = self.items.as_ref().is_some_and(|read| {
            let mut paths = (read.iter().flatten())
                .map(|row| row.repository.as_str())
                .filter(|path| !path.is_empty());
            let first = paths.next();
            paths.any(|path| Some(path) != first)
        });
        let project = self.at.as_ref().map(|at| at.title.clone());
        let row = |key: &str, title: String, pieces: &Vec<(String, bool)>, glyph: Icon| {
            let marked = self.marked.as_deref() == Some(key);
            let (clicked, entered) = (this.clone(), this.clone());
            let (click, enter) = (key.to_owned(), key.to_owned());
            ListRow::new(row_id(key), title)
                .pieces(pieces.clone())
                .leading(icon(glyph).size(px(14.)).text_color(p.mute))
                .marked(marked)
                .on_click(move |_, window, cx| {
                    clicked
                        .update(cx, |this, cx| this.choose(&click, window, cx))
                        .ok();
                })
                .on_enter(move |cx| {
                    entered.update(cx, |this, cx| this.mark(&enter, cx)).ok();
                })
        };
        self.list
            .rows()
            .map(|drawn| {
                let content = match drawn.value {
                    Entry::Heading(heading) => div()
                        .id(row_id(drawn.key))
                        .reads(*heading)
                        .child(section_label(heading, cx))
                        .test_support()
                        .into_any_element(),
                    Entry::Project(at, pieces) => {
                        let on = at.machine.as_ref().map(|machine| format!("on {machine}"));
                        row(drawn.key, at.title.clone(), pieces, Icon::Folder)
                            .when_some(on, |row, on| row.line(on))
                            .into_any_element()
                    }
                    Entry::Item(item, pieces) => {
                        let glyph = match item.kind.as_str() {
                            "pull" => glyphs::PULL_REQUEST,
                            _ => glyphs::TICKET,
                        };
                        let place = (several && !item.repository.is_empty()).then(|| {
                            let project = project.as_deref().unwrap_or_default();
                            repository_label(project, &item.repository)
                        });
                        let said = [Some(item.label()), Some(item.state_said()), place];
                        let said: Vec<String> = said.into_iter().flatten().collect();
                        row(drawn.key, item.title.clone(), pieces, glyph)
                            .line(said.join(" · "))
                            .into_any_element()
                    }
                };
                let id = ElementId::Name(format!("document-send-entry-{}", drawn.key).into());
                Item::new(id, drawn.placement, content).into_any_element()
            })
            .collect()
    }

    fn picker(&mut self, cx: &mut Context<Self>) -> Modal {
        let p = palette(cx);
        let rows = self.drawn(cx);
        let reading = self.at.is_some() && self.items.is_none();
        let refused = match &self.items {
            Some(Err(why)) => Some(SharedString::from(why.clone())),
            _ => None,
        };
        let nothing = self.entries.is_empty() && !reading && refused.is_none();
        let nothing_said = match (&self.at, self.query.trim().is_empty()) {
            (_, false) => "Nothing matches what is typed.".to_owned(),
            (None, true) => "No project has a ticket or a pull request to send it to.".to_owned(),
            (Some(at), true) => {
                format!("No ticket nor pull request of {} was read yet.", at.title)
            }
        };
        let (closed, keyed) = (cx.entity().downgrade(), cx.entity().downgrade());
        let label = match (&self.at, self.projects.len()) {
            (Some(at), 2..) => format!("{WHERE} of {}", at.title),
            (None, 2..) => format!("{WHERE}: which project?"),
            _ => WHERE.to_owned(),
        };
        crate::dialogs::modal(PICK, WHERE, self.picking.is_open(), cx)
            .search()
            .on_close(move |_, cx| {
                closed.update(cx, |this, cx| this.close(cx)).ok();
            })
            .on_key(move |event: &KeyDownEvent, _, cx| {
                let by = match event.keystroke.key.as_str() {
                    "down" => 1,
                    "up" => -1,
                    _ => return,
                };
                cx.stop_propagation();
                keyed.update(cx, |this, cx| this.step(by, cx)).ok();
            })
            .scroll(&self.scroll)
            .above(Field::new(
                FIELD,
                label,
                field_frame("document-send-input", &self.field, cx),
            ))
            .children(rows)
            .child(presence(
                "document-send-reading",
                reading,
                div()
                    .flex()
                    .flex_col()
                    .gap(space::SM)
                    .p(space::SM)
                    .children((0..3).map(|at| {
                        let id = format!("document-send-reading-{at}");
                        Skeleton::new(ElementId::Name(id.into())).h(px(28.))
                    })),
            ))
            .child(problem_line(
                "document-send-refused",
                refused,
                space::SM,
                cx,
            ))
            .child(presence(
                "document-send-nothing",
                nothing,
                EmptyLine::new("document-send-none", Icon::Search, nothing_said),
            ))
            .kept(
                div()
                    .id("document-send-keys")
                    .flex_none()
                    .px(space::MD)
                    .py(space::SM)
                    .border_t_1()
                    .border_color(p.line)
                    .mono(11.)
                    .text_color(p.faint)
                    .child("↑↓ move · Enter choose · Esc close"),
            )
    }

    fn confirm(&mut self, cx: &mut Context<Self>) -> Modal {
        let p = palette(cx);
        let draft = self.draft.as_ref();
        let waiting = self.confirming.is_waiting();
        let question = draft.map_or(String::new(), |draft| {
            format!("Comment on {}?", draft.named())
        });
        let sentence = draft.zip(self.about.as_ref()).map(|(draft, about)| {
            format!(
                "{}, version {}. Everyone who reads {} will see it.",
                about.title, about.version, draft.label
            )
        });
        let exact = draft.and_then(|draft| draft.exact.as_ref());
        let lines = exact.map(|exact| {
            div()
                .id(TEXT)
                .reads(exact.text.clone())
                .max_h(TALL)
                .overflow_y_scroll()
                .px(space::MD)
                .py(space::SM)
                .rounded(px(8.))
                .bg(p.field)
                .border_1()
                .border_color(p.line)
                .mono(12.)
                .text_color(p.mute)
                .children(exact.lines.iter().map(|line| div().child(line.clone())))
                .test_support()
                .into_any_element()
        });
        // Too long, what is left to do is said with it.
        let long = exact.is_some_and(|exact| exact.long);
        let problem = draft.and_then(|draft| draft.problem.clone());
        let problem = problem.map(|why| match long {
            true => SharedString::from(format!(
                "{why} Save it as Markdown to attach it there, or copy the part that matters."
            )),
            false => why,
        });
        let unknown = draft.is_some_and(|draft| draft.unknown);
        let linked = draft.is_some_and(|draft| draft.url.is_some());
        let label = draft.map_or("", |draft| draft.label.as_str());
        let ready = exact.is_some_and(|exact| !exact.held) && !waiting;
        let action = match (unknown, long) {
            (true, _) => linked.then(|| {
                Button::primary(LOOK, format!("Open {label}"))
                    .on_click(cx.listener(|this, _, _, cx| this.look(cx)))
            }),
            (false, true) => Some(Button::primary(SAVE, "Save as Markdown…").on_click(
                cx.listener(|this, _, window, cx| {
                    let save = this.about.as_ref().map(|about| about.save.clone());
                    this.close_confirm(cx);
                    if let Some(save) = save {
                        window.defer(cx, move |window, cx| save(window, cx));
                    }
                }),
            )),
            (false, false) => {
                let sending = waiting && exact.is_some();
                let label = if sending {
                    "Sending…"
                } else {
                    "Send the comment"
                };
                Some(
                    Button::primary(POST, label)
                        .disabled(!ready)
                        .on_click(cx.listener(|this, _, window, cx| this.post(window, cx))),
                )
            }
        };
        let reading = draft.is_some_and(|draft| draft.exact.is_none() && draft.problem.is_none());
        let closed = cx.entity().downgrade();
        crate::dialogs::modal(CONFIRM, question, self.confirming.is_open(), cx)
            .wide()
            .takes_focus()
            .when_some(sentence, |modal, sentence| modal.sentence(sentence))
            .when(unknown, |modal| modal.cancel_label("Close"))
            .on_close(move |_, cx| {
                closed.update(cx, |this, cx| this.close_confirm(cx)).ok();
            })
            .child(div().flex().flex_col().child(awaiting(
                "document-send-exact",
                reading,
                Skeleton::new("document-send-exact-skeleton").h(px(120.)),
                div().children(lines),
            )))
            .kept(problem_line(PROBLEM, problem, space::SM, cx))
            .when_some(action, Modal::action)
    }
}

impl Render for DocumentSend {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let picker = self.picker(cx);
        let confirm = self.confirm(cx);
        div().child(picker).child(confirm)
    }
}

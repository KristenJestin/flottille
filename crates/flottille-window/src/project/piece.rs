//! A piece of a project's work, open in the panel over the project's page (#2711): what it is about,
//! whose it is, the card of what waits for an answer, its checks, what it changes, its sessions, and
//! what can be done of it. The card is the very one of the page of who asks (`ask_dock.rs`): the shell
//! holds that page, and an answer given here goes through it.

use std::collections::{HashMap, HashSet};

use gpui_design_system::color::mix;
use gpui_design_system::motion::PANEL;
use gpui_design_system::{
    Button, Icon, ListRow, Popover, Skeleton, awaiting, changing, enter, fade, hoverable, icon,
    palette, presence, space, tipped_when_cut,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, InteractiveElement, IntoElement,
    ParentElement, Pixels, Render, Role, ScrollHandle, SharedString, Size,
    StatefulInteractiveElement as _, Styled, Subscription, TestSupportExt as _, Window, div, px,
};
use serde_json::{Value, json};

use super::work::{Crew, ItemOf, Piece, Pull, Then, Worker, give, heading, lines_of, lines_said};
use crate::a11y::Told as _;
use crate::actions::{Changes, Command};
use crate::bot_tasks::session_state;
use crate::commands::{ShellOf, perform_later};
use crate::design::{self, Scale as _, project as size, step};
use crate::dock_layout::Room;
use crate::items::check_state;
use crate::sentences::{say, say_count};
use crate::session::{MarkdownText, SessionPage};
use crate::state::{AgentState, StateIcon, Status};

/// The cross of the panel, its title, and the card of who asks something for the piece.
pub const CLOSE: &str = "piece-panel-close";
pub const TITLE: &str = "piece-panel-title";
pub const ABOUT: &str = "piece-panel-about";
pub const ASKS: &str = "piece-panel-asks";
pub const TALK: &str = "piece-panel-talk";
pub const OPEN: &str = "piece-panel-open";
pub const SESSIONS: &str = "piece-panel-sessions";

/// The line of the session `id` of the piece.
pub fn session_id(id: &str) -> ElementId {
    ElementId::Name(format!("piece-session-{id}").into())
}
/// The check `name` of the pull request `key`.
pub fn check_id(key: &str, name: &str) -> ElementId {
    ElementId::Name(format!("piece-check-{key}-{name}").into())
}

/// The least a card keeps of a low panel.
const CARD: Pixels = px(320.);

type Mark = (Entity<Status>, Entity<StateIcon>);

/// A mark of `state`, and the state it follows.
fn mark(state: AgentState, cx: &mut App) -> Mark {
    let status = cx.new(|_| Status::new(state));
    let icon = cx.new(|cx| StateIcon::new(status.clone(), cx));
    (status, icon)
}

/// What `items.show` gave of a ticket or a pull request.
struct Shown {
    about: Option<(SharedString, MarkdownText)>,
    checks: Vec<(String, Mark)>,
    /// Why it could not be read.
    failed: Option<String>,
}

/// The first paragraph of a description: what it is about. The rest is on its page.
fn first_paragraph(text: &str) -> Option<&str> {
    let text = text.trim_start();
    let end = ["\n\n", "\r\n\r\n"]
        .into_iter()
        .filter_map(|end| text.find(end));
    let first = text[..end.min().unwrap_or(text.len())].trim_end();
    (!first.is_empty()).then_some(first)
}

impl Shown {
    fn of(answer: Result<Value, String>, cx: &mut App) -> Shown {
        let item = match answer {
            Ok(item) => item,
            Err(why) => {
                return Shown {
                    about: None,
                    checks: Vec::new(),
                    failed: Some(why),
                };
            }
        };
        let about = item["details"]["description"]
            .as_str()
            .and_then(first_paragraph)
            .map(|about| (about.to_owned().into(), MarkdownText::new(about, cx)));
        let checks = item["checks"].as_array().into_iter().flatten();
        Shown {
            about,
            checks: checks
                .filter_map(|check| {
                    let state = check_state(check["state"].as_str().unwrap_or_default());
                    Some((check["name"].as_str()?.to_owned(), mark(state, cx)))
                })
                .collect(),
            failed: None,
        }
    }
}

/// Who asks something for the piece, and what has its card follow it.
struct Asker {
    page: Entity<SessionPage>,
    _follows: [Subscription; 3],
}

pub struct PiecePanel {
    shell: ShellOf,
    project: String,
    /// The project's row, whose picture it has.
    row: String,
    piece: Piece,
    crew: Crew,
    changes: HashMap<String, Changes>,
    items: HashMap<ItemOf, Shown>,
    sessions: HashMap<String, Mark>,
    give: Entity<Popover>,
    asker: Option<Asker>,
    /// The parts folded or unfolded, where they are not at first.
    toggled: HashSet<String>,
    room: Size<Pixels>,
    scroll: ScrollHandle,
}

impl PiecePanel {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        shell: ShellOf,
        (project, row): (String, String),
        piece: Piece,
        workers: Vec<Worker>,
        crew: Crew,
        changes: HashMap<String, Changes>,
        cx: &mut Context<Self>,
    ) -> Self {
        let give = {
            let (shell, project, piece) = (shell.clone(), project.clone(), piece.clone());
            let crew = crew.clone();
            cx.new(|cx| {
                let hands = move |_: &App| (workers.clone(), crew.clone());
                give(shell, project, &piece, true, hands, cx)
            })
        };
        let mut panel = Self {
            shell,
            project,
            row,
            piece,
            crew,
            changes,
            items: HashMap::new(),
            sessions: HashMap::new(),
            give,
            asker: None,
            toggled: HashSet::new(),
            room: Size::default(),
            scroll: ScrollHandle::new(),
        };
        panel.say_sessions(cx);
        panel.ask(cx);
        panel
    }

    pub fn piece(&self) -> &Piece {
        &self.piece
    }

    /// The page whose card it draws.
    pub fn asker(&self) -> Option<&Entity<SessionPage>> {
        self.asker.as_ref().map(|asker| &asker.page)
    }

    /// Its tickets and its pull requests.
    fn held(&self) -> Vec<(&'static str, ItemOf)> {
        let tickets = self.piece.tickets.iter().map(|one| {
            let key = one.key.clone();
            let repository = None;
            ("ticket", ItemOf { repository, key })
        });
        let pulls = self.piece.pulls.iter().map(|one| {
            let item = item_of(one);
            ("pull", item)
        });
        tickets.chain(pulls).collect()
    }

    /// Asks the daemon for what is written of each ticket and pull request, and for its checks.
    fn ask(&self, cx: &mut App) {
        for (kind, item) in self.held() {
            let mut params = json!({"project": self.project, "kind": kind, "id": item.key});
            if let Some(repository) = &item.repository {
                params["repository"] = json!(repository);
            }
            let then = Then::Shown {
                project: self.project.clone(),
                item,
            };
            let command = Command::Ask {
                method: "items.show".to_owned(),
                params,
                then: crate::extensions::Then::Work(then),
            };
            perform_later(&self.shell, command, cx);
        }
    }

    /// What the daemon said of `item`.
    pub(crate) fn shown(
        &mut self,
        item: ItemOf,
        answer: Result<Value, String>,
        cx: &mut Context<Self>,
    ) {
        if self.held().iter().any(|(_, held)| *held == item) {
            let shown = Shown::of(answer, cx);
            self.items.insert(item, shown);
            cx.notify();
        }
    }

    /// The piece as it is now.
    pub(super) fn set(&mut self, piece: Piece, cx: &mut Context<Self>) {
        if self.piece == piece {
            return;
        }
        let again = self.piece.tickets != piece.tickets || self.piece.pulls != piece.pulls;
        self.piece = piece;
        self.say_sessions(cx);
        if again {
            self.ask(cx);
        }
        cx.notify();
    }

    fn say_sessions(&mut self, cx: &mut Context<Self>) {
        let sessions = &self.piece.sessions;
        self.sessions
            .retain(|id, _| sessions.iter().any(|one| &one.session.id == id));
        for one in sessions {
            let state = session_state(&one.session);
            match self.sessions.get(&one.session.id) {
                Some((status, _)) => status.update(cx, |status, cx| status.set(state, cx)),
                None => {
                    self.sessions
                        .insert(one.session.id.clone(), mark(state, cx));
                }
            }
        }
    }

    pub(super) fn set_crew(&mut self, crew: Crew, cx: &mut Context<Self>) {
        self.crew = crew;
        cx.notify();
    }

    pub(super) fn set_changes(
        &mut self,
        changes: HashMap<String, Changes>,
        cx: &mut Context<Self>,
    ) {
        if self.changes != changes {
            self.changes = changes;
            cx.notify();
        }
    }

    /// The room the panel has.
    pub(crate) fn set_room(&mut self, room: Size<Pixels>, cx: &mut Context<Self>) {
        if self.room != room {
            self.room = room;
            self.fit(cx);
            cx.notify();
        }
    }

    /// The page of who asks something for the piece: its card follows it.
    pub(crate) fn set_asker(
        &mut self,
        page: Option<Entity<SessionPage>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.asker() == page.as_ref() {
            return;
        }
        self.asker = page.map(|page| {
            let (talk, dock) = {
                let page = page.read(cx);
                (page.conversation().clone(), page.ask_dock().clone())
            };
            Asker {
                _follows: [
                    cx.observe_in(&page, window, |this, _, window, cx| this.follow(window, cx)),
                    cx.observe_in(&talk, window, |this, _, window, cx| this.follow(window, cx)),
                    cx.observe_in(&dock, window, |this, dock, window, cx| {
                        if dock.read(cx).is_stale() {
                            this.follow(window, cx);
                        }
                    }),
                ],
                page,
            }
        });
        self.fit(cx);
        // The shell, which gives it the page, is being updated: what the page says may read it.
        cx.defer_in(window, |this, window, cx| this.follow(window, cx));
        cx.notify();
    }

    /// The card says what waits now on the page of who asks, which is not drawn itself.
    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.asker().cloned() else {
            return;
        };
        let (asks, dock) = {
            let page = page.read(cx);
            (page.asks(cx), page.ask_dock().clone())
        };
        dock.update(cx, |dock, cx| {
            dock.sync(asks, px(0.), window, cx);
            cx.notify();
        });
    }

    /// The card has the width of the panel, and what the panel is tall: past it, it scrolls.
    fn fit(&self, cx: &mut Context<Self>) {
        let Some(page) = self.asker() else {
            return;
        };
        let dock = page.read(cx).ask_dock().clone();
        let height = (self.room.height - design::HEADER * 2.).max(CARD);
        let room = Room {
            width: (self.room.width - space::XL * 2.).max(px(0.)),
            height,
            whole: height,
        };
        if dock.read(cx).room() != room {
            dock.update(cx, |dock, cx| {
                dock.set_room(room);
                cx.notify();
            });
        }
    }
}

fn item_of(pull: &Pull) -> ItemOf {
    ItemOf {
        repository: Some(pull.repository.clone()),
        key: pull.key.clone(),
    }
}

impl PiecePanel {
    /// What it is about, in the words of its ticket, else of its pull request; what it is doing while
    /// it has neither.
    fn about(&self) -> (bool, AnyElement) {
        let held = self.held();
        let shown = || held.iter().filter_map(|(_, item)| self.items.get(item));
        let pending = !held.is_empty() && shown().count() < held.len();
        let said = |said: SharedString| {
            div()
                .id(ABOUT)
                .reads(said.clone())
                .text_reading()
                .child(said)
                .test_support()
                .into_any_element()
        };
        let about = shown().find_map(|item| item.about.as_ref());
        let failed = shown().find_map(|item| item.failed.as_ref());
        let drawn = match (about, failed) {
            (Some((text, drawn)), _) => div()
                .id(ABOUT)
                .reads(text.clone())
                .text_reading()
                .child(drawn.view("piece-panel-about-text"))
                .test_support()
                .into_any_element(),
            (None, Some(why)) => said(say!("project_work.piece.not_read", why = why).into()),
            _ if self.piece.tickets.is_empty() => said(self.piece.says.clone().into()),
            _ => said(say!("project_work.piece.nothing_written").into()),
        };
        (pending && about.is_none(), drawn)
    }

    /// Whose it is, its tickets and its pull requests, each of which opens its page.
    fn whose(&self, cx: &App) -> AnyElement {
        let p = palette(cx);
        let bot = self.piece.bot().and_then(|bot| self.crew.name(bot));
        let who = match bot {
            Some(bot) => Some(say!("project_work.piece.by", bot = bot)),
            None => (!self.piece.sessions.is_empty())
                .then(|| say!("project_work.piece.yours").to_owned()),
        };
        let mut parts = Vec::new();
        parts.extend(who.map(|who| (ElementId::from("piece-panel-who"), who, None)));
        for ticket in &self.piece.tickets {
            let said = say!("project_work.piece.ticket", key = ticket.key);
            let id = ElementId::Name(format!("piece-panel-ticket-{}", ticket.key).into());
            parts.push((id, said, ticket.url.clone()));
        }
        for pull in &self.piece.pulls {
            let said = say!("project_work.piece.pull", key = pull.key);
            let id = format!("piece-panel-pull-{}-{}", pull.repository, pull.key);
            parts.push((ElementId::Name(id.into()), said, pull.url.clone()));
        }
        let parts = parts.into_iter().enumerate().map(|(at, (id, said, url))| {
            let said = SharedString::from(said);
            let part = match url {
                None => div()
                    .id(id)
                    .reads(said.clone())
                    .child(said)
                    .test_support()
                    .into_any_element(),
                Some(url) => {
                    let shell = self.shell.clone();
                    let link = div()
                        .id(id)
                        .cursor_pointer()
                        .aria_label(said.clone())
                        .presses(move |_, _, cx| open_link(&shell, &url, cx));
                    hoverable(link, move |link, hover| {
                        link.text_color(mix(p.mute, p.text, hover)).child(said)
                    })
                    .into_any_element()
                }
            };
            div()
                .flex()
                .gap(space::SM)
                .when(at > 0, |d| d.child("·"))
                .child(part)
        });
        div()
            .flex()
            .flex_wrap()
            .gap_x(space::SM)
            .text_detail()
            .text_color(p.mute)
            .children(parts)
            .into_any_element()
    }

    /// A part under its heading, which folds it; `first` whether it is unfolded at first.
    #[allow(clippy::too_many_arguments)]
    fn part(
        &self,
        id: String,
        title: impl Into<SharedString>,
        count: usize,
        first: bool,
        rows: Vec<AnyElement>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let open = first != self.toggled.contains(&id);
        let (this, key) = (cx.entity().downgrade(), id.clone());
        let toggles = move |_: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| {
                if !this.toggled.remove(&key) {
                    this.toggled.insert(key.clone());
                }
                cx.notify();
            })
            .ok();
        };
        let body = ElementId::Name(format!("{id}-body").into());
        div()
            .pt(space::LG)
            .child(heading(&id, title, count, open, toggles, window, cx))
            .child(presence(body, open, crate::tree::lines(rows)))
            .into_any_element()
    }

    /// The checks of each pull request, those that all passed folded under how many they are.
    fn checks(&self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let several = self.piece.pulls.len() > 1;
        let mut parts = Vec::new();
        for pull in &self.piece.pulls {
            let Some(shown) = self.items.get(&item_of(pull)) else {
                continue;
            };
            if shown.checks.is_empty() {
                continue;
            }
            let passed = (shown.checks.iter())
                .all(|(_, (status, _))| status.read(cx).state() == AgentState::Completed);
            let title = match (passed, several) {
                (true, false) => {
                    say_count!("project_work.piece.passed", shown.checks.len() as u64)
                }
                (_, true) => say!("project_work.piece.checks_of", key = pull.key),
                _ => say!("project_work.piece.checks").to_owned(),
            };
            let rows = (shown.checks.iter())
                .map(|(name, (_, mark))| {
                    let id = check_id(&pull.key, name);
                    fact(id, mark.clone(), name.clone().into(), None, window, cx)
                })
                .collect();
            let id = format!("piece-checks-{}-{}", pull.repository, pull.key);
            parts.push(self.part(id, title, 0, !passed, rows, window, cx));
        }
        parts
    }

    /// The copies the piece changes, each with its lines.
    fn changed(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = palette(cx);
        let mut rows = Vec::new();
        for place in self.piece.places() {
            let Some(lines) = lines_of(&self.changes, std::slice::from_ref(&place)) else {
                continue;
            };
            let id = |part: &str| ElementId::Name(format!("piece-changes-{place}{part}").into());
            let lines = lines_said(id("-lines"), lines, cx);
            let branch = icon(Icon::Branch)
                .size(design::list::PICTURE)
                .text_color(p.mute);
            rows.push(fact(
                id(""),
                branch,
                place.clone().into(),
                Some(lines),
                window,
                cx,
            ));
        }
        if rows.is_empty() {
            return None;
        }
        let (id, title) = (
            "piece-changes".to_owned(),
            say!("project_work.piece.changes"),
        );
        Some(self.part(id, title, 0, true, rows, window, cx))
    }

    /// Its live sessions, each of which opens as it does from anywhere.
    fn its_sessions(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.piece.sessions.is_empty() {
            return None;
        }
        let rows = (self.piece.sessions.iter())
            .map(|one| {
                let (shell, id) = (self.shell.clone(), one.session.id.clone());
                // One of the page's machine has none: it is that machine's.
                let of_page = self.shell.machine().map(str::to_owned);
                let machine = one.session.machine.clone().or(of_page);
                let mark = self.sessions.get(&id).map(|(_, mark)| mark.clone());
                ListRow::new(session_id(&id), one.session.title.clone())
                    .leading(div().children(mark))
                    .on_click(move |_, window, cx| {
                        shell
                            .update(cx, |shell, cx| {
                                shell.show_session_on(&id, machine.as_deref(), window, cx)
                            })
                            .ok();
                    })
                    .into_any_element()
            })
            .collect::<Vec<_>>();
        let (id, title) = (SESSIONS.to_owned(), say!("project_work.piece.sessions"));
        Some(self.part(id, title, rows.len(), true, rows, window, cx))
    }

    /// What can be done of it: talk to its bot, open its page on the forge, hand its ticket.
    fn foot(&self) -> Option<AnyElement> {
        let bot = self.piece.bot().and_then(|bot| {
            let name = self.crew.name(bot)?;
            let (shell, id) = (self.shell.clone(), bot.to_owned());
            let talk = Button::quiet(TALK, say!("project_work.piece.talk", bot = name))
                .leading(crate::glyphs::MESSAGE)
                .on_click(move |_, window, cx| {
                    shell
                        .update(cx, |shell, cx| shell.open_bot(&id, window, cx))
                        .ok();
                });
            Some(talk)
        });
        let pull = self
            .piece
            .pulls
            .iter()
            .rev()
            .find_map(|one| one.url.clone());
        let ticket = self.piece.tickets.iter().find_map(|one| one.url.clone());
        let page = match (pull, ticket) {
            (Some(url), _) => Some((say!("project_work.piece.open_pull"), url)),
            (None, Some(url)) => Some((say!("project_work.piece.open_ticket"), url)),
            _ => None,
        };
        let page = page.map(|(said, url)| {
            let shell = self.shell.clone();
            Button::quiet(OPEN, said).on_click(move |_, _, cx| open_link(&shell, &url, cx))
        });
        let free = self.piece.free();
        (bot.is_some() || page.is_some() || free).then(|| {
            div()
                .flex_none()
                .px(space::LG)
                .py(space::MD)
                .flex()
                .items_center()
                .gap(space::SM)
                .children(bot)
                .children(page)
                .child(div().flex_1())
                .when(free, |d| d.child(self.give.clone()))
                .into_any_element()
        })
    }
}

fn open_link(shell: &ShellOf, url: &str, cx: &mut App) {
    if let Some(shell) = shell.upgrade() {
        shell.read(cx).open_link(url);
    }
}

/// A line that says something and does nothing.
fn fact(
    id: ElementId,
    lead: impl IntoElement,
    said: SharedString,
    trailing: Option<AnyElement>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let words = div()
        .id(id)
        .reads(said.clone())
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .child(said.clone());
    let words = tipped_when_cut(words, said, window, cx);
    div()
        .min_h(design::LINE)
        .px(step::SNUG)
        .flex()
        .items_center()
        .gap(step::SNUG)
        .text_interface()
        .child(div().flex_none().child(lead))
        .child(div().flex_1().min_w_0().child(words))
        .children(trailing)
        .into_any_element()
}

impl Render for PiecePanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::timings::built::<Self>(cx);
        let title = SharedString::from(self.piece.title.clone());
        let shell = self.shell.clone();
        let name = changing("piece-panel-title-fade", title, |title| {
            div()
                .id(TITLE)
                .role(Role::Heading)
                .aria_level(2)
                .aria_label(title.clone())
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_heading()
                .child(title)
                .test_support()
                .into_any_element()
        });
        let header = div()
            .h(design::HEADER)
            .flex_none()
            .pl(space::XL)
            .pr(step::WIDE)
            .flex()
            .items_center()
            .gap(space::MD)
            .child(crate::project_picture::drawn(
                &self.row,
                size::SMALL_PICTURE,
                cx,
            ))
            .child(div().flex_1().min_w_0().child(name))
            .child(
                Button::icon(CLOSE, Icon::Close, say!("project_work.piece.close")).on_click(
                    move |_, window, cx| {
                        shell
                            .update(cx, |shell, cx| shell.close_panel(window, cx))
                            .ok();
                    },
                ),
            );
        let (pending, about) = self.about();
        let skeleton = Skeleton::new("piece-panel-about-skeleton")
            .w(size::SIDE)
            .h(step::WIDE);
        let about = awaiting("piece-panel-about-wait", pending, skeleton, about);
        let whose = self.whose(cx);
        let dock = self.asker().map(|page| page.read(cx).ask_dock().clone());
        let waits = dock.as_ref().is_some_and(|dock| dock.read(cx).waits(cx));
        // The space over the card goes with it.
        let above = fade("piece-panel-asks-space", waits, PANEL, window, cx);
        let card = dock.filter(|dock| dock.read(cx).is_open(cx)).map(|dock| {
            let card = div().id(ASKS).w_full().child(dock).test_support();
            div().pt(space::LG * above).child(card)
        });
        let checks = self.checks(window, cx);
        let changed = self.changed(window, cx);
        let sessions = self.its_sessions(window, cx);
        let foot = self.foot();
        let key = |part: &str| ElementId::Name(format!("enter-{}-{part}", self.piece.id).into());
        let parts = checks.into_iter().chain(changed).chain(sessions);
        div()
            .id("piece-panel-view")
            .size_full()
            .flex()
            .flex_col()
            .child(header)
            .child(
                div()
                    .id("piece-panel-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .px(space::XL)
                    .pb(space::XXL)
                    .child(enter(key("about"), 1, about))
                    .child(enter(key("whose"), 2, div().pt(space::SM).child(whose)))
                    .children(card)
                    .children(
                        parts
                            .enumerate()
                            .map(|(at, part)| enter(key(&format!("part-{at}")), at + 3, part)),
                    ),
            )
            .children(foot)
    }
}

#[cfg(test)]
mod tests {
    use super::first_paragraph;

    #[test]
    fn what_it_is_about_is_the_first_paragraph() {
        let text = "\nPeople come back to **/**.\nAlways.\n\n## Steps\n1. Sign in";
        assert_eq!(
            first_paragraph(text),
            Some("People come back to **/**.\nAlways.")
        );
        assert_eq!(first_paragraph("One line"), Some("One line"));
        assert_eq!(first_paragraph(" \n"), None);
    }
}

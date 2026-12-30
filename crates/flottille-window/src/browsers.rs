//! The rail's Browser section (#1691, `docs/extensions.md`, "The browser in the window"): one card
//! per browser the session's agents drive that is open, each with its page's title, whether it is
//! shown or headless and its own Show/Hide, a picture of the page that the daemon took through the
//! server it drives, its address and when the picture last changed and after what. A card unfolds
//! when its browser opens and folds away when it closes; a new picture cross-fades over the old.
//!
//! The picture opens the larger view, live (#1734): the kit's large dialog, the address with a
//! lock, the state, Show/Hide and the page itself, streamed by the daemon of its machine while the
//! view is open (`live_view`), at the size of the view's box, which the page follows. What the user
//! clicks, scrolls, types and pastes there acts in the page. A dialog the page opens is shown under
//! the picture and answered there.
//!
//! The user and the agent are on an equal footing: Show and Hide start the browser again in that
//! mode, as the agent's own `headed` does, and nothing refuses the agent's calls meanwhile. The
//! state lives in the card's word and the view's header and footer, never in a block that moves
//! the picture. Each browser of a connection, its first and each session an agent named, has its
//! own card, its own state and its own Show/Hide, which switches that browser alone.
//!
//! A child of the session that runs on another machine drives its browsers there: their cards are
//! read there and listed here, and their Show and Hide go there (`via`), as one of this machine's.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::base::input::{Input, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use serde_json::json;

use gpui_design_system::color::mix;
use gpui_design_system::motion::PANEL;
use gpui_design_system::{
    Button, Group, Icon, Item, Listing, Placement, Type as _, changing, fade, icon, palette,
    presence_of, pressable, space,
};
use gpui_kit::{
    AnyElement, App, AppContext as _, Bounds, Context, ElementId, Entity, FocusHandle,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ParentElement, Pixels, Point,
    Render, ScrollDelta, SharedString, StatefulInteractiveElement, Styled, StyledImage as _, Task,
    TestSupportExt as _, WeakEntity, Window, canvas, div, px,
};
use serde_json::Value;

use crate::a11y::Told as _;
use crate::design::{Scale as _, radius};
use crate::live_view::{
    Keyed, Live, LiveFrame, LiveNews, PageDialog, keyed, to_page, to_page_edge, wheeled,
};
use crate::session::{SessionPage, clock};

/// How often a shown browser whose view is open, and no live one, is looked at again.
pub const REFRESH_EVERY: Duration = Duration::from_secs(2);
/// What marks the key of a child's heading among a browser's tabs (#1937): no key of a browser
/// or a tab holds it.
pub const GROUP: &str = "|group|";
/// The thumbnail's size in the rail: 16:9, as a page usually is.
const THUMB_HEIGHT: f32 = 132.;
/// The height of the live view's box: the page is given its size.
const VIEW_HEIGHT: f32 = 480.;
/// The shortest time between two moves of the mouse sent to the page.
const MOVES: Duration = Duration::from_millis(40);

/// A browser open, as `connection.browsers` gives it.
#[derive(Clone, Debug, PartialEq)]
pub struct BrowserCard {
    /// The connection it is of.
    pub name: String,
    /// The browser of the connection it is (`default`: its first, else a session an agent
    /// named), sent with its Show/Hide.
    pub session: String,
    pub title: String,
    pub url: String,
    /// Shown or headless; `None` for a session of its own, whose mode the server does not know.
    pub shown: Option<bool>,
    /// Its picture, a JPEG in base64, as the daemon sent it.
    pub picture: Option<String>,
    pub size: Option<(u32, u32)>,
    pub changed_at: Option<u64>,
    /// What the picture followed: `after click`.
    pub why: Option<String>,
    /// What the last switch between shown and headless did not carry across.
    pub lost: Option<String>,
    /// Its larger view is live (Playwright MCP's browser); else it shows its pictures, read only
    /// (agent-browser's).
    pub live: bool,
    /// The launch of another machine of the page's tree it is read from (its watch's key),
    /// `None` for the page's own machine: what is asked of it goes there.
    pub via: Option<String>,
    /// The tab it is, by the daemon's id (#1801): `None` for a browser whose machine lists no
    /// tabs (agent-browser's, a machine of before), its one page.
    pub tab: Option<u64>,
    /// The agent acts in this tab now.
    pub current: bool,
    /// The browser's tabs, each its own card under the browser's line ([`BrowserCard::pages`]).
    pub tabs: Vec<BrowserCard>,
    /// The agents of the session that acted in this tab (#1937): its root's, or a child's.
    pub agents: Vec<String>,
    /// The machine its browser runs on, `None` for this one: its address is that machine's.
    pub machine: Option<String>,
    /// The child of the session whose tab it is, by its name, under whose heading it is listed;
    /// `None` for the root's own.
    pub group: Option<String>,
}

impl BrowserCard {
    pub fn of(value: &Value) -> BrowserCard {
        let text = |key: &str| value[key].as_str().unwrap_or_default().to_owned();
        let size = match (value["width"].as_u64(), value["height"].as_u64()) {
            (Some(width), Some(height)) => Some((width as u32, height as u32)),
            _ => None,
        };
        let mut card = BrowserCard {
            name: text("name"),
            session: text("session"),
            title: text("title"),
            url: text("url"),
            shown: value["shown"].as_bool(),
            picture: value["picture"].as_str().map(str::to_owned),
            size,
            changed_at: value["changed_at"].as_u64(),
            why: value["why"].as_str().map(str::to_owned),
            lost: value["lost"].as_str().map(str::to_owned),
            live: value["live"] == true,
            via: None,
            tab: None,
            current: true,
            tabs: Vec::new(),
            agents: strings(&value["owners"]),
            machine: None,
            group: None,
        };
        card.tabs = value["tabs"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|tab| {
                let mut of = BrowserCard::of(tab);
                of.tab = Some(tab["id"].as_u64()?);
                of.current = tab["current"] == true;
                of.agents = strings(&tab["agents"]);
                Some(of)
            })
            .collect();
        card
    }

    /// Its pages, one card each, in the browser's order: every tab it lists, each with the
    /// browser's connection, session, state and machine; or itself when it lists none.
    pub fn pages(&self) -> Vec<BrowserCard> {
        if self.tabs.is_empty() {
            let mut page = self.clone();
            page.tab = None;
            page.current = true;
            return vec![page];
        }
        self.tabs
            .iter()
            .map(|tab| BrowserCard {
                name: self.name.clone(),
                session: self.session.clone(),
                shown: self.shown,
                lost: self.lost.clone(),
                live: self.live,
                via: self.via.clone(),
                machine: self.machine.clone(),
                tabs: Vec::new(),
                ..tab.clone()
            })
            .collect()
    }

    /// Its tabs placed under the heading of the child whose they are (#1937): `group` set on
    /// each tab by `name`, which names the agent that owns it, `None` for the root's own.
    pub fn grouped(&mut self, name: impl Fn(&[String]) -> Option<String>) {
        self.group = name(&self.agents);
        for tab in &mut self.tabs {
            tab.group = name(&tab.agents);
        }
    }

    /// The tab of the session's own where its root acts, else its first: what Show opens again
    /// (#1937). `None` for a browser that lists no tabs.
    pub fn own_tab(&self) -> Option<u64> {
        let own = || self.tabs.iter().filter(|tab| tab.group.is_none());
        own()
            .find(|tab| tab.current)
            .or_else(|| own().next())
            .or_else(|| self.tabs.first())
            .and_then(|tab| tab.tab)
    }

    /// Whether its address opens: a web address, of this machine as it is, of another through a
    /// tunnel to that machine (#1937, Machines are one).
    pub fn opens(&self) -> bool {
        self.url.starts_with("http://") || self.url.starts_with("https://")
    }

    /// What the address's tooltip says: the whole address, and the machine it is of when it is
    /// another's.
    pub fn address_tip(&self) -> String {
        match &self.machine {
            None => self.url.clone(),
            Some(machine) => format!("{} · on {machine}", self.url),
        }
    }

    /// The key of its browser among the browsers: one per session of a connection's browser, of
    /// each machine.
    pub fn browser_key(&self) -> String {
        match &self.via {
            Some(via) => format!("{via}:{}/{}", self.name, self.session),
            None => format!("{}/{}", self.name, self.session),
        }
    }

    /// What its browser's line says: the connection, and the session when it is not its first.
    pub fn browser_name(&self) -> String {
        match self.session.as_str() {
            "default" | "" => self.name.clone(),
            session => format!("{} · {session}", self.name),
        }
    }

    /// Its key among the cards: its browser's, and its tab's id when it is one.
    pub fn key(&self) -> String {
        match self.tab {
            Some(tab) => format!("{}#{tab}", self.browser_key()),
            None => self.browser_key(),
        }
    }

    /// What its heading says: the page's title, else its address, else the session's name.
    pub fn heading(&self) -> String {
        [&self.title, &self.url, &self.session]
            .into_iter()
            .find(|text| !text.is_empty())
            .cloned()
            .unwrap_or_default()
    }

    /// `headless` or `shown`, as the card and the view's pill say it; nothing for a session of
    /// its own.
    pub fn state_word(&self) -> Option<&'static str> {
        self.shown.map(|shown| match shown {
            true => "shown",
            false => "headless",
        })
    }

    /// The faint line under the address: `after click · 14:03:41`.
    pub fn changed_line(&self) -> Option<String> {
        let at = self.changed_at?;
        Some(match &self.why {
            Some(why) => format!("{why} · {}", clock(at)),
            None => clock(at),
        })
    }

    /// The view's footer: that it is live, and what acts in the page.
    pub fn footer(&self) -> String {
        if self.live {
            return "Live. Your clicks, scrolls, keys and pastes act in the page, as the agent's \
                    actions do; a list's options are chosen with the arrow keys."
                .to_owned();
        }
        let how = match self.shown == Some(true) {
            true => {
                "Refreshed after each action of the agent, and every 2 s while this view is open"
            }
            false => "Refreshed after each action of the agent",
        };
        match self.changed_line() {
            Some(last) => format!("Read only. {how} · last {last}"),
            None => format!("Read only. {how}"),
        }
    }

    /// What Show/Hide says; none for a session of its own, which the server cannot switch.
    pub fn toggle_label(&self) -> Option<&'static str> {
        self.shown.map(|shown| match shown {
            true => "Hide",
            false => "Show",
        })
    }

    /// What Show/Hide says while the switch it asked runs.
    fn pending_label(&self) -> &'static str {
        match self.shown == Some(true) {
            true => "Hiding…",
            false => "Showing…",
        }
    }
}

/// The strings of a JSON array; none for anything else.
fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|each| each.as_str().map(str::to_owned))
        .collect()
}

/// The heading of a child's tabs under its browser's line (#1937): the child's name.
fn group_heading(key: &str, name: &str, cx: &mut App) -> AnyElement {
    let p = palette(cx);
    let said = SharedString::from(name.to_owned());
    div()
        .id(ElementId::Name(format!("browser-group-{key}").into()))
        .px(space::SM)
        .pt(space::SM)
        .mono_small()
        .text_color(p.mute)
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .reads(said.clone())
        .child(said)
        .test_support()
        .into_any_element()
}

/// The pictures decoded, by the text the daemon sent: each is decoded once.
#[derive(Default)]
struct Pictures {
    decoded: HashMap<String, Arc<gpui_kit::Image>>,
}

impl Pictures {
    fn of(&mut self, picture: &str) -> Option<Arc<gpui_kit::Image>> {
        use base64::Engine as _;
        if let Some(image) = self.decoded.get(picture) {
            return Some(image.clone());
        }
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(picture)
            .ok()?;
        let image = Arc::new(gpui_kit::Image::from_bytes(
            gpui_kit::ImageFormat::Jpeg,
            bytes,
        ));
        self.decoded.insert(picture.to_owned(), image.clone());
        Some(image)
    }

    /// Only those still drawn are kept.
    fn keep(&mut self, cards: &[BrowserCard], frames: &HashMap<String, Vec<Frame>>) {
        self.decoded.retain(|picture, _| {
            cards
                .iter()
                .flat_map(BrowserCard::pages)
                .any(|card| card.picture.as_ref() == Some(picture))
                || frames
                    .values()
                    .flatten()
                    .any(|frame| &frame.picture == picture)
        });
    }
}

/// A picture a card drew, numbered as it came: its layer's id, which no other picture shares, so
/// that the old one fades out under the new one, each with its own fade.
#[derive(Clone)]
struct Frame {
    number: u64,
    picture: String,
}

/// The live view of the card being viewed (#1734).
struct Watching {
    key: String,
    /// Its threads, ended when it is dropped.
    live: Live,
    /// The newest frame, and the picture it drew.
    frame: Option<LiveFrame>,
    image: Option<Arc<gpui_kit::Image>>,
    dialog: Option<PageDialog>,
    /// Why the daemon refused to stream or to play the input.
    failed: Option<SharedString>,
    /// How many frames it was sent.
    heard: usize,
    /// Where the picture's box was drawn, in the window.
    drawn: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// The page's size asked last.
    asked: Option<(u32, u32)>,
    moved_at: Instant,
    focus: FocusHandle,
    /// A prompt's answer, typed.
    answer: Option<Entity<InputState>>,
    /// The buttons pressed in the page and not yet released.
    pressed: Vec<MouseButton>,
    /// The last dialog shown, drawn while it folds away.
    last_dialog: Option<(PageDialog, Option<Entity<InputState>>)>,
}

impl Watching {
    /// The point `position` of the window, in the page, brought to its nearest edge.
    fn at_edge(&self, position: Point<Pixels>) -> Option<(f64, f64)> {
        let drawn = self.drawn.get()?;
        let frame = self.frame.as_ref()?;
        let local = position - drawn.origin;
        to_page_edge(
            (f32::from(local.x), f32::from(local.y)),
            (f32::from(drawn.size.width), f32::from(drawn.size.height)),
            (frame.width, frame.height),
        )
    }

    /// The point `position` of the window, in the page, inside the picture.
    fn at(&self, position: Point<Pixels>) -> Option<(f64, f64)> {
        let drawn = self.drawn.get()?;
        let frame = self.frame.as_ref()?;
        let local = position - drawn.origin;
        to_page(
            (f32::from(local.x), f32::from(local.y)),
            (f32::from(drawn.size.width), f32::from(drawn.size.height)),
            (frame.width, frame.height),
        )
    }
}

/// The rail's Browser section.
pub struct BrowserList {
    page: WeakEntity<SessionPage>,
    cards: Vec<BrowserCard>,
    /// The browsers as drawn: one that closes folds away before it is gone.
    list: Listing<BrowserCard>,
    /// Each browser's tabs as drawn, by the browser's key: a tab that closes folds away.
    tab_lists: HashMap<String, Listing<BrowserCard>>,
    pictures: Pictures,
    /// The pictures each card drew, the newest last: the one before fades out under the new.
    frames: HashMap<String, Vec<Frame>>,
    /// The number of the next picture.
    next_frame: u64,
    /// How many pictures each card drew in the last frame: two while one fades over the other.
    drawn: HashMap<String, usize>,
    /// The card whose Show or Hide runs, and the state it asked: its button says so until the
    /// card says that state, or the daemon refuses.
    pending: Option<(String, bool)>,
    /// Open under its heading: it is what the agents do now.
    open: bool,
    /// The card whose larger view is open.
    viewing: Option<String>,
    /// Its live view.
    watching: Option<Watching>,
    /// Looks at a shown browser again while its view is open, when it is no live one.
    refresher: Option<Task<()>>,
    error: Option<SharedString>,
}

impl BrowserList {
    pub fn new(page: WeakEntity<SessionPage>) -> Self {
        Self {
            page,
            cards: Vec::new(),
            list: Listing::default(),
            tab_lists: HashMap::new(),
            pictures: Pictures::default(),
            frames: HashMap::new(),
            next_frame: 0,
            drawn: HashMap::new(),
            pending: None,
            open: true,
            viewing: None,
            watching: None,
            refresher: None,
            error: None,
        }
    }

    pub fn cards(&self) -> &[BrowserCard] {
        &self.cards
    }

    /// The page whose larger view is open: a tab of a browser.
    pub fn viewing(&self) -> Option<BrowserCard> {
        let key = self.viewing.as_ref()?;
        self.cards
            .iter()
            .flat_map(BrowserCard::pages)
            .find(|card| &card.key() == key)
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Whether the view's live picture streams now.
    /// Whether the daemon is asked to look at the viewed browser again every [`REFRESH_EVERY`].
    pub fn refreshing_now(&self) -> bool {
        self.refresher.is_some()
    }

    pub fn live_now(&self) -> bool {
        self.watching.is_some()
    }

    /// The newest frame the live view drew.
    pub fn live_frame(&self) -> Option<&LiveFrame> {
        self.watching.as_ref()?.frame.as_ref()
    }

    /// How many frames the live view was sent since it opened.
    pub fn live_frames_heard(&self) -> usize {
        self.watching.as_ref().map_or(0, |watching| watching.heard)
    }

    /// The page's size the live view asked last.
    pub fn live_size(&self) -> Option<(u32, u32)> {
        self.watching.as_ref()?.asked
    }

    /// How many pictures the card `key` drew in its rail in the last frame.
    pub fn layers_drawn(&self, key: &str) -> usize {
        self.drawn.get(key).copied().unwrap_or(0)
    }

    /// The card whose Show or Hide runs.
    pub fn pending(&self) -> Option<&str> {
        self.pending.as_ref().map(|(key, _)| key.as_str())
    }

    /// What the daemon listed; nothing is drawn again when it is what was drawn.
    pub fn set(&mut self, cards: Vec<BrowserCard>, cx: &mut Context<Self>) {
        if self.cards == cards {
            return;
        }
        for card in cards.iter().flat_map(BrowserCard::pages) {
            if let Some(picture) = &card.picture {
                let frames = self.frames.entry(card.key()).or_default();
                if frames.last().map(|frame| &frame.picture) != Some(picture) {
                    frames.push(Frame {
                        number: self.next_frame,
                        picture: picture.clone(),
                    });
                    self.next_frame += 1;
                    // The new one and the one it fades over.
                    let extra = frames.len().saturating_sub(2);
                    frames.drain(..extra);
                }
            }
        }
        // A switch ends when its browser says the state asked, or goes with its browser.
        if let Some((key, shown)) = &self.pending {
            let card = cards.iter().find(|card| &card.browser_key() == key);
            if card.is_none_or(|card| card.shown == Some(*shown)) {
                self.pending = None;
            }
        }
        let pages: Vec<String> = cards
            .iter()
            .flat_map(BrowserCard::pages)
            .map(|card| card.key())
            .collect();
        self.frames.retain(|key, _| pages.contains(key));
        self.pictures.keep(&cards, &self.frames);
        // A view whose tab or browser closed closes with it.
        if let Some(key) = &self.viewing
            && !pages.contains(key)
        {
            self.close_view(cx);
        }
        self.cards = cards;
        self.refreshing(cx);
        cx.notify();
    }

    /// The daemon refused to show or hide a browser, and why; none clears it. A refusal ends the
    /// switch that waited.
    pub fn failed(&mut self, why: Option<String>, cx: &mut Context<Self>) {
        if why.is_some() {
            self.pending = None;
        }
        self.error = why.map(Into::into);
        cx.notify();
    }

    /// The daemon answered Show or Hide, refusing it and why or not: the switch that waited ends
    /// whatever the answer, as one that changed nothing has no card to end it.
    pub fn answered(&mut self, refused: Option<String>, cx: &mut Context<Self>) {
        self.pending = None;
        self.failed(refused, cx);
    }

    /// The larger view of the card `key` opens, live.
    pub fn view(&mut self, key: &str, cx: &mut Context<Self>) {
        self.viewing = Some(key.to_owned());
        self.watch(cx);
        self.refreshing(cx);
        cx.notify();
    }

    pub fn close_view(&mut self, cx: &mut Context<Self>) {
        self.viewing = None;
        self.watching = None;
        self.refresher = None;
        cx.notify();
    }

    /// While the view of a shown browser that is no live one is open, the daemon looks at it
    /// again every [`REFRESH_EVERY`]; otherwise nothing is asked.
    fn refreshing(&mut self, cx: &mut Context<Self>) {
        if self
            .viewing()
            .is_none_or(|card| card.live || card.shown != Some(true))
        {
            self.refresher = None;
            return;
        }
        if self.refresher.is_some() {
            return;
        }
        let page = self.page.clone();
        self.refresher = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(REFRESH_EVERY).await;
                let Ok(Some(card)) = this.update(cx, |list, _| list.viewing()) else {
                    break;
                };
                if page
                    .update(cx, |page, cx| page.refresh_browser(&card, cx))
                    .is_err()
                {
                    break;
                }
            }
        }));
    }

    /// The viewed browser's frames read from the daemon of its machine, while its view is open.
    fn watch(&mut self, cx: &mut Context<Self>) {
        // Agent-browser's view shows its pictures: no live view for it.
        let Some(card) = self.viewing().filter(|card| card.live) else {
            self.watching = None;
            return;
        };
        let key = card.key();
        if self
            .watching
            .as_ref()
            .is_some_and(|watching| watching.key == key)
        {
            return;
        }
        let Some((connect, tell)) = self
            .page
            .upgrade()
            .map(|page| page.read(cx).browser_reach(&card))
        else {
            return;
        };
        let live = Live::start(
            connect,
            card.name.clone(),
            card.session.clone(),
            card.tab,
            tell,
        );
        self.watching = Some(Watching {
            key,
            live,
            frame: None,
            image: None,
            dialog: None,
            failed: None,
            heard: 0,
            drawn: Rc::new(Cell::new(None)),
            asked: None,
            moved_at: Instant::now(),
            focus: cx.focus_handle(),
            answer: None,
            pressed: Vec::new(),
            last_dialog: None,
        });
    }

    /// What the live view's threads said, through the page's updates.
    pub fn heard(&mut self, news: LiveNews, cx: &mut Context<Self>) {
        let Some(watching) = self.watching.as_mut() else {
            return;
        };
        match news {
            LiveNews::Frame(frame) => {
                use base64::Engine as _;
                watching.heard += 1;
                if let Some(bytes) = frame.picture.as_deref().and_then(|picture| {
                    base64::engine::general_purpose::STANDARD
                        .decode(picture)
                        .ok()
                }) {
                    watching.image = Some(Arc::new(gpui_kit::Image::from_bytes(
                        gpui_kit::ImageFormat::Jpeg,
                        bytes,
                    )));
                }
                if watching.dialog != frame.dialog {
                    watching.answer = None;
                }
                watching.dialog = frame.dialog.clone();
                watching.failed = None;
                let frame = match (frame.picture.is_none(), watching.frame.take()) {
                    // Only the dialog changed: the picture stays.
                    (true, Some(last)) => LiveFrame {
                        seq: frame.seq,
                        dialog: frame.dialog,
                        ..last
                    },
                    _ => frame,
                };
                watching.frame = Some(frame);
            }
            LiveNews::Failed(why) => watching.failed = Some(why.into()),
        }
        cx.notify();
    }

    /// The user's `input` sent to the page of the live view.
    fn send(&mut self, input: serde_json::Value) {
        if let Some(watching) = &self.watching {
            watching.live.send(input);
        }
    }

    /// A press, a release or a move of the mouse at `position` of the window, in the page: once
    /// the page's size is known, and inside the picture.
    fn pointer(&mut self, kind: &str, position: Point<Pixels>, button: MouseButton, count: usize) {
        // While the page's dialog waits, the page takes nothing: the dialog is answered first.
        let Some(watching) = self.watching.as_mut().filter(|w| w.dialog.is_none()) else {
            return;
        };
        if kind == "move" {
            if watching.moved_at.elapsed() < MOVES {
                return;
            }
            watching.moved_at = Instant::now();
        }
        // A button pressed in the page is released there, wherever the mouse is now.
        let at = match kind {
            "up-out" if !watching.pressed.contains(&button) => return,
            "up-out" => watching.at_edge(position),
            _ => watching.at(position),
        };
        let Some(at) = at else {
            return;
        };
        match kind {
            "down" => watching.pressed.push(button),
            "up" | "up-out" => watching.pressed.retain(|held| *held != button),
            _ => {}
        }
        let kind = if kind == "up-out" { "up" } else { kind };
        let button = match button {
            MouseButton::Right => "right",
            MouseButton::Middle => "middle",
            _ => "left",
        };
        self.send(json!({"kind": kind, "x": at.0, "y": at.1, "button": button,
            "count": count.max(1)}));
    }

    /// The wheel turned over the picture.
    fn wheel(&mut self, position: Point<Pixels>, delta: ScrollDelta) {
        let Some(at) = self
            .watching
            .as_ref()
            .filter(|watching| watching.dialog.is_none())
            .and_then(|watching| watching.at(position))
        else {
            return;
        };
        let (dx, dy) = match delta {
            ScrollDelta::Pixels(delta) => wheeled(f32::from(delta.x), f32::from(delta.y), false),
            ScrollDelta::Lines(delta) | ScrollDelta::Pages(delta) => {
                wheeled(delta.x, delta.y, true)
            }
        };
        self.send(json!({"kind": "wheel", "x": at.0, "y": at.1, "dx": dx, "dy": dy}));
    }

    /// A key pressed while the view is open: to the page, unless a dialog of the page waits.
    fn key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        if self
            .watching
            .as_ref()
            .is_none_or(|watching| watching.dialog.is_some())
        {
            return false;
        }
        let keystroke = &event.keystroke;
        let held = &keystroke.modifiers;
        let Some(keyed) = keyed(
            &keystroke.key,
            keystroke.key_char.as_deref(),
            (held.control, held.alt, held.shift, held.platform),
        ) else {
            return false;
        };
        let input = match keyed {
            Keyed::Press(key) => json!({"kind": "press", "key": key}),
            Keyed::Type(text) => json!({"kind": "type", "text": text}),
            Keyed::Paste => {
                let Some(text) = cx
                    .read_from_clipboard()
                    .and_then(|clipboard| clipboard.text())
                else {
                    return true;
                };
                json!({"kind": "paste", "text": text})
            }
        };
        self.send(input);
        true
    }

    /// The page's dialog answered: accepted (with the prompt's text) or cancelled.
    fn answer(&mut self, accept: bool, cx: &mut Context<Self>) {
        let Some(watching) = self.watching.as_mut() else {
            return;
        };
        let text = watching
            .answer
            .as_ref()
            .filter(|_| accept)
            .map(|field| field.read(cx).value().to_string());
        watching.dialog = None;
        watching.answer = None;
        self.send(json!({"kind": "dialog", "accept": accept, "text": text}));
        cx.notify();
    }

    /// The page follows the size of the view's box, once it was drawn.
    fn follow_size(&mut self) {
        let Some(watching) = self.watching.as_mut() else {
            return;
        };
        let Some(drawn) = watching.drawn.get() else {
            return;
        };
        let size = (
            f32::from(drawn.size.width).round().clamp(100., 4000.) as u32,
            f32::from(drawn.size.height).round().clamp(100., 4000.) as u32,
        );
        if watching.asked == Some(size) {
            return;
        }
        watching.asked = Some(size);
        watching
            .live
            .send(json!({"kind": "resize", "width": size.0, "height": size.1}));
    }

    /// Show or Hide, for the browser of `card`: a quiet button `id`, its word fading into the
    /// other's as the browser switches, and into `Showing…` or `Hiding…`, the button disabled,
    /// while the switch it asked runs. None for a session of its own.
    fn toggle(&self, card: &BrowserCard, id: String, cx: &mut Context<Self>) -> Option<AnyElement> {
        let label = card.toggle_label()?;
        let key = card.browser_key();
        let pending = self.pending.as_ref().is_some_and(|(of, _)| of == &key);
        let label = match pending {
            true => card.pending_label(),
            false => label,
        };
        let (page, list, target) = (self.page.clone(), cx.entity().downgrade(), card.clone());
        let shown = card.shown != Some(true);
        Some(
            changing(format!("{id}-fade"), label, move |label| {
                let (page, list, target, key) =
                    (page.clone(), list.clone(), target.clone(), key.clone());
                Button::quiet(ElementId::Name(id.clone().into()), label.clone())
                    .disabled(pending)
                    .on_click(move |_, _, cx| {
                        list.update(cx, |list, cx| {
                            list.pending = Some((key.clone(), shown));
                            cx.notify();
                        })
                        .ok();
                        page.update(cx, |page, cx| page.show_browser(&target, shown, cx))
                            .ok();
                    })
                    .into_any_element()
            })
            .into_any_element(),
        )
    }

    /// The card's pictures, the newest fading in over the one before, `height` high, letterboxed.
    fn picture(
        &mut self,
        card: &BrowserCard,
        part: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let key = card.key();
        let frames = self.frames.get(&key).cloned().unwrap_or_default();
        let newest = frames.len().saturating_sub(1);
        let layers: Vec<AnyElement> = frames
            .iter()
            .enumerate()
            .filter_map(|(n, frame)| {
                let image = self.pictures.of(&frame.picture)?;
                let shown = fade(
                    ElementId::Name(format!("browser-{part}-frame-{key}-{}", frame.number).into()),
                    n == newest,
                    PANEL,
                    window,
                    cx,
                );
                (n == newest || shown > 0.0).then(|| {
                    div()
                        .absolute()
                        .inset_0()
                        .opacity(shown)
                        .child(
                            gpui_kit::img(image)
                                .size_full()
                                .object_fit(gpui_kit::ObjectFit::Contain),
                        )
                        .into_any_element()
                })
            })
            .collect();
        if part == "thumb" {
            self.drawn.insert(key, layers.len());
        }
        div()
            .relative()
            .size_full()
            .children(layers)
            .into_any_element()
    }

    /// A browser: its line (its name, its state word and its Show/Hide, said once for all its
    /// tabs), then a card per tab, each unfolding as the agent opens it and folding away as it
    /// closes it, sliding when one before it goes.
    fn browser(
        &mut self,
        card: &BrowserCard,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        let key = card.browser_key();
        let id = |part: &str| ElementId::Name(format!("browser-{part}-{key}").into());
        let name = {
            let said = SharedString::from(card.browser_name());
            div()
                .id(id("name"))
                .flex_1()
                .min_w_0()
                .mono_small()
                .text_color(p.mute)
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .reads(said.clone())
                .child(said)
                .test_support()
        };
        let word = card.state_word().map(|word| {
            changing(id("state-fade"), word, {
                let line = id("state");
                move |said| {
                    div()
                        .id(line)
                        .mono_small()
                        .text_color(p.faint)
                        .reads(said.clone())
                        .child(said)
                        .test_support()
                        .into_any_element()
                }
            })
        });
        let pages = card.pages();
        // The mark says which tab the agent acts in, once there is another to tell it from.
        let marked = pages.len() > 1;
        // The root's tabs first, then each child's under its heading (#1937), a heading being an
        // entry of the list, which unfolds and folds away as its tabs come and go.
        let mut groups: Vec<Option<String>> = Vec::new();
        for page in &pages {
            if !groups.contains(&page.group) {
                groups.push(page.group.clone());
            }
        }
        groups.sort_by_key(Option::is_some);
        let mut entries: Vec<(String, BrowserCard)> = Vec::new();
        for group in groups {
            if let Some(name) = &group {
                let heading = BrowserCard {
                    tab: None,
                    tabs: Vec::new(),
                    group: Some(name.clone()),
                    ..card.clone()
                };
                entries.push((format!("{key}{GROUP}{name}"), heading));
            }
            entries.extend(
                pages
                    .iter()
                    .filter(|page| page.group == group)
                    .map(|page| (page.key(), page.clone())),
            );
        }
        let at = cx.background_executor().now();
        let reduce = cx.reduce_motion();
        let tabs = self.tab_lists.entry(key.clone()).or_default();
        tabs.sync(entries, at, reduce);
        let listed: Vec<(String, BrowserCard, Placement)> = tabs
            .rows()
            .map(|listed| {
                (
                    listed.key.to_owned(),
                    listed.value.clone(),
                    listed.placement,
                )
            })
            .collect();
        let tabs: Vec<AnyElement> = listed
            .into_iter()
            .map(|(tab_key, page, placement)| {
                let content = match tab_key.contains(GROUP) {
                    true => group_heading(&tab_key, page.group.as_deref().unwrap_or_default(), cx),
                    false => self.tab_card(&page, marked, window, cx),
                };
                Item::new(
                    ElementId::Name(format!("browser-tab-item-{tab_key}").into()),
                    placement,
                    content,
                )
                .into_any_element()
            })
            .collect();
        div()
            .id(id("card"))
            .flex()
            .flex_col()
            .pt(space::SM)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(space::SM)
                    .px(space::SM)
                    .child(name)
                    .children(word)
                    .children(self.toggle(card, format!("browser-toggle-{key}"), cx)),
            )
            .child(div().flex().flex_col().children(tabs))
            .test_support()
            .into_any_element()
    }

    /// One tab's card: its heading (its title, and `current` while the agent acts in it among
    /// others, `marked`), its picture, its address and when it changed.
    fn tab_card(
        &mut self,
        card: &BrowserCard,
        marked: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        let key = card.key();
        let id = |part: &str| ElementId::Name(format!("browser-{part}-{key}").into());
        let heading = changing(id("title-fade"), card.heading(), {
            let line = id("title");
            move |said| {
                div()
                    .id(line)
                    .min_w_0()
                    .text_interface()
                    .medium()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .reads(said.clone())
                    .child(said)
                    .test_support()
                    .into_any_element()
            }
        });
        // The mark of the agent's tab: it fades in on the tab the agent selects and out of the one
        // it leaves.
        let current = presence_of(
            id("current-block"),
            (marked && card.current).then_some(SharedString::from("current")),
            {
                let line = id("current");
                move |said| {
                    div()
                        .id(line)
                        .mono_small()
                        .text_color(p.acc_ink())
                        .reads(said.clone())
                        .child(said)
                        .test_support()
                        .into_any_element()
                }
            },
        );
        let picture = self.picture(card, "thumb", window, cx);
        let thumb = {
            let list = cx.entity().downgrade();
            let key_open = key.clone();
            pressable(
                div()
                    .id(id("thumb"))
                    .relative()
                    .w_full()
                    .h(px(THUMB_HEIGHT))
                    .rounded(radius::CONTROL)
                    .border_1()
                    .overflow_hidden()
                    .bg(p.card)
                    .cursor_pointer()
                    .aria_label(SharedString::from(format!(
                        "Open the larger view of {}",
                        card.heading()
                    )))
                    .child(picture)
                    .presses(move |_, _, cx| {
                        list.update(cx, |list, cx| list.view(&key_open, cx)).ok();
                    }),
                move |d, hover, press| {
                    // The expand glyph fades in with the hover, as the border does.
                    d.border_color(mix(p.line, p.mute, hover))
                        .opacity(1.0 - 0.15 * press)
                        .child(
                            div()
                                .absolute()
                                .top(px(6.))
                                .right(px(6.))
                                .size(px(22.))
                                .rounded(radius::SMALL)
                                .bg(p.bg)
                                .flex()
                                .items_center()
                                .justify_center()
                                .opacity(hover)
                                .child(icon(Icon::Expand).size(px(13.)).text_color(p.text)),
                        )
                },
            )
        };
        let address = self.address(card, window, cx);
        let changed = presence_of(
            id("changed-block"),
            card.changed_line().map(SharedString::from),
            {
                let (fade_id, line) = (id("changed-fade"), id("changed"));
                move |said| {
                    changing(fade_id, said, move |said| {
                        div()
                            .id(line)
                            .mono_small()
                            .text_color(p.faint)
                            .reads(said.clone())
                            .child(said)
                            .test_support()
                            .into_any_element()
                    })
                    .into_any_element()
                }
            },
        );
        div()
            .id(id("tab"))
            .flex()
            .flex_col()
            .gap(space::XS)
            .px(space::SM)
            .py(space::SM)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(space::SM)
                    .child(div().flex_1().min_w_0().child(heading))
                    .child(current),
            )
            .child(thumb)
            .child(address)
            .child(changed)
            .test_support()
            .into_any_element()
    }

    /// A tab's address (#1937): a link that opens it with the system's default handler, in the
    /// user's own browser, its ink fading with the hover and the press as any link's; its tooltip
    /// the whole address, and the machine it is of when it is another's; beside it, a button that
    /// copies it, said by a toast. An address that does not open here is no link.
    fn address(
        &self,
        card: &BrowserCard,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        let key = card.key();
        let id = |part: &str| ElementId::Name(format!("browser-{part}-{key}").into());
        let opens = card.opens();
        let text = changing(id("url-fade"), card.url.clone(), {
            let line = id("url");
            move |said| {
                div()
                    .id(line)
                    .w_full()
                    .mono_small()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .reads(said.clone())
                    .child(said)
                    .test_support()
                    .into_any_element()
            }
        });
        let url = card.url.clone();
        let machine = card.machine.clone();
        let link = pressable(
            div()
                .id(id("link"))
                .aria_label("Open the address")
                .w_full()
                .min_w_0()
                .text_color(p.faint)
                .when(opens, |link| link.cursor_pointer())
                .child(text)
                .presses(move |_, _, cx| {
                    if opens {
                        crate::tunnels::open_address_on(machine.clone(), &url, cx);
                    }
                }),
            move |d, hover, press| match opens {
                true => d
                    .text_color(mix(p.faint, p.acc_ink(), hover))
                    .opacity(1.0 - 0.15 * press),
                false => d,
            },
        );
        let tipped = gpui_design_system::tipped(
            div()
                .id(id("address"))
                .flex_1()
                .min_w_0()
                .reads(SharedString::from(card.address_tip()))
                .child(link),
            card.address_tip(),
            18.,
            window,
            cx,
        );
        // It fades in once the tab has an address, and out with it.
        let copy = presence_of(
            id("copy-block"),
            (!card.url.is_empty()).then(|| SharedString::from(card.url.clone())),
            {
                let button = id("copy");
                move |copied| {
                    Button::icon(button.clone(), Icon::Copy, "Copy the address")
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
                                copied.to_string(),
                            ));
                            gpui_design_system::toast(
                                gpui_design_system::Toast::success(crate::session::COPIED)
                                    .detail(copied.clone()),
                                cx,
                            );
                        })
                        .into_any_element()
                }
            },
        );
        div()
            .flex()
            .items_center()
            .gap(space::XS)
            .child(tipped)
            // The icon button's own square: the fold frame would take the line's whole width.
            .child(div().flex_none().w(px(28.)).child(copy))
            .into_any_element()
    }

    /// The larger view of the card being viewed, live: the kit's large dialog, open while there is
    /// one.
    fn view_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let card = self.viewing();
        let open = card.is_some();
        let Some(card) = card.or_else(|| self.cards.first().map(|card| card.pages()[0].clone()))
        else {
            return crate::dialogs::modal(VIEW, "Browser", false, cx).into_any_element();
        };
        let key = card.key();
        // The page follows the box as it was last drawn.
        self.follow_size();
        let address = div()
            .id("browser-view-address")
            .flex()
            .items_center()
            .gap(space::XS)
            .min_w_0()
            .child(icon(crate::glyphs::LOCK).size(px(12.)).text_color(p.faint))
            .child(changing(
                "browser-view-url-fade",
                card.url.clone(),
                move |said| {
                    div()
                        .id("browser-view-url")
                        .mono_small()
                        .text_color(p.mute)
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .reads(said.clone())
                        .child(said)
                        .test_support()
                        .into_any_element()
                },
            ))
            .test_support();
        // The kit's tag: a bordered mono chip whose word fades into the next.
        let pill = card
            .state_word()
            .map(|word| gpui_design_system::Tag::new("browser-view-state", word));
        let thumbnail = self.picture(&card, "view", window, cx);
        let this = cx.entity().downgrade();
        // The page's dialog is drawn over the top of the page, where a browser shows it.
        let dialog = self.page_dialog(window, cx);
        let live = self.live_box(&key, thumbnail, dialog, window, cx);
        let failed = presence_of(
            "browser-view-failed-block",
            self.watching
                .as_ref()
                .and_then(|watching| watching.failed.clone()),
            move |said| {
                div()
                    .id("browser-view-failed")
                    .text_small()
                    .text_color(p.fail)
                    .reads(said.clone())
                    .child(said)
                    .test_support()
                    .into_any_element()
            },
        );
        let footer = changing("browser-view-footer-fade", card.footer(), move |said| {
            div()
                .id("browser-view-footer")
                .text_small()
                .text_color(p.faint)
                .reads(said.clone())
                .child(said)
                .test_support()
                .into_any_element()
        });
        let lost = presence_of(
            "browser-view-lost-block",
            card.lost.clone().map(SharedString::from),
            move |said| {
                div()
                    .id("browser-view-lost")
                    .text_small()
                    .text_color(p.faint)
                    .reads(said.clone())
                    .child(said)
                    .test_support()
                    .into_any_element()
            },
        );
        let keys = this.clone();
        crate::dialogs::modal(VIEW, SharedString::from(card.heading()), open, cx)
            .large()
            .under_title(Some(address))
            .action(
                div()
                    .flex()
                    .items_center()
                    .gap(space::SM)
                    .children(pill)
                    .children(self.toggle(&card, "browser-view-toggle".to_owned(), cx)),
            )
            .on_key(move |event: &KeyDownEvent, _, cx| {
                let played = keys
                    .update(cx, |list, cx| list.key(event, cx))
                    .unwrap_or(false);
                if played {
                    cx.stop_propagation();
                }
            })
            .on_close(move |_, cx| {
                this.update(cx, |list, cx| list.close_view(cx)).ok();
            })
            .child(
                div()
                    .id("browser-view")
                    .flex()
                    .flex_col()
                    .gap(space::SM)
                    .child(live)
                    .child(failed)
                    .child(footer)
                    .child(lost)
                    .test_support(),
            )
            .into_any_element()
    }

    /// The live picture's box, [`VIEW_HEIGHT`] high and as wide as the dialog: the page is given
    /// its size, and what the user does on it acts in the page. Until the first frame comes, the
    /// card's picture; the live one fades in over it.
    fn live_box(
        &mut self,
        key: &str,
        thumbnail: AnyElement,
        dialog: AnyElement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        let list = cx.entity().downgrade();
        let (image, drawn, focus) = match &self.watching {
            Some(watching) => (
                watching.image.clone(),
                Some(watching.drawn.clone()),
                Some(watching.focus.clone()),
            ),
            None => (None, None, None),
        };
        let shown = fade(
            ElementId::Name(format!("browser-view-live-in-{key}").into()),
            image.is_some(),
            PANEL,
            window,
            cx,
        );
        let measured = canvas(
            move |bounds, _, _| {
                if let Some(drawn) = &drawn {
                    drawn.set(Some(bounds));
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        let pressed = |kind: &'static str, button: MouseButton| {
            let list = list.clone();
            let focus = focus.clone();
            move |position: Point<Pixels>, count: usize, window: &mut Window, cx: &mut App| {
                if let Some(focus) = &focus {
                    window.focus(focus, cx);
                }
                list.update(cx, |list, _| list.pointer(kind, position, button, count))
                    .ok();
            }
        };
        let mut picture = div()
            .id(ElementId::Name(
                format!("browser-view-picture-{key}").into(),
            ))
            .relative()
            .w_full()
            .h(px(VIEW_HEIGHT))
            .rounded(radius::CONTROL)
            .border_1()
            .border_color(p.card)
            .bg(p.card)
            .overflow_hidden()
            .cursor_default()
            .child(measured)
            .child(div().absolute().inset_0().child(thumbnail))
            .children(image.map(|image| {
                div()
                    .id("browser-view-live")
                    .absolute()
                    .inset_0()
                    .opacity(shown)
                    .bg(p.card)
                    .child(
                        gpui_kit::img(image)
                            .size_full()
                            .object_fit(gpui_kit::ObjectFit::Contain),
                    )
                    .test_support()
            }));
        if let Some(focus) = &self
            .watching
            .as_ref()
            .map(|watching| watching.focus.clone())
        {
            picture = picture.track_focus(focus);
        }
        for button in [MouseButton::Left, MouseButton::Right, MouseButton::Middle] {
            let down = pressed("down", button);
            let up = pressed("up", button);
            picture = picture
                .on_mouse_down(button, move |event, window, cx| {
                    down(event.position, event.click_count, window, cx);
                })
                .on_mouse_up(button, move |event, window, cx| {
                    up(event.position, event.click_count, window, cx);
                })
                .on_mouse_up_out(button, {
                    let list = list.clone();
                    move |event, _, cx| {
                        list.update(cx, |list, _| {
                            list.pointer("up-out", event.position, button, event.click_count)
                        })
                        .ok();
                    }
                });
        }
        let (moved, wheeled) = (list.clone(), list);
        picture = picture.child(
            div()
                .absolute()
                .top(space::SM)
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(div().w(px(420.)).child(dialog)),
        );
        picture
            .on_mouse_move(move |event: &gpui_kit::MouseMoveEvent, _, cx| {
                moved
                    .update(cx, |list, _| {
                        list.pointer("move", event.position, MouseButton::Left, 1)
                    })
                    .ok();
            })
            .on_scroll(move |event: &gpui_kit::ScrollEvent, _, cx| {
                cx.stop_propagation();
                wheeled
                    .update(cx, |list, _| list.wheel(event.position, event.delta))
                    .ok();
            })
            .test_support()
            .into_any_element()
    }

    /// The dialog the page shows, over the top of the picture, answered there: it unfolds when
    /// the page opens it and folds away once answered.
    fn page_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let dialog = self
            .watching
            .as_ref()
            .and_then(|watching| watching.dialog.clone());
        // A prompt's field, made once per dialog, holding what the page offered.
        if let (Some(dialog), Some(watching)) = (&dialog, self.watching.as_mut())
            && dialog.asks_text()
            && watching.answer.is_none()
        {
            let offered = dialog.default.clone();
            let field = cx.new(|cx| crate::project_settings::styled_input("", window, cx));
            field.update(cx, |field, cx| field.set_value(offered, window, cx));
            watching.answer = Some(field);
        }
        let shown = match self.watching.as_mut() {
            Some(watching) => {
                if let Some(dialog) = &dialog {
                    watching.last_dialog = Some((dialog.clone(), watching.answer.clone()));
                }
                watching.last_dialog.clone()
            }
            None => None,
        };
        let list = cx.entity().downgrade();
        presence_of(
            "browser-view-dialog-block",
            dialog.map(|dialog| SharedString::from(dialog.message)),
            move |_| {
                let Some((dialog, answer)) = shown else {
                    return div().into_any_element();
                };
                let (ok, cancel) = (list.clone(), list.clone());
                // Over the page: what is pressed on it never reaches the page beneath.
                div()
                    .id("browser-view-dialog")
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_scroll(|_, _, cx| cx.stop_propagation())
                    .flex()
                    .flex_col()
                    .gap(space::SM)
                    .p(space::SM)
                    .rounded(radius::CONTROL)
                    .border_1()
                    .border_color(p.card)
                    .bg(p.card)
                    .child(
                        div()
                            .id("browser-view-dialog-message")
                            .text_interface()
                            .reads(SharedString::from(dialog.message.clone()))
                            .child(dialog.message.clone())
                            .test_support(),
                    )
                    .children(answer.filter(|_| dialog.asks_text()).map(|field| {
                        div()
                            .id("browser-view-dialog-answer")
                            .child(Input::new(&field))
                            .test_support()
                    }))
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(space::SM)
                            .children(dialog.can_cancel().then(|| {
                                Button::secondary("browser-view-dialog-cancel", "Cancel").on_click(
                                    move |_, _, cx| {
                                        cancel.update(cx, |list, cx| list.answer(false, cx)).ok();
                                    },
                                )
                            }))
                            .child(Button::primary("browser-view-dialog-ok", "OK").on_click(
                                move |_, _, cx| {
                                    ok.update(cx, |list, cx| list.answer(true, cx)).ok();
                                },
                            )),
                    )
                    .test_support()
                    .into_any_element()
            },
        )
        .into_any_element()
    }
}

/// The larger view's dialog.
pub const VIEW: &str = "browser-view-modal";

/// The keys of the browsers `list` draws, those that fold away included.
fn listed_keys(list: &Listing<BrowserCard>) -> Vec<String> {
    list.rows().map(|listed| listed.key.to_owned()).collect()
}

impl Render for BrowserList {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entries: Vec<(String, BrowserCard)> = self
            .cards
            .iter()
            .map(|card| (card.browser_key(), card.clone()))
            .collect();
        let at = cx.background_executor().now();
        self.list.sync(entries, at, cx.reduce_motion());
        let p = palette(cx);
        let present = !self.list.is_empty();
        let listed: Vec<(String, BrowserCard, Placement)> = self
            .list
            .rows()
            .map(|listed| {
                (
                    listed.key.to_owned(),
                    listed.value.clone(),
                    listed.placement,
                )
            })
            .collect();
        let cards: Vec<AnyElement> = listed
            .into_iter()
            .map(|(key, card, placement)| {
                let content = self.browser(&card, window, cx);
                Item::new(
                    ElementId::Name(format!("browser-item-{key}").into()),
                    placement,
                    content,
                )
                .into_any_element()
            })
            .collect();
        // Only the tabs of the browsers still drawn are kept.
        let drawn: Vec<String> = listed_keys(&self.list);
        self.tab_lists.retain(|key, _| drawn.contains(key));
        // Every page open, whichever browser it is in.
        let count: usize = self.cards.iter().map(|card| card.pages().len()).sum();
        let this = cx.entity().downgrade();
        let section = div()
            .id("rail-browser")
            .flex()
            .flex_col()
            .border_t_1()
            .border_color(p.line)
            .pt(space::SM)
            .pb(space::MD)
            .child(
                Group::new("rail-browser-heading", "Browser", count)
                    .header_height(px(32.))
                    .open(self.open)
                    .on_toggle(move |open, _, cx| {
                        this.update(cx, |list, cx| {
                            list.open = open;
                            cx.notify();
                        })
                        .ok();
                    })
                    .child(div().flex().flex_col().children(cards)),
            )
            .child(presence_of(
                "rail-browser-error-block",
                self.error.clone(),
                move |error| {
                    div()
                        .id("rail-browser-error")
                        .px(space::SM)
                        .py(space::XS)
                        .text_small()
                        .text_color(p.fail)
                        .reads(error.clone())
                        .child(error)
                        .test_support()
                        .into_any_element()
                },
            ))
            .test_support();
        let view = self.view_dialog(window, cx);
        div()
            .child(gpui_design_system::presence(
                "rail-browser-presence",
                present,
                section,
            ))
            .child(view)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn card(shown: bool) -> BrowserCard {
        BrowserCard::of(&json!({
            "name": "browser", "session": "default", "title": "Delivery · Invented shop",
            "url": "https://shop.example.com/products", "shown": shown, "picture": null,
            "changed_at": 0, "why": "after open",
        }))
    }

    #[test]
    fn a_card_says_its_state_and_what_its_toggle_does() {
        assert_eq!(card(false).state_word(), Some("headless"));
        assert_eq!(card(false).toggle_label(), Some("Show"));
        assert_eq!(card(true).state_word(), Some("shown"));
        assert_eq!(card(true).toggle_label(), Some("Hide"));
    }

    #[test]
    fn a_session_of_its_own_has_no_state_and_no_toggle() {
        let mut card = card(false);
        card.shown = None;
        assert_eq!(card.state_word(), None);
        assert_eq!(card.toggle_label(), None);
    }

    #[test]
    fn a_card_of_another_machine_has_a_key_of_its_own() {
        let mut there = card(false);
        there.via = Some("server-1".into());
        assert_ne!(there.key(), card(false).key());
    }

    #[test]
    fn the_footer_says_the_view_is_live_and_what_acts_in_the_page() {
        let mut live = card(false);
        live.live = true;
        let footer = live.footer();
        assert!(footer.starts_with("Live. Your clicks, scrolls, keys and pastes act in the page"));
        assert!(footer.contains("arrow keys"), "{footer}");
    }

    #[test]
    fn agent_browser_s_view_says_it_is_read_only_and_how_it_is_refreshed() {
        let footer = card(false).footer();
        assert!(
            footer.starts_with(
                "Read only. Refreshed after each action of the agent · last after open · "
            ),
            "{footer}"
        );
        assert!(
            card(true)
                .footer()
                .contains("every 2 s while this view is open")
        );
    }

    #[test]
    fn each_tab_is_a_card_of_its_own_with_its_browser_s_state() {
        let mut browser = BrowserCard::of(&json!({
            "name": "browser", "session": "work", "title": "Help", "url": "https://a.example.com/help",
            "shown": true, "live": true, "tabs": [
                {"id": 1, "title": "Shop", "url": "https://a.example.com/", "current": false,
                    "picture": null, "why": "after navigate"},
                {"id": 3, "title": "Help", "url": "https://a.example.com/help", "current": true,
                    "picture": null, "why": "after tabs"},
            ],
        }));
        browser.via = Some("server-1".into());
        let pages = browser.pages();
        assert_eq!(pages.len(), 2);
        assert_eq!(pages[0].key(), "server-1:browser/work#1");
        assert_eq!(pages[1].key(), "server-1:browser/work#3");
        assert_eq!(pages[0].browser_key(), browser.browser_key());
        assert_eq!((pages[0].title.as_str(), pages[0].current), ("Shop", false));
        assert_eq!((pages[1].title.as_str(), pages[1].current), ("Help", true));
        assert!(
            pages
                .iter()
                .all(|page| page.shown == Some(true) && page.live)
        );
        assert_eq!(browser.browser_name(), "browser · work");
        // A browser that lists no tabs is its one page.
        let one = card(false);
        assert_eq!(one.pages().len(), 1);
        assert_eq!(one.pages()[0].key(), "browser/default");
        assert_eq!(one.browser_name(), "browser");
    }

    #[test]
    fn a_card_without_a_title_is_named_by_its_address_then_its_session() {
        let mut card = card(false);
        card.title.clear();
        assert_eq!(card.heading(), "https://shop.example.com/products");
        card.url.clear();
        assert_eq!(card.heading(), "default");
    }
}

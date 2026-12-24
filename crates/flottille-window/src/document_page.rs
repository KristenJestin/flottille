//! A document open beside its conversation (`docs/documents.md`): its text, what changed between
//! two of its versions, and its outline and its versions at its right. In a window too narrow for
//! both it takes the page, the conversation one click away. The daemon of the session's machine is
//! asked for everything, whichever it is.

use std::collections::HashSet;
use std::sync::Arc;

use flottille_core::document::merge::Kind;
use flottille_core::document::reading::{self, Block, Body, Change, Compared, Mark, Run, Shape};
use gpui_design_system::color::mix;
use gpui_design_system::motion::{Motion, PANEL, RISE};
use gpui_design_system::{
    Button, Icon, Select, SelectOption, Skeleton, Toast, Type as _, changed, fade, hoverable, icon,
    open_overlay, palette, presence, selectable, space, text_region, tipped_when_cut, toast,
};
use gpui_kit::base::TextSelectionScopeId;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, ElementId, Entity, EventEmitter, FontWeight, HighlightStyle,
    Image, InteractiveElement, IntoElement, ListAlignment, ListOffset, ListState, ParentElement,
    Pixels, Render, SharedString, StatefulInteractiveElement as _, StrikethroughStyle, Styled,
    StyledText, Task, TestSupportExt as _, WeakEntity, Window, div, list, px, relative,
};
use serde_json::{Value, json};

use crate::a11y::Told as _;
use crate::actions::{Actions, Command};
use crate::documents::{Document, DocumentList, LIT, Showing, Version, ago, panel_toggle};
use crate::model::Bot;
use crate::session::{MarkdownPiece, SessionPage};

/// The window this wide holds the conversation and the document; a narrower one, the document.
pub const BESIDE: f32 = 1000.;
/// What the conversation keeps beside a document: a share of the page, between two widths.
const TALK_SHARE: f32 = 0.4;
const TALK: (f32, f32) = (380., 500.);
/// The outline and the versions, and how wide the document is for them to stand beside its text.
const SIDE: f32 = 260.;
const SIDE_ROOM: f32 = 940.;
/// The widest the text gets, its padding included.
const COLUMN: f32 = 728.;
/// How far from the top a title is the one being read.
const READING: f32 = 90.;
/// How far a document slides as it opens over the page.
pub(crate) const SLIDE: f32 = 32.;

/// The page's elements, for a scenario.
pub const PAGE: &str = "document-page";
pub const TEXT: &str = "document-text";
pub const CLOSE: &str = "document-close";
pub const BACK: &str = "document-back";
pub const BACK_NEW: &str = "document-back-new";
pub const TITLE: &str = "document-title";
pub const SIDE_TOGGLE: &str = "document-side-toggle";
pub const SIDE_PANEL: &str = "document-side";
pub const BAR: &str = "document-compare";
pub const FROM: &str = "document-compare-from";
pub const TO: &str = "document-compare-to";
pub const RESTORE: &str = "document-restore";
pub const TO_TEXT: &str = "document-to-text";

pub fn block_id(at: usize) -> ElementId {
    ElementId::Name(format!("document-block-{at}").into())
}
pub fn title_row_id(at: usize) -> ElementId {
    ElementId::Name(format!("document-outline-{at}").into())
}
pub fn version_id(number: u64) -> ElementId {
    ElementId::Name(format!("document-version-{number}").into())
}

/// How wide the document is in a page `room` wide.
pub(crate) fn width_in(room: f32, beside: bool) -> f32 {
    match beside {
        true => room - (room * TALK_SHARE).clamp(TALK.0, TALK.1),
        false => room,
    }
}

/// Two versions compared: from the first kept, or another, to one after it.
type Pair = (Option<u64>, u64);

/// What an answer is for: the session whose page asked, and what it asked of its document.
#[derive(Clone, Debug, PartialEq)]
pub struct Then {
    pub session: String,
    asked: u64,
    what: Asked,
}

#[derive(Clone, Debug, PartialEq)]
enum Asked {
    Text,
    Versions,
    /// What changed between two versions, then the text of the last of them.
    Changes,
    Compared {
        from: Option<u64>,
        to: u64,
        changes: Value,
    },
    Restored(u64),
}

/// The document opened or closed: its page makes room for it, or takes it back.
pub struct Moved;

impl EventEmitter<Moved> for DocumentPage {}

/// What the list of the text holds: a block, or a passage of a comparison.
enum Drawn {
    Text {
        block: Block,
        /// Made when it first comes in sight.
        view: Option<Entity<MarkdownPiece>>,
        /// It is new since a moment: the agent just handed it.
        lit: bool,
    },
    Passage {
        passage: Compared,
        view: Option<Entity<MarkdownPiece>>,
    },
    /// The rows of a table of a comparison, its head first.
    Table(Vec<Vec<Vec<Run>>>),
}

/// The document shown, which stays drawn while it slides away.
struct Shown {
    id: String,
    title: SharedString,
    /// Its versions, the first first; none until they are read.
    versions: Vec<Version>,
    text: Option<Arc<str>>,
    /// The version the text is of.
    of: Option<Version>,
    drawn: Vec<Drawn>,
    /// The titles of its text: the block each is, its level and its words.
    titles: Vec<(usize, u8, SharedString)>,
    list: ListState,
    /// The versions compared, and those last compared, which the bar still says as it folds.
    compared: Option<Pair>,
    bar: Pair,
    /// What it was opened on, until its versions are read.
    wanted: Showing,
    /// How many times what is read was swapped for something else.
    swaps: usize,
    _unlight: Option<Task<()>>,
    /// The scroll to a title: how far it is, the distance, what was scrolled so far.
    glide: Option<(Motion, f32, f32)>,
}

impl Shown {
    fn last(&self) -> u64 {
        self.versions.last().map_or(0, |version| version.number)
    }

    /// The version kept before `number`.
    fn before(&self, number: u64) -> Option<u64> {
        let mut kept = self.versions.iter().rev().map(|version| version.number);
        kept.find(|kept| *kept < number)
    }
}

pub struct DocumentPage {
    page: WeakEntity<SessionPage>,
    /// Asked on the machine of the session.
    asks: Actions,
    session: String,
    list: Entity<DocumentList>,
    open: Option<String>,
    shown: Option<Shown>,
    /// The numbers of the last read and of the last comparison asked: an answer to one before is
    /// late.
    reads: u64,
    compares: u64,
    /// The bot whose page it is, and its picture; none on a session's page.
    bot: Option<Bot>,
    picture: Option<Arc<Image>>,
    /// It stands beside the conversation, and how wide it is.
    beside: bool,
    width: f32,
    /// The user opened or closed the outline and the versions; until then, they show when there is
    /// room.
    side: Option<bool>,
    outline_open: bool,
    versions_open: bool,
    /// The agent said something while the document hides the conversation.
    heard: bool,
    scope: TextSelectionScopeId,
}

impl DocumentPage {
    pub fn new(
        page: WeakEntity<SessionPage>,
        asks: Actions,
        session: String,
        list: Entity<DocumentList>,
    ) -> Self {
        Self {
            page,
            asks,
            session,
            list,
            open: None,
            shown: None,
            reads: 0,
            compares: 0,
            bot: None,
            picture: None,
            beside: true,
            width: 0.,
            side: None,
            outline_open: true,
            versions_open: true,
            heard: false,
            scope: TextSelectionScopeId::new(),
        }
    }

    pub fn list(&self) -> &Entity<DocumentList> {
        &self.list
    }

    /// The document open.
    pub fn open_id(&self) -> Option<&str> {
        self.open.as_deref()
    }

    /// The two versions compared.
    pub fn compared(&self) -> Option<Pair> {
        self.shown.as_ref()?.compared
    }

    /// What is read of it, block by block, as the scenarios look at it.
    pub fn lines(&self) -> Vec<String> {
        let words = |runs: &[Run]| -> String {
            runs.iter()
                .map(|(mark, words)| match mark {
                    Mark::Kept => words.clone(),
                    Mark::Removed => format!("[-{words}]"),
                    Mark::Added => format!("[+{words}]"),
                })
                .collect()
        };
        let shown = self.shown.iter().flat_map(|shown| &shown.drawn);
        shown
            .map(|drawn| match drawn {
                Drawn::Text { block, .. } => block.text.clone(),
                Drawn::Passage { passage, .. } => match &passage.body {
                    Body::Same(_, text) => text.clone(),
                    Body::Words(_, runs) => words(runs),
                    Body::Cells(cells) => cells.iter().map(|cell| words(cell)).collect(),
                },
                Drawn::Table(rows) => rows
                    .iter()
                    .map(|row| {
                        row.iter()
                            .map(|cell| words(cell))
                            .collect::<Vec<_>>()
                            .join(" | ")
                    })
                    .collect::<Vec<_>>()
                    .join("\n"),
            })
            .collect()
    }

    pub fn list_state(&self) -> Option<&ListState> {
        self.shown.as_ref().map(|shown| &shown.list)
    }

    /// How many blocks of the text were made to be drawn.
    pub fn made(&self) -> usize {
        let shown = self.shown.iter().flat_map(|shown| &shown.drawn);
        shown
            .filter(|drawn| {
                matches!(
                    drawn,
                    Drawn::Text { view: Some(_), .. } | Drawn::Passage { view: Some(_), .. }
                )
            })
            .count()
    }

    pub fn set_bot(&mut self, bot: &Bot, picture: Option<Arc<Image>>, cx: &mut Context<Self>) {
        if self.bot.as_ref() != Some(bot) {
            self.list.update(cx, |list, cx| list.set_bot(&bot.name, cx));
            self.bot = Some(bot.clone());
            self.picture = picture;
            cx.notify();
        }
    }

    /// The room its page gives it.
    pub fn set_room(&mut self, width: f32, beside: bool, cx: &mut Context<Self>) {
        if (self.width, self.beside) != (width, beside) {
            (self.width, self.beside) = (width, beside);
            if beside {
                self.heard = false;
            }
            cx.notify();
        }
    }

    /// The conversation goes on out of sight.
    pub fn hear(&mut self, cx: &mut Context<Self>) {
        if self.open.is_some() && !self.beside && !self.heard {
            self.heard = true;
            cx.notify();
        }
    }

    /// The documents of the session as they are now: the one open is read again when it changed,
    /// and closes once the user removed it.
    pub fn set(&mut self, documents: Vec<Document>, cx: &mut Context<Self>) {
        let listed = |id: &str, among: &[Document]| among.iter().any(|one| one.id == id);
        let open = self.open.clone();
        let gone = open.as_deref().is_some_and(|open| {
            listed(open, self.list.read(cx).documents()) && !listed(open, &documents)
        });
        let now = documents
            .iter()
            .find(|document| Some(&document.id) == open.as_ref())
            .cloned();
        self.list.update(cx, |list, cx| list.set(documents, cx));
        if gone {
            return self.close(cx);
        }
        if let (Some(now), Some(shown)) = (now, &self.shown)
            && shown.id == now.id
            && shown.of.as_ref().is_some_and(|of| *of != now.version)
        {
            self.read_again(cx);
        }
    }

    pub fn open(&mut self, id: &str, showing: Showing, cx: &mut Context<Self>) {
        let same = self.open.as_deref() == Some(id);
        self.heard = false;
        if !same {
            let title = self
                .list
                .read(cx)
                .documents()
                .iter()
                .find(|document| document.id == id)
                .map(|document| SharedString::from(document.title.clone()));
            self.side = None;
            self.open = Some(id.to_owned());
            self.shown = Some(Shown {
                id: id.to_owned(),
                title: title.unwrap_or_default(),
                versions: Vec::new(),
                text: None,
                of: None,
                drawn: Vec::new(),
                titles: Vec::new(),
                list: self.new_list(cx),
                compared: None,
                bar: (None, 0),
                wanted: showing,
                swaps: 0,
                _unlight: None,
                glide: None,
            });
            self.list
                .update(cx, |list, cx| list.set_open(Some(id.to_owned()), cx));
            self.read_again(cx);
            cx.emit(Moved);
        } else if let Some(shown) = &mut self.shown {
            shown.wanted = showing;
            match showing {
                Showing::Text => self.to_text(cx),
                _ => self.show_wanted(cx),
            }
        }
        cx.notify();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        if self.open.take().is_none() {
            return;
        }
        self.heard = false;
        self.list.update(cx, |list, cx| list.set_open(None, cx));
        cx.emit(Moved);
        cx.notify();
    }

    fn new_list(&self, cx: &mut Context<Self>) -> ListState {
        let state = ListState::new(0, ListAlignment::Top, px(600.));
        // The title being read moves as the text does.
        let page = cx.entity().downgrade();
        state.set_scroll_handler(move |_, _, cx| {
            page.update(cx, |_, cx| cx.notify()).ok();
        });
        state
    }

    fn ask(&self, method: &str, params: Value, what: Asked) {
        self.asks.send(Command::Ask {
            method: method.to_owned(),
            params,
            then: crate::extensions::Then::Documents(Then {
                session: self.session.clone(),
                asked: self.number(&what),
                what,
            }),
        });
    }

    fn number(&self, what: &Asked) -> u64 {
        match what {
            Asked::Text | Asked::Versions => self.reads,
            _ => self.compares,
        }
    }

    /// Reads the document as it is now, and its versions.
    fn read_again(&mut self, _: &mut Context<Self>) {
        let Some(id) = self.open.clone() else {
            return;
        };
        self.reads += 1;
        self.ask("document.show", json!({"document": id}), Asked::Text);
        self.ask("document.history", json!({"document": id}), Asked::Versions);
    }

    /// The daemon's answer to what this page asked.
    pub fn answered(&mut self, then: Then, answer: Result<Value, String>, cx: &mut Context<Self>) {
        let restored = matches!(then.what, Asked::Restored(_));
        if then.asked != self.number(&then.what) && !restored {
            return;
        }
        let answer = match answer {
            Ok(answer) => answer,
            Err(why) => {
                let said = match restored {
                    true => "Not restored",
                    false => "The document could not be read",
                };
                toast(Toast::failure(said).detail(why), cx);
                // Nothing of it is shown: there is nothing to stay on.
                if !restored
                    && self
                        .shown
                        .as_ref()
                        .is_some_and(|shown| shown.text.is_none())
                {
                    self.close(cx);
                }
                return;
            }
        };
        match then.what {
            Asked::Text => self.text_read(&answer, cx),
            Asked::Versions => {
                let versions = answer["versions"].as_array().into_iter().flatten();
                let versions = versions.filter_map(Version::of).collect();
                if let Some(shown) = &mut self.shown {
                    shown.versions = versions;
                }
                self.show_wanted(cx);
            }
            Asked::Changes => {
                let (from, changes) = (answer["from"].as_u64(), answer["changes"].clone());
                let (Some(to), Some(id)) = (answer["to"].as_u64(), self.open.clone()) else {
                    return;
                };
                self.ask(
                    "document.show",
                    json!({"document": id, "version": to}),
                    Asked::Compared { from, to, changes },
                );
            }
            Asked::Compared { from, to, changes } => {
                let text = answer["text"].as_str().unwrap_or_default();
                self.compare_read(text, from, to, &changes);
            }
            Asked::Restored(number) => {
                toast(
                    Toast::success(format!("Version {number} restored"))
                        .detail("The other versions are kept."),
                    cx,
                );
                self.to_text(cx);
                self.read_again(cx);
            }
        }
        cx.notify();
    }

    fn text_read(&mut self, answer: &Value, cx: &mut Context<Self>) {
        let Some(shown) = &mut self.shown else {
            return;
        };
        let document = Document::of(&answer["document"]);
        let text: Arc<str> = answer["text"].as_str().unwrap_or_default().into();
        // What the agent just wrote is marked a moment, never what the user reads first.
        let news = shown.text.is_some()
            && document
                .as_ref()
                .is_some_and(|document| document.version.by_agent);
        if let Some(document) = document {
            shown.title = document.title.into();
            shown.of = Some(document.version);
        }
        let same = shown.text.as_ref() == Some(&text);
        shown.text = Some(text);
        if !same && shown.compared.is_none() {
            self.draw_text(news, cx);
        }
    }

    /// Draws the text: the blocks that were drawn already stay as they are, where they are.
    fn draw_text(&mut self, news: bool, cx: &mut Context<Self>) {
        let Some(shown) = &mut self.shown else {
            return;
        };
        let blocks = reading::blocks(shown.text.as_deref().unwrap_or_default());
        shown.titles = blocks
            .iter()
            .enumerate()
            .filter_map(|(at, block)| match block.shape {
                Shape::Title(level) => Some((at, level, reading::plain(&block.text).into())),
                _ => None,
            })
            .collect();
        let was = std::mem::take(&mut shown.drawn);
        let same = |drawn: &Drawn, block: &Block| matches!(drawn, Drawn::Text { block: old, .. } if old == block);
        let first = was.iter().zip(&blocks).take_while(|(a, b)| same(a, b));
        let first = first.count();
        let last = was[first..].iter().rev().zip(blocks[first..].iter().rev());
        let last = last.take_while(|(a, b)| same(a, b)).count();
        let known: HashSet<String> = was
            .iter()
            .filter_map(|drawn| match drawn {
                Drawn::Text { block, .. } => Some(block.text.clone()),
                _ => None,
            })
            .collect();
        let (old, new) = (was.len(), blocks.len());
        let mut was: Vec<Option<Drawn>> = was.into_iter().map(Some).collect();
        let mut kept = |at: usize| was.get_mut(at).and_then(Option::take);
        shown.drawn = blocks
            .into_iter()
            .enumerate()
            .map(|(at, block)| {
                let stays = match at {
                    at if at < first => kept(at),
                    at if at >= new - last => kept(at + old - new),
                    _ => None,
                };
                stays.unwrap_or_else(|| Drawn::Text {
                    lit: news && !known.contains(&block.text),
                    block,
                    view: None,
                })
            })
            .collect();
        match old {
            // Put into an empty list, they would leave it scrolled past them.
            0 => shown.list.reset(new),
            _ => shown.list.splice(first..old - last, new - last - first),
        }
        if news {
            shown._unlight = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(LIT).await;
                this.update(cx, |this, cx| {
                    for drawn in this.shown.iter_mut().flat_map(|shown| &mut shown.drawn) {
                        if let Drawn::Text { lit, .. } = drawn {
                            *lit = false;
                        }
                    }
                    cx.notify();
                })
                .ok();
            }));
        }
        cx.notify();
    }

    /// What the document was opened on, once its versions are read.
    fn show_wanted(&mut self, cx: &mut Context<Self>) {
        let Some(shown) = &mut self.shown else {
            return;
        };
        if shown.versions.is_empty() {
            return;
        }
        let wanted = std::mem::replace(&mut shown.wanted, Showing::Text);
        let last = shown.last();
        match wanted {
            Showing::Text => {}
            Showing::Since(number) if number < last => self.compare(Some(number), last, cx),
            Showing::Since(number) => {
                let before = shown.before(number);
                self.compare(before, number, cx);
            }
            Showing::Made(number) => {
                let mut kept = shown.versions.iter().rev();
                let from = kept
                    .find(|version| version.by_agent && version.number < number)
                    .map(|version| version.number);
                let from = from.or(shown.before(number));
                self.compare(from, number, cx);
            }
        }
    }

    /// Reads what changed from one version to another.
    pub fn compare(&mut self, from: Option<u64>, to: u64, cx: &mut Context<Self>) {
        let Some(id) = self.open.clone() else {
            return;
        };
        self.compares += 1;
        let params = match from {
            Some(from) => json!({"document": id, "from": from, "to": to}),
            None => json!({"document": id, "to": to}),
        };
        self.ask("document.compare", params, Asked::Changes);
        cx.notify();
    }

    fn compare_read(&mut self, text: &str, from: Option<u64>, to: u64, changes: &Value) {
        let Some(shown) = &mut self.shown else {
            return;
        };
        let said = |value: &Value| value.as_str().map(str::to_owned);
        let changes: Vec<Change> = changes
            .as_array()
            .into_iter()
            .flatten()
            .map(|change| Change {
                at: change["at"].as_u64().unwrap_or_default() as usize,
                passages: change["passages"].as_u64().unwrap_or(1) as usize,
                before: said(&change["before"]),
                after: said(&change["after"]),
            })
            .collect();
        let mut drawn: Vec<Drawn> = Vec::new();
        for passage in reading::compared(text, &changes) {
            let Compared { kind, level, body } = passage;
            match body {
                Body::Cells(row) => match drawn.last_mut() {
                    Some(Drawn::Table(rows)) if kind == Kind::Row => rows.push(row),
                    _ => drawn.push(Drawn::Table(vec![row])),
                },
                body => drawn.push(Drawn::Passage {
                    passage: Compared { kind, level, body },
                    view: None,
                }),
            }
        }
        shown.list.reset(drawn.len());
        shown.drawn = drawn;
        shown.compared = Some((from, to));
        shown.bar = (from, to);
        shown.swaps += 1;
        shown.glide = None;
    }

    /// Back to the text, from its start.
    pub fn to_text(&mut self, cx: &mut Context<Self>) {
        // A comparison still asked is no longer wanted.
        self.compares += 1;
        let Some(shown) = &mut self.shown else {
            return;
        };
        if shown.compared.take().is_none() {
            return;
        }
        shown.drawn.clear();
        shown.list.reset(0);
        shown.swaps += 1;
        self.draw_text(false, cx);
    }

    /// A version was clicked: what it changed; the one compared, back to the text.
    fn show_version(&mut self, number: u64, cx: &mut Context<Self>) {
        self.leave_side(cx);
        let Some(shown) = &self.shown else {
            return;
        };
        if shown.compared.is_some_and(|(_, to)| to == number) {
            return self.to_text(cx);
        }
        let mut kept = shown.versions.iter().map(|version| version.number);
        let next = kept.find(|kept| *kept > number);
        match (shown.before(number), next) {
            (Some(before), _) => self.compare(Some(before), number, cx),
            // The first has none before it: what the next one made of it.
            (None, Some(next)) => self.compare(Some(number), next, cx),
            (None, None) => {}
        }
    }

    fn restore(&mut self, number: u64) {
        if let Some(id) = &self.open {
            self.ask(
                "document.restore",
                json!({"document": id, "version": number}),
                Asked::Restored(number),
            );
        }
    }

    /// The side shows beside the text, rather than over it.
    fn has_room(&self) -> bool {
        self.width >= SIDE_ROOM
    }

    fn side_open(&self) -> bool {
        self.side.unwrap_or(self.has_room())
    }

    /// Over the text, the side goes once something was chosen in it.
    fn leave_side(&mut self, cx: &mut Context<Self>) {
        if !self.has_room() {
            self.side = Some(false);
            cx.notify();
        }
    }

    /// Brings the title `at` under the top of the text: it glides there when it knows how far it
    /// is, and jumps where it does not.
    fn go_to(&mut self, at: usize, cx: &mut Context<Self>) {
        self.leave_side(cx);
        self.to_text(cx);
        let (now, reduce) = (cx.background_executor().now(), cx.reduce_motion());
        let Some(shown) = &mut self.shown else {
            return;
        };
        let top = shown.list.viewport_bounds().top();
        match shown.list.bounds_for_item(at) {
            Some(bounds) => {
                let mut motion = Motion::settled(0.);
                motion.animate(1., PANEL, now, reduce);
                shown.glide = Some((motion, f32::from(bounds.top() - top), 0.));
            }
            None => shown.list.scroll_to(ListOffset {
                item_ix: at,
                offset_in_item: px(0.),
            }),
        }
        cx.notify();
    }

    /// One step of the glide to a title.
    fn glide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let Some(shown) = &mut self.shown else {
            return;
        };
        if let Some((motion, distance, done)) = shown.glide.take() {
            let aim = distance * motion.value(now);
            shown.list.scroll_by(px(aim - done));
            if motion.is_running(now) {
                shown.glide = Some((motion, distance, aim));
                window.request_animation_frame();
            }
        }
    }

    /// Whose a version is, as it says it.
    fn author(&self, version: &Version) -> SharedString {
        match (version.by_agent, &self.bot) {
            (false, _) => "You".into(),
            (true, Some(bot)) => bot.name.clone().into(),
            (true, None) => "The agent".into(),
        }
    }

    fn header(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let me = cx.entity().downgrade();
        let shown = self.shown.as_ref();
        // Its title comes once the text's own is scrolled away.
        let away = shown.is_some_and(title_is_away);
        let title = shown.map(|shown| shown.title.clone()).unwrap_or_default();
        let named = fade("document-title-shown", away, PANEL, window, cx);
        let heard = fade("document-heard", self.heard, PANEL, window, cx);
        let last = shown.map_or(0, Shown::last);
        let said = match last {
            0 => SharedString::default(),
            last => format!("Version {last}").into(),
        };
        let open = self.side_open();
        let toggle = {
            let me = me.clone();
            panel_toggle(
                SIDE_TOGGLE,
                said,
                match open {
                    true => "Hide the outline and versions",
                    false => "Outline and versions",
                },
                open,
                move |cx| {
                    me.update(cx, |page, cx| {
                        page.side = Some(!page.side_open());
                        cx.notify();
                    })
                    .ok();
                },
                window,
                cx,
            )
        };
        let back = (!self.beside).then(|| {
            let page = self.page.clone();
            let (face, name) = match &self.bot {
                Some(bot) => {
                    let picture = self.picture.clone();
                    let face = crate::bots::avatar(bot, 18., picture, false, window, cx);
                    (Some(face), SharedString::from(bot.name.clone()))
                }
                None => (None, "Conversation".into()),
            };
            hoverable(
                div()
                    .id(BACK)
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(space::SM)
                    .h(px(30.))
                    .px(space::SM)
                    .rounded(px(7.))
                    .text_size(px(13.))
                    .medium()
                    .cursor_pointer()
                    .aria_label(format!("Back to {name}"))
                    .presses(move |_, _, cx| {
                        page.update(cx, |page, cx| page.close_document(cx)).ok();
                    })
                    .child(icon(Icon::Previous).size(px(14.)).text_color(p.text))
                    .children(face)
                    .child(name)
                    // Something was said there since.
                    .child(
                        div()
                            .id(BACK_NEW)
                            .size(px(8. * heard))
                            .rounded_full()
                            .bg(p.run)
                            .opacity(heard)
                            .when(self.heard, |d| d.reads("Something new was said"))
                            .test_support(),
                    ),
                move |d, t| d.bg(p.hover.opacity(t)),
            )
        });
        let close = self.beside.then(|| {
            let page = self.page.clone();
            Button::icon(CLOSE, Icon::Close, "Close the document").on_click(move |_, _, cx| {
                page.update(cx, |page, cx| page.close_document(cx)).ok();
            })
        });
        let width = self.width;
        div()
            .flex_none()
            // The bot's header holds its face, a session's its words.
            .h(px(if self.bot.is_some() { 56. } else { 44. }))
            .pl(if self.beside { space::XL } else { space::MD })
            .pr(space::MD)
            .flex()
            .items_center()
            .gap(space::SM)
            .border_b_1()
            .border_color(p.line)
            .children(back)
            .child(tipped_when_cut(
                div()
                    .id(TITLE)
                    .relative()
                    .top(px(RISE * (1. - named)))
                    .opacity(named)
                    .min_w_0()
                    .max_w(px(width * 0.5 * named))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_size(px(14.))
                    .semibold()
                    .when(away, |d| d.reads(title.clone()))
                    .child(title.clone()),
                title,
                window,
                cx,
            ))
            .child(div().flex_1())
            .child(toggle)
            .children(close)
            .into_any_element()
    }

    /// The two versions compared, each chosen among those kept, Restore and the way back.
    fn bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let Some(shown) = &self.shown else {
            return div().into_any_element();
        };
        let (from, to) = shown.bar;
        let now = crate::shell::now_ms();
        let choice = |id: &'static str,
                      chosen: Option<u64>,
                      among: Vec<&Version>,
                      pick: fn(u64, Pair) -> Pair| {
            let options = among.iter().map(|version| {
                SelectOption::new(
                    version.number.to_string(),
                    format!("Version {}", version.number),
                )
                .line(format!(
                    "{}, {}",
                    self.author(version),
                    ago(now, version.at)
                ))
            });
            let at = among
                .iter()
                .position(|version| Some(version.number) == chosen);
            let numbers: Vec<u64> = among.iter().map(|version| version.number).collect();
            let me = cx.entity().downgrade();
            Select::new(id, options.collect::<Vec<_>>(), at.unwrap_or_default())
                .compact()
                .on_choose(move |at, _, cx| {
                    let Some(number) = numbers.get(at).copied() else {
                        return;
                    };
                    let (from, to) = pick(number, (from, to));
                    me.update(cx, |page, cx| page.compare(from, to, cx)).ok();
                })
        };
        let kept = || shown.versions.iter().rev();
        let befores = kept().filter(|version| version.number < to).collect();
        let afters = kept()
            .filter(|version| from.is_none_or(|from| version.number > from))
            .collect();
        let (restores, backs) = (cx.entity().downgrade(), cx.entity().downgrade());
        div()
            .id(BAR)
            .flex()
            .flex_wrap()
            .items_center()
            .gap(space::SM)
            .pl(space::XL)
            .pr(space::LG)
            .py(space::SM)
            .border_b_1()
            .border_color(p.line)
            .text_size(px(13.))
            .text_color(p.mute)
            .child("From")
            .child(choice(FROM, from, befores, |number, (_, to)| {
                (Some(number), to)
            }))
            .child("to")
            .child(choice(TO, Some(to), afters, |number, (from, _)| {
                (from, number)
            }))
            .child(div().flex_1())
            .children((to != shown.last()).then(|| {
                Button::quiet(RESTORE, format!("Restore version {to}")).on_click(move |_, _, cx| {
                    restores.update(cx, |page, _| page.restore(to)).ok();
                })
            }))
            .child(
                Button::secondary(TO_TEXT, "Back to the text").on_click(move |_, _, cx| {
                    backs.update(cx, |page, cx| page.to_text(cx)).ok();
                }),
            )
            .test_support()
            .into_any_element()
    }

    /// A block of the text, or a passage of a comparison, as the list draws it.
    fn item(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let scope = self.scope;
        let Some(shown) = &mut self.shown else {
            return div().into_any_element();
        };
        let before = at.checked_sub(1).and_then(|at| shown.drawn.get(at));
        let before = before.map(form);
        let count = shown.drawn.len();
        let Some(drawn) = shown.drawn.get_mut(at) else {
            return div().into_any_element();
        };
        let above = gap(before, form(drawn));
        let (content, lit) = match drawn {
            Drawn::Text { block, view, lit } => {
                let view = view
                    .get_or_insert_with(|| MarkdownPiece::article(&block.text, scope, cx))
                    .clone();
                let words = match block.shape {
                    Shape::Item => item_line(item_mark(block.number, block.done, cx), view),
                    _ => view.into_any_element(),
                };
                let words = div().ml(px(UNDER * block.level as f32)).child(words);
                (words.into_any_element(), *lit)
            }
            Drawn::Passage { passage, view } => {
                let level = passage.level as f32;
                let content = match &passage.body {
                    Body::Same(mark, text) => {
                        let same = view
                            .get_or_insert_with(|| MarkdownPiece::article(text, scope, cx))
                            .clone();
                        match passage.kind {
                            Kind::Item => item_line(item_mark(numbered(mark), None, cx), same),
                            _ => same.into_any_element(),
                        }
                    }
                    Body::Words(mark, runs) => changed_words(passage, mark.as_deref(), runs, cx),
                    Body::Cells(_) => div().into_any_element(),
                };
                let content = match passage.kind {
                    Kind::Heading => content,
                    _ => div()
                        .ml(px(UNDER * level))
                        .child(content)
                        .into_any_element(),
                };
                (content, false)
            }
            Drawn::Table(rows) => (table(rows, cx), false),
        };
        let lit_id = ElementId::Name(format!("document-block-{at}-lit").into());
        let lit = fade(lit_id, lit, PANEL, window, cx);
        div()
            .w_full()
            .flex()
            .justify_center()
            .pt(above)
            .when(at + 1 == count, |d| d.pb(space::XXXL))
            .child(
                div().w_full().max_w(px(COLUMN)).px(space::XXL).child(
                    div()
                        .id(block_id(at))
                        .relative()
                        .when(lit > 0., |d| {
                            d.child(
                                div()
                                    .absolute()
                                    .inset(px(-5.))
                                    .rounded(px(5.))
                                    .bg(p.run_bg.opacity(lit)),
                            )
                        })
                        .child(div().relative().child(content))
                        .test_support(),
                ),
            )
            .into_any_element()
    }

    /// The outline of the text and its versions.
    fn side(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let now = crate::shell::now_ms();
        let Some(shown) = &self.shown else {
            return div().into_any_element();
        };
        let reading = being_read(shown);
        let titles = shown.titles.iter().filter(|(_, level, _)| *level > 1);
        let outline: Vec<AnyElement> = titles
            .map(|(at, level, words)| {
                let (at, me) = (*at, cx.entity().downgrade());
                let row = selectable(
                    div()
                        .id(title_row_id(at))
                        .w_full()
                        .pl(if *level > 2 { space::XL } else { space::SM })
                        .pr(space::SM)
                        .py(space::XS)
                        .rounded(px(6.))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_size(px(13.))
                        .cursor_pointer()
                        .aria_label(words.clone())
                        .aria_selected(reading == Some(at))
                        .presses(move |_, _, cx| {
                            me.update(cx, |page, cx| page.go_to(at, cx)).ok();
                        })
                        .child(words.clone()),
                    reading == Some(at),
                    move |d, hover, chosen| {
                        d.bg(mix(p.hover.opacity(hover), p.sel, chosen))
                            .text_color(mix(p.mute, p.text, hover.max(chosen)))
                    },
                );
                row.into_any_element()
            })
            .collect();
        let versions: Vec<AnyElement> = shown
            .versions
            .iter()
            .rev()
            .map(|version| {
                let (number, me) = (version.number, cx.entity().downgrade());
                let chosen = shown.compared.is_some_and(|(_, to)| to == number);
                let name = SharedString::from(format!("Version {number}"));
                let by = SharedString::from(format!(
                    "{} · {}",
                    self.author(version),
                    ago(now, version.at)
                ));
                let said = SharedString::from(version.said.clone());
                let row = selectable(
                    div()
                        .id(version_id(number))
                        .w_full()
                        .px(space::SM)
                        .py(space::XS)
                        .rounded(px(7.))
                        .cursor_pointer()
                        .aria_label(format!("{name} · {by} · {said}"))
                        .aria_selected(chosen)
                        .presses(move |_, _, cx| {
                            me.update(cx, |page, cx| page.show_version(number, cx)).ok();
                        })
                        .child(div().text_size(px(13.5)).text_color(p.text).child(name))
                        .child(div().text_size(px(12.5)).text_color(p.faint).child(by))
                        .child(div().text_size(px(12.5)).text_color(p.faint).child(said)),
                    chosen,
                    move |d, hover, chosen| d.bg(mix(p.hover.opacity(hover), p.sel, chosen)),
                );
                row.into_any_element()
            })
            .collect();
        let me = cx.entity().downgrade();
        div()
            .id("document-side-scroll")
            .size_full()
            .overflow_y_scroll()
            .px(space::MD)
            .py(space::SM)
            .flex()
            .flex_col()
            .child(
                crate::runs::rail_section(
                    "document-outline-heading",
                    "Outline",
                    self.outline_open,
                    crate::runs::rail_fold(me.clone(), |page: &mut Self, open| {
                        page.outline_open = open
                    }),
                )
                .children(outline),
            )
            .child(
                gpui_design_system::Group::new(
                    "document-versions-heading",
                    "Versions",
                    shown.versions.len(),
                )
                .kept()
                .header_height(px(32.))
                .open(self.versions_open)
                .on_toggle(crate::runs::rail_fold(me, |page: &mut Self, open| {
                    page.versions_open = open
                }))
                .children(versions),
            )
            .into_any_element()
    }
}

/// The text's own title is scrolled out of sight.
fn title_is_away(shown: &Shown) -> bool {
    let Some((at, ..)) = shown.titles.iter().find(|(_, level, _)| *level == 1) else {
        return shown.list.logical_scroll_top().item_ix > 0;
    };
    match shown.list.bounds_for_item(*at) {
        Some(bounds) => bounds.bottom() <= shown.list.viewport_bounds().top(),
        None => shown.list.logical_scroll_top().item_ix > *at,
    }
}

/// The block of the title being read: the last one over what is in sight.
fn being_read(shown: &Shown) -> Option<usize> {
    if shown.compared.is_some() {
        return None;
    }
    let line = shown.list.viewport_bounds().top() + px(READING);
    let top = shown.list.logical_scroll_top().item_ix;
    let under = shown.titles.iter().filter(|(_, level, _)| *level > 1);
    under
        .filter(|(at, ..)| match shown.list.bounds_for_item(*at) {
            Some(bounds) => bounds.top() < line,
            None => *at < top,
        })
        .map(|(at, ..)| *at)
        .next_back()
}

/// How far an item is under the one that holds it.
const UNDER: f32 = 26.;

/// What a block is, for the room around it.
#[derive(Clone, Copy, PartialEq)]
enum Form {
    Title(usize),
    Item,
    Table,
    Text,
}

fn form(drawn: &Drawn) -> Form {
    match drawn {
        Drawn::Text { block, .. } => match block.shape {
            Shape::Title(level) => Form::Title(level.into()),
            Shape::Item => Form::Item,
            Shape::Table => Form::Table,
            Shape::Other => Form::Text,
        },
        Drawn::Passage { passage, .. } => match passage.kind {
            Kind::Heading => Form::Title(passage.level),
            Kind::Item => Form::Item,
            _ => Form::Text,
        },
        Drawn::Table(_) => Form::Table,
    }
}

/// The room over a block: the larger of what the one before leaves under it and what it takes.
fn gap(before: Option<Form>, this: Form) -> Pixels {
    let Some(before) = before else {
        return space::XXL;
    };
    let under = match before {
        Form::Title(1) => space::MD,
        Form::Title(2) => space::SM,
        Form::Title(_) => space::XS,
        // As far apart as the prototype's, between two steps of the scale.
        Form::Item if this == Form::Item => return px(6.),
        Form::Item | Form::Text => space::MD,
        Form::Table => space::LG,
    };
    let over = match this {
        Form::Title(1 | 2) => space::XXL,
        Form::Title(_) => space::XL,
        Form::Table => space::SM,
        Form::Item | Form::Text => space::XS,
    };
    under.max(over)
}

/// The size and the line height of a title of the text.
pub(crate) fn title_size(level: usize) -> (f32, f32) {
    match level {
        1 => (26., 1.25),
        2 => (18., 1.35),
        _ => (15., 1.35),
    }
}

/// The words of a passage that changed: those taken out in the red of a removed line, those put in
/// in the green of an added one.
fn marked(runs: &[Run], cx: &App) -> StyledText {
    let p = palette(cx);
    let mut text = String::new();
    let mut marks = Vec::new();
    for (mark, words) in runs {
        let start = text.len();
        text.push_str(words);
        let style = match mark {
            Mark::Kept => continue,
            Mark::Removed => HighlightStyle {
                color: Some(p.mute),
                background_color: Some(p.del),
                strikethrough: Some(StrikethroughStyle {
                    thickness: px(1.),
                    color: Some(p.mute),
                }),
                ..Default::default()
            },
            Mark::Added => HighlightStyle {
                background_color: Some(p.add),
                ..Default::default()
            },
        };
        marks.push((start..text.len(), style));
    }
    StyledText::new(text).with_highlights(marks)
}

/// The number a comparison gives an item (`3.`).
fn numbered(mark: &Option<String>) -> Option<usize> {
    mark.as_ref()?.trim_end_matches('.').parse().ok()
}

/// The mark of an item: its number, whether it is done, or a dot.
fn item_mark(number: Option<usize>, done: Option<bool>, cx: &App) -> AnyElement {
    let p = palette(cx);
    match (done, number) {
        (Some(done), _) => div()
            .size(px(13.))
            .rounded(px(3.))
            .border_1()
            .border_color(p.line2)
            .flex()
            .items_center()
            .justify_center()
            .when(done, |d| {
                d.child(icon(Icon::Check).size(px(9.)).text_color(p.mute))
            })
            .into_any_element(),
        (None, Some(number)) => div()
            .text_size(px(13.5))
            .text_color(p.faint)
            .child(SharedString::from(format!("{number}.")))
            .into_any_element(),
        (None, None) => div()
            .mr(px(2.))
            .size(px(5.))
            .rounded_full()
            .bg(p.faint)
            .into_any_element(),
    }
}

/// An item: its mark in the column at the left of its words, on their first line.
fn item_line(mark: AnyElement, words: impl IntoElement) -> AnyElement {
    div()
        .flex()
        .child(
            div()
                .flex_none()
                .w(px(UNDER))
                .h(px(15. * 1.65))
                .pr(space::SM)
                .flex()
                .items_center()
                .justify_end()
                .child(mark),
        )
        .child(div().flex_1().min_w_0().child(words))
        .into_any_element()
}

fn changed_words(passage: &Compared, number: Option<&str>, runs: &[Run], cx: &App) -> AnyElement {
    let p = palette(cx);
    let words = marked(runs, cx);
    let line = |d: Div| d.text_size(px(15.)).line_height(relative(1.65));
    match passage.kind {
        Kind::Heading => {
            let (size, height) = title_size(passage.level);
            div()
                .text_size(px(size))
                .line_height(relative(height))
                .font_weight(FontWeight::SEMIBOLD)
                .child(words)
                .into_any_element()
        }
        Kind::Item => {
            let number = number.map(str::to_owned);
            item_line(
                item_mark(numbered(&number), None, cx),
                line(div()).child(words),
            )
        }
        Kind::Code => div()
            .p(space::MD)
            .rounded(px(7.))
            .bg(p.card2)
            .mono(12.)
            .child(words)
            .into_any_element(),
        _ => line(div()).child(words).into_any_element(),
    }
}

/// A table of a comparison, its first column at the left and the others at the right.
fn table(rows: &[Vec<Vec<Run>>], cx: &App) -> AnyElement {
    let p = palette(cx);
    div()
        .w_full()
        .flex()
        .flex_col()
        .text_size(px(14.))
        .children(rows.iter().enumerate().map(|(row, cells)| {
            div()
                .w_full()
                .flex()
                .border_b_1()
                .border_color(p.line)
                .when(row == 0, |d| d.text_size(px(12.5)).text_color(p.faint))
                .children(cells.iter().enumerate().map(|(column, cell)| {
                    div()
                        .flex_1()
                        .min_w_0()
                        .py(space::SM)
                        .pr(space::MD)
                        // Not by the text's own alignment, which leaves its marks at the left.
                        .flex()
                        .when(column > 0, |d| d.justify_end())
                        .child(marked(cell, cx))
                }))
        }))
        .into_any_element()
}

/// What stands for the text while it is read: its title and its first lines.
fn waiting() -> impl IntoElement {
    let bar = |n: usize, width: f32, height: f32| {
        Skeleton::new(ElementId::Name(format!("document-skeleton-{n}").into()))
            .w(px(width))
            .h(px(height))
    };
    div().absolute().inset_0().flex().justify_center().child(
        div()
            .w_full()
            .max_w(px(COLUMN))
            .px(space::XXL)
            .pt(space::XXL)
            .flex()
            .flex_col()
            .gap(space::MD)
            .child(bar(0, 280., 26.))
            .child(bar(1, 420., 15.))
            .child(bar(2, 360., 15.))
            .child(bar(3, 400., 15.)),
    )
}

impl Render for DocumentPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        self.glide(window, cx);
        let header = self.header(window, cx);
        let comparing = self.compared().is_some();
        let bar = presence("document-compare-shown", comparing, self.bar(cx));
        let me = cx.entity().downgrade();
        // Escape goes back to the text, once the side that covers it is closed.
        if comparing && self.open.is_some() {
            let me = me.clone();
            open_overlay(
                BAR.into(),
                move |_, cx| {
                    me.update(cx, |page, cx| page.to_text(cx)).ok();
                },
                cx,
            );
        }
        let (open, room) = (self.side_open(), self.has_room());
        let side = fade("document-side-open", open, PANEL, window, cx);
        let over = fade("document-side-over", !room, PANEL, window, cx);
        if open && !room && self.open.is_some() {
            let me = me.clone();
            open_overlay(
                SIDE_PANEL.into(),
                move |_, cx| {
                    me.update(cx, |page, cx| page.leave_side(cx)).ok();
                },
                cx,
            );
        }
        let (count, swaps, read) = match &self.shown {
            Some(shown) => (Some(shown.list.clone()), shown.swaps, shown.text.is_some()),
            None => (None, 0, true),
        };
        let pending = fade("document-reading", !read, PANEL, window, cx);
        // Another thing to read fades in, rising, where the one before was.
        let swap = SharedString::from(swaps.to_string());
        let swapped = changed(&"document-swap".into(), &swap, window, cx);
        let scope = self.scope;
        let text = text_region(TEXT)
            .absolute()
            .top_0()
            .bottom_0()
            .left_0()
            // The side takes its room from the text, or covers it.
            .right(px(SIDE * side * (1. - over)))
            .on_mouse_down(gpui_kit::MouseButton::Left, move |_, window, cx| {
                gpui_kit::base::TextSelection::activate_scope(scope, window, cx)
            })
            .child(
                div()
                    .size_full()
                    .relative()
                    .top(px(RISE * (1. - swapped)))
                    .opacity(swapped * (1. - pending))
                    .children(count.map(|state: ListState| {
                        list(
                            state,
                            cx.processor(|this, at, window, cx| this.item(at, window, cx)),
                        )
                        .size_full()
                    })),
            )
            .when(pending > 0., |d| {
                d.child(div().absolute().inset_0().opacity(pending).child(waiting()))
            })
            .test_support();
        let panel = (side > 0.).then(|| {
            div()
                .id(SIDE_PANEL)
                .absolute()
                .top_0()
                .bottom_0()
                .right(px(-SIDE * (1. - side)))
                .w(px(SIDE))
                .occlude()
                .bg(p.side)
                .border_l_1()
                .border_color(p.line)
                .when(over > 0., |d| {
                    d.shadow(vec![gpui_kit::BoxShadow {
                        color: p.shadow.opacity(0.4 * side * over),
                        offset: gpui_kit::point(px(-18.), px(0.)),
                        blur_radius: px(48.),
                        spread_radius: px(0.),
                        inset: false,
                    }])
                })
                .child(self.side(cx))
                .test_support()
        });
        let veil = (side * over > 0.).then(|| {
            div()
                .id("document-side-veil")
                .absolute()
                .inset_0()
                .occlude()
                .cursor_pointer()
                .bg(p.scrim.opacity(side * over))
                .on_click(move |_, _, cx| {
                    me.update(cx, |page, cx| page.leave_side(cx)).ok();
                })
        });
        div()
            .id(PAGE)
            .size_full()
            .flex()
            .flex_col()
            .bg(p.bg)
            .text_color(p.text)
            .child(header)
            .child(bar)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(text)
                    .children(veil)
                    .children(panel),
            )
            .test_support()
    }
}

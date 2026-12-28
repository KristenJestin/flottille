//! A document open beside its conversation (`docs/documents.md`): its text, what changed between
//! two of its versions, and its outline and its versions at its right. The text is the field: it is
//! corrected where it is read and saves by itself (`written.rs`). In a window too narrow for both
//! it takes the page, the conversation one click away. The daemon of the session's machine is asked
//! for everything, whichever it is; while that machine is off, this one's is asked for the last copy
//! it keeps, with what the user wrote since, and a line says so.

use std::sync::Arc;
use std::time::Duration;

use flottille_core::document::merge::Kind;
use flottille_core::document::reading::{self, Body, Change, Compared, Mark, Run};
use flottille_protocol::{last_copy, quote};
use gpui_design_system::markdown_field::title_size;
use gpui_design_system::motion::{PANEL, RISE};
use gpui_design_system::{
    Button, Icon, MarkdownField, MarkdownFieldEvent, Select, SelectOption, Skeleton, Toast,
    Type as _, changed, changing, fade, hoverable, icon, open_overlay, palette, presence,
    presence_of, space, text_region, tipped_when_cut, toast,
};
use gpui_kit::base::TextSelectionScopeId;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Bounds, Context, Div, ElementId, Entity, EventEmitter,
    FontWeight, HighlightStyle, Image, InteractiveElement, IntoElement, ListAlignment, ListState,
    ParentElement, Pixels, Render, SharedString, StatefulInteractiveElement as _,
    StrikethroughStyle, Styled, StyledText, Task, TestSupportExt as _, WeakEntity, Window, div,
    list, px, relative,
};
use serde_json::{Value, json};

use crate::a11y::Told as _;
use crate::actions::Actions;
use crate::corrections::{self, Said as Kept};
use crate::document_share::{Ask, Share};
use crate::document_side::{DocumentSide, Said, author};
use crate::documents::{Document, DocumentList, Showing, Version, ago, panel_toggle};
use crate::machines::{Unreachable, Unreached, unreachable};
use crate::model::Bot;
use crate::session::{MarkdownPiece, SessionPage};
use crate::written::{Choice, Written};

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

/// How narrow a document says nothing of its saving.
const STATUS_ROOM: f32 = 480.;
/// How long it says that what was written is saved.
const QUIET: Duration = Duration::from_millis(2_500);
/// The words of the header on the text.
const HOW: &str = "Click the text to correct it";
const SAVING: &str = "Saving…";
const SAVED: &str = "Saved";
const NOT_SAVED: &str = "Not saved, trying again";
/// How long before a machine that is on is asked again for what it did not give.
const ASK_AGAIN: Duration = Duration::from_secs(5);

/// The page's elements, for a scenario.
pub const PAGE: &str = "document-page";
pub const TEXT: &str = "document-text";
pub const CLOSE: &str = "document-close";
pub const BACK: &str = "document-back";
pub const BACK_NEW: &str = "document-back-new";
pub const TITLE: &str = "document-title";
pub const SIDE_TOGGLE: &str = "document-side-toggle";
pub const SIDE_PANEL: &str = "document-side";
pub const STATUS: &str = "document-status";
pub const CHOICES: &str = "document-choices";
/// The line that says it is a last copy.
pub const COPY: &str = "document-copy";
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
    document: String,
    asked: u64,
    what: Asked,
}

#[derive(Clone, Debug, PartialEq)]
enum Asked {
    Text,
    /// The text of the last copy kept here, with what the user wrote since.
    Copy,
    Versions,
    /// What the agent handed last, which the user's corrections are told from.
    Handed,
    /// What changed between two versions, then the text of the last of them.
    Changes,
    Compared {
        from: Option<u64>,
        to: u64,
        changes: Value,
    },
    Restored(u64),
}

impl Then {
    /// It was asked of this machine, which keeps the last copy, not of the document's.
    pub(crate) fn is_of_a_copy(&self) -> bool {
        self.what == Asked::Copy
    }
}

/// The document opened or closed: its page makes room for it, or takes it back.
pub struct Moved;

impl EventEmitter<Moved> for DocumentPage {}

/// What the list of a comparison holds.
enum Drawn {
    Passage {
        passage: Compared,
        /// Made when it first comes in sight.
        view: Option<Entity<MarkdownPiece>>,
    },
    /// A row of a table of a comparison.
    Row {
        cells: Vec<Vec<Run>>,
        head: bool,
        moved: bool,
    },
}

/// A title of a text: the block it is, its level and its words.
pub(crate) type TextTitle = (usize, u8, SharedString);

/// The document shown, which stays drawn while it slides away.
struct Shown {
    id: String,
    title: SharedString,
    /// Its versions, the first first; none until they are read.
    versions: Arc<[Version]>,
    /// The text, read and written; none until it is read.
    written: Option<Written>,
    /// The button by the passage selected in it.
    ask: Option<Entity<Ask>>,
    /// The comparison being read, away from the window's thread: a newer one takes its place.
    _comparing: Option<Task<()>>,
    /// The version the text is of.
    of: Option<Version>,
    /// A newer text was read that did not go in: what the user was writing stayed.
    late: bool,
    /// The passage it was opened on, until the text is read.
    sought: Option<String>,
    /// The passages both wrote, still to choose.
    choices: Vec<Choice>,
    /// The titles of its text: the passage each is, its level and its words.
    titles: Arc<[TextTitle]>,
    /// The comparison.
    drawn: Vec<Drawn>,
    list: ListState,
    /// The versions compared, and those last compared, which the bar still says as it folds.
    compared: Option<Pair>,
    bar: Pair,
    /// The former one of the last two compared, while its choice goes.
    before_it: Option<u64>,
    /// What it was opened on, until its versions are read.
    wanted: Showing,
    /// How many times what is read was swapped for something else.
    swaps: usize,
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
    /// Asked on the machine of the session: which one, none for this one.
    asks: Actions,
    machine: Option<String>,
    /// What is known of that machine while it does not answer.
    off: Option<Unreachable>,
    /// What is read is the last copy, and why, until its machine gives the text.
    away: Option<SharedString>,
    /// Until when what was dropped of the user's is said, in milliseconds since the Unix epoch.
    dropped: u64,
    /// What is asked in a moment: a newer wait takes its place.
    _soon: Option<Task<()>>,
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
    /// The outline and the versions, drawn apart.
    outline: Entity<DocumentSide>,
    share: Entity<Share>,
    /// The agent said something while the document hides the conversation.
    heard: bool,
    /// Where the text was read when this was drawn last.
    drawn_at: (bool, Option<usize>),
    /// What the header says of the text: how to correct it, that it saves, that it is saved.
    status: SharedString,
    _quiet: Option<Task<()>>,
    scope: TextSelectionScopeId,
}

impl DocumentPage {
    pub fn new(
        page: WeakEntity<SessionPage>,
        (machine, asks): (Option<String>, Actions),
        session: String,
        list: Entity<DocumentList>,
        cx: &mut Context<Self>,
    ) -> Self {
        let me = cx.entity().downgrade();
        let share = cx.new(|_| Share::new(me.clone()));
        let outline = cx.new(|_| DocumentSide::new(me));
        let off = machine.as_deref().and_then(|name| unreachable(name, cx));
        if machine.is_some() {
            cx.observe_global::<Unreached>(Self::reached).detach();
        }
        Self {
            page,
            asks,
            machine,
            off,
            away: None,
            dropped: 0,
            _soon: None,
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
            outline,
            share,
            heard: false,
            drawn_at: (false, None),
            status: HOW.into(),
            _quiet: None,
            scope: TextSelectionScopeId::new(),
        }
    }

    pub fn list(&self) -> &Entity<DocumentList> {
        &self.list
    }

    /// The times ago its versions say are looked at.
    pub fn tick(&mut self, now: u64, cx: &mut Context<Self>) {
        self.outline.update(cx, |side, cx| side.tick(now, cx));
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
        let Some(shown) = &self.shown else {
            return Vec::new();
        };
        if shown.compared.is_none() {
            let written = shown.written.as_ref();
            return written.map_or(Vec::new(), Written::passages);
        }
        (shown.drawn.iter())
            .map(|drawn| match drawn {
                Drawn::Passage { passage, .. } => {
                    let said = match &passage.body {
                        Body::Same(_, text) => text.clone(),
                        Body::Words(_, runs) => words(runs),
                        Body::Cells(cells) => cells.iter().map(|cell| words(cell)).collect(),
                    };
                    let done = |done: Option<bool>| match done {
                        Some(true) => "[x] ",
                        Some(false) => "[ ] ",
                        None => "",
                    };
                    let moved = if passage.moved { "Moved: " } else { "" };
                    let (was, now) = (done(passage.was_done), done(passage.done));
                    format!("{moved}{was}{now}{said}")
                }
                Drawn::Row { cells, .. } => {
                    let cells: Vec<String> = cells.iter().map(|cell| words(cell)).collect();
                    cells.join(" | ")
                }
            })
            .collect()
    }

    /// The field the text is written in.
    pub fn field(&self) -> Option<&Entity<MarkdownField>> {
        Some(self.shown.as_ref()?.written.as_ref()?.field())
    }

    pub(crate) fn written(&mut self) -> Option<&mut Written> {
        self.shown.as_mut()?.written.as_mut()
    }

    /// The title of the document open and its text as it is written now, once it is read.
    pub(crate) fn shared(&self, cx: &App) -> Option<(SharedString, String)> {
        let shown = self.shown.as_ref().filter(|_| self.open.is_some())?;
        let text = shown.written.as_ref()?.text(cx);
        Some((shown.title.clone(), text))
    }

    /// The document open, as its machine lists it, and its version read.
    pub(crate) fn listed(&self, cx: &App) -> Option<(Document, u64)> {
        let open = self.open.as_ref()?;
        let list = self.list.read(cx);
        let mut listed = list.documents().iter();
        let document = listed.find(|listed| &listed.id == open)?.clone();
        let read = self.shown.as_ref().and_then(|shown| shown.of.as_ref());
        let version = read.map_or(document.version.number, |of| of.number);
        Some((document, version))
    }

    /// Its machine when it is another, and why it cannot be asked anything.
    pub(crate) fn there(&self) -> (Option<String>, Option<SharedString>) {
        let off = self.off.as_ref().map(|off| off.said.clone().into());
        (self.machine.clone(), off)
    }

    pub(crate) fn session_page(&self) -> WeakEntity<SessionPage> {
        self.page.clone()
    }

    /// Whom a passage is asked about: the bot by its name.
    pub(crate) fn whom(&self) -> String {
        let bot = self.bot.as_ref();
        bot.map_or("the agent".to_owned(), |bot| bot.name.clone())
    }

    /// The passage selected in the text, while that is what is read.
    fn passage(&self, cx: &App) -> Option<String> {
        let read = self.open.is_some() && self.compared().is_none();
        self.field().filter(|_| read)?.read(cx).selected()
    }

    /// Where the passage selected stands, while there is someone to ask about it.
    pub(crate) fn asks_about(&self, cx: &App) -> Option<Bounds<Pixels>> {
        let place = self.field()?.read(cx).selection_bounds()?;
        self.passage(cx)?;
        let ended = self.page.upgrade()?.read(cx).ended_line().is_some();
        (!ended).then_some(place)
    }

    /// The passage selected, as it is quoted: its Markdown, then the document and the version it is
    /// of. It is selected no more.
    pub(crate) fn take_passage(&mut self, cx: &mut Context<Self>) -> Option<String> {
        let passage = self.passage(cx)?;
        let field = self.field()?.clone();
        let shown = self.shown.as_ref()?;
        let version = shown.of.as_ref().map_or(1, |of| of.number);
        let from = quote::of_document(&shown.title, version, self.is_pending(cx));
        field.update(cx, |field, cx| field.clear_selection(cx));
        Some(format!("{}\n\n{from}", passage.trim_matches('\n')))
    }

    /// The word of the header on what was written: `Saved`.
    pub fn status(&self) -> &str {
        &self.status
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
        let mut removed = Vec::new();
        for one in self.list.read(cx).documents() {
            if !listed(&one.id, &documents) {
                removed.push(one.id.clone());
            }
        }
        for id in removed {
            corrections::removed(&id, cx);
        }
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

    /// Those this machine keeps the last copy of, which are listed until the session's machine says
    /// its own. It keeps the last changed only: one it has not is not removed for that.
    pub fn set_copies(&mut self, copies: Vec<Document>, cx: &mut Context<Self>) {
        let mut documents = self.list.read(cx).documents().to_vec();
        for copy in copies {
            match documents.iter_mut().find(|listed| listed.id == copy.id) {
                Some(listed) if listed.version.number >= copy.version.number => {}
                Some(listed) => *listed = copy,
                None => documents.push(copy),
            }
        }
        documents.sort_by_key(|document| std::cmp::Reverse(document.version.at));
        self.list.update(cx, |list, cx| list.set(documents, cx));
    }

    /// Its machine went off, or is back.
    fn reached(&mut self, cx: &mut Context<Self>) {
        let machine = self.machine.as_deref();
        let off = machine.and_then(|name| unreachable(name, cx));
        if off == self.off {
            return;
        }
        self.off = off;
        if self.off.is_none() {
            // Back before its copy was to be read.
            self._soon = None;
        }
        if self.open.is_none() {
            return;
        }
        if self.waits() {
            self.say_waits(cx);
        }
        match &self.off {
            Some(off) if self.away.is_some() => {
                self.away = Some(off.said.clone().into());
                cx.notify();
            }
            Some(_) => self.leave(cx),
            // What is read stays the copy until the text itself is.
            None => self.read_again(cx),
        }
    }

    /// Its machine is off: its last copy is read once it has been for a moment, so that a link
    /// made again at once changes nothing.
    fn leave(&mut self, cx: &mut Context<Self>) {
        let Some(off) = &self.off else {
            return;
        };
        let gone = Duration::from_millis(crate::shell::now_ms().saturating_sub(off.since));
        let left = last_copy::JUST_LOST.saturating_sub(gone);
        let said = off.said.clone().into();
        if left.is_zero() {
            return self.read_copy(said, cx);
        }
        self.soon(left, cx, |page, cx| {
            if page.off.is_some() {
                page.read_copy(said, cx);
            }
        });
    }

    fn read_copy(&mut self, why: SharedString, cx: &mut Context<Self>) {
        self._soon = None;
        self.away = Some(why);
        self.ask_copy();
        cx.notify();
    }

    /// Its machine, which is on, did not answer: asked again in a moment, its last copy read
    /// meanwhile when nothing else is.
    fn unanswered(&mut self, cx: &mut Context<Self>) {
        // It is known by now that it is off, or will be.
        if self.off.is_some() {
            return;
        }
        let Some(machine) = self.machine.clone() else {
            return;
        };
        if self.away.is_some() || self.written().is_some() {
            return self.soon(ASK_AGAIN, cx, Self::read_again);
        }
        self.soon(last_copy::JUST_LOST, cx, move |page, cx| {
            let why = last_copy::unreachable(&machine, last_copy::Known::Nothing);
            page.read_copy(why.into(), cx);
            page.soon(ASK_AGAIN, cx, Self::read_again);
        });
    }

    fn soon(
        &mut self,
        wait: Duration,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
    ) {
        self._soon = Some(cx.spawn(async move |page, cx| {
            cx.background_executor().timer(wait).await;
            page.update(cx, then).ok();
        }));
    }

    /// The last copy kept here of `document`, or of several when it names none, reads otherwise.
    pub fn copy_changed(&mut self, document: Option<&str>, cx: &mut Context<Self>) {
        let open = self.open.as_deref();
        let of_this = document.is_none_or(|document| Some(document) == open);
        if of_this && (self.away.is_some() || self.waits()) {
            self.read_again(cx);
        }
    }

    /// Something the user wrote of it waits here for its machine.
    fn waits(&self) -> bool {
        let written = self.shown.as_ref().and_then(|shown| shown.written.as_ref());
        written.is_some_and(|written| written.waits)
    }

    /// The header says that what the user wrote waits; while its machine is back and takes it, that
    /// it saves.
    fn say_waits(&mut self, cx: &mut Context<Self>) {
        let word = match (&self.off, &self.machine) {
            (Some(_), Some(machine)) => last_copy::kept(machine).into(),
            _ => SharedString::from(SAVING),
        };
        self.say(word, cx);
    }

    /// Why what only its machine has cannot be read now, while it does not answer.
    fn only_there(&self) -> Option<SharedString> {
        let off = self.off.as_ref().map(|off| off.said.as_str());
        let why = self.away.as_deref().or(off)?;
        Some(last_copy::versions(why).into())
    }

    /// Says it in place of what was asked, which is no failure.
    fn say_only_there(&self, cx: &mut Context<Self>) {
        let machine = self.machine.as_deref().unwrap_or_default();
        let why = match self.only_there() {
            Some(why) => why,
            None => {
                let nothing = last_copy::unreachable(machine, last_copy::Known::Nothing);
                last_copy::versions(&nothing).into()
            }
        };
        toast(
            Toast::notice(format!("Its versions are on {machine}")).detail(why),
            cx,
        );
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
            self.say(if corrections::known_how(cx) { "" } else { HOW }, cx);
            self.open = Some(id.to_owned());
            self.shown = Some(Shown {
                id: id.to_owned(),
                title: title.unwrap_or_default(),
                versions: Arc::default(),
                written: None,
                ask: None,
                _comparing: None,
                of: None,
                late: false,
                sought: None,
                choices: Vec::new(),
                titles: Arc::default(),
                drawn: Vec::new(),
                list: self.new_list(cx),
                compared: None,
                bar: (None, 0),
                before_it: None,
                wanted: showing,
                swaps: 0,
            });
            self.list
                .update(cx, |list, cx| list.set_open(Some(id.to_owned()), cx));
            self.away = None;
            self._soon = None;
            self.dropped = crate::shell::now_ms();
            match (&self.off, &self.machine) {
                (Some(_), _) => self.leave(cx),
                // Something of it may still wait here, which the copy has and its machine has not.
                (None, Some(_)) => self.ask_copy(),
                (None, None) => self.read_again(cx),
            }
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

    /// Opens the document `id` where `passage`, quoted from it, is written.
    pub(crate) fn open_at(&mut self, id: &str, passage: String, cx: &mut Context<Self>) {
        self.open(id, Showing::Text, cx);
        if let Some(shown) = &mut self.shown {
            shown.sought = Some(passage);
        }
        self.seek(cx);
    }

    /// Goes to the passage sought, once the text is read, and lights it a moment. One that was
    /// written otherwise since is said, and the text stays where it is.
    fn seek(&mut self, cx: &mut Context<Self>) {
        let Some(shown) = self.shown.as_mut().filter(|shown| shown.written.is_some()) else {
            return;
        };
        let Some(sought) = shown.sought.take() else {
            return;
        };
        let written = shown.written.as_mut().expect("it is read");
        match written.places_of(&sought, cx) {
            Some(places) => {
                let at = places.start;
                written.light(places.collect(), cx);
                self.go_to(at, cx);
            }
            None => toast(
                Toast::notice("That passage changed since")
                    .detail("The document says something else there now."),
                cx,
            ),
        }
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

    /// Asks its machine something of `document`.
    fn ask(&self, method: &str, document: &str, mut params: Value, what: Asked) {
        params["document"] = json!(document);
        let then = Then {
            session: self.session.clone(),
            document: document.to_owned(),
            asked: self.number(&what),
            what,
        };
        let here = then.is_of_a_copy();
        let then = crate::extensions::Then::Documents(then);
        self.asks.ask_document(here, method, params, then);
    }

    fn number(&self, what: &Asked) -> u64 {
        match what {
            Asked::Text | Asked::Copy | Asked::Versions | Asked::Handed => self.reads,
            Asked::Changes | Asked::Compared { .. } | Asked::Restored(_) => self.compares,
        }
    }

    /// Reads the document as it is now, and its versions: its last copy while its machine is off,
    /// or has yet to take what waits here for it.
    fn read_again(&mut self, _: &mut Context<Self>) {
        match (&self.off, &self.away) {
            (Some(_), Some(_)) => return self.ask_copy(),
            _ if self.waits() => return self.ask_copy(),
            // Off a moment ago: its copy is read once it is for good.
            (Some(_), None) => return,
            (None, _) => {}
        }
        self.ask_there();
    }

    fn ask_copy(&mut self) {
        let Some(id) = self.open.clone() else {
            return;
        };
        self.reads += 1;
        self.ask("document.show", &id, json!({}), Asked::Copy);
    }

    fn ask_there(&mut self) {
        let Some(id) = self.open.clone() else {
            return;
        };
        self.reads += 1;
        self.ask("document.show", &id, json!({}), Asked::Text);
        self.ask("document.history", &id, json!({}), Asked::Versions);
    }

    /// The daemon's answer to what this page asked.
    pub fn answered(&mut self, then: Then, answer: Result<Value, String>, cx: &mut Context<Self>) {
        let restored = matches!(then.what, Asked::Restored(_));
        // Of another document, opened before this one: only what was done to it is said.
        let of_this = self.open.as_ref() == Some(&then.document);
        if !of_this && !restored {
            return;
        }
        if then.asked != self.number(&then.what) && !restored {
            return;
        }
        let far = self.machine.is_some() && then.what != Asked::Copy;
        let answer = match answer {
            // Nothing says anything of the document: its machine did not answer.
            Ok(answer) if answer["unreachable"].is_string() => {
                match &then.what {
                    Asked::Text if far => return self.unanswered(cx),
                    // Asked with the text, or for it.
                    Asked::Versions | Asked::Handed if far => return,
                    Asked::Changes | Asked::Compared { .. } if far => {
                        return self.say_only_there(cx);
                    }
                    _ => {}
                }
                Err(answer["unreachable"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned())
            }
            answer => answer,
        };
        let answer = match answer {
            Ok(answer) => answer,
            Err(why) => {
                let written = self.shown.as_ref().is_some_and(|s| s.written.is_some());
                if then.is_of_a_copy() && self.off.is_none() {
                    // None is kept any more, and its machine is on: it says what became of it.
                    if let Some(written) = self.written() {
                        written.waits = false;
                    }
                    if written || self.away.is_none() {
                        return self.ask_there();
                    }
                }
                // What was read of it stays: the list says it once it is gone.
                if written && self.away.is_some() && !restored {
                    return;
                }
                if !written && let Some((known, text)) = corrections::pending(&then.document, cx) {
                    // What they wrote is here, whatever its machine says.
                    self.write_in(&text, &known, cx);
                    self.say(SAVING, cx);
                    cx.notify();
                    return;
                }
                let said = match then.what {
                    Asked::Restored(_) => "Not restored",
                    _ => "The document could not be read",
                };
                let why = match (then.is_of_a_copy(), &self.away) {
                    (true, Some(off)) => format!("{off}, and its text is there alone."),
                    _ => why,
                };
                toast(Toast::failure(said).detail(why), cx);
                if !written && !matches!(then.what, Asked::Restored(_)) {
                    // Nothing of it is shown: there is nothing to stay on.
                    self.close(cx);
                }
                return;
            }
        };
        match then.what {
            Asked::Text => {
                if self.off.is_none() {
                    self.away = None;
                    self._soon = None;
                }
                self.text_read(&answer, cx);
            }
            Asked::Copy => self.copy_read(&answer, cx),
            Asked::Versions => {
                let versions = answer["versions"].as_array().into_iter().flatten();
                let versions = versions.filter_map(Version::of).collect();
                if let Some(shown) = &mut self.shown {
                    shown.versions = versions;
                }
                self.ask_handed();
                self.show_wanted(cx);
            }
            Asked::Handed => {
                // With what the user wrote before it: they corrected nothing since.
                let handed = answer["text"].as_str();
                if let (Some(shown), Some(handed)) = (&mut self.shown, handed)
                    && let Some(written) = &mut shown.written
                {
                    written.handed_is(handed, cx);
                }
            }
            Asked::Changes => {
                let (from, changes) = (answer["from"].as_u64(), answer["changes"].clone());
                let Some(to) = answer["to"].as_u64() else {
                    return;
                };
                self.ask(
                    "document.show",
                    &then.document,
                    json!({"version": to}),
                    Asked::Compared { from, to, changes },
                );
            }
            Asked::Compared { from, to, changes } => {
                let text = answer["text"].as_str().unwrap_or_default();
                self.compare_read(text, from, to, &changes, cx);
            }
            Asked::Restored(number) => {
                let waits = answer["waits"].is_string();
                let said = match &self.machine {
                    Some(machine) if waits => Toast::success(last_copy::goes_back(number, machine)),
                    _ => Toast::success(format!("Version {number} restored"))
                        .detail("The other versions are kept."),
                };
                toast(said, cx);
                if of_this {
                    if waits {
                        self.kept_here(cx);
                    }
                    // Another comparison asked since is not the one it was asked from: it stays.
                    if then.asked == self.compares {
                        self.to_text(cx);
                    }
                    self.read_again(cx);
                }
            }
        }
        cx.notify();
    }

    /// What the user did of the document waits here for its machine, whose copy reads with it.
    fn kept_here(&mut self, cx: &mut Context<Self>) {
        if let Some(written) = self.written() {
            written.waits = true;
        }
        // Its machine is known to be off before the window hears it.
        if let (Some(off), None) = (&self.off, &self.away) {
            self.away = Some(off.said.clone().into());
        }
        self.say_waits(cx);
    }

    /// The last copy kept here, with what waits for its machine.
    fn copy_read(&mut self, answer: &Value, cx: &mut Context<Self>) {
        let count = |key: &str| answer["document"][key].as_u64().unwrap_or_default();
        // With what its machine has taken already, whose own text is on its way.
        let waiting = count("waiting") > 0;
        let sent = count("waiting") <= count("taken");
        let waited = self.waits();
        let dropped = self.say_dropped(answer, cx);
        let reading = self.shown.as_ref().is_some_and(|s| s.written.is_some());
        if !reading && !waiting && self.off.is_none() && self.away.is_none() {
            // Just opened, and nothing waits here.
            return self.ask_there();
        }
        if self.off.is_none() && (waiting || waited) {
            // An event that did not come is made up for.
            self.soon(ASK_AGAIN, cx, Self::read_again);
        }
        if waited && !waiting {
            if let Some(written) = self.written() {
                written.waits = false;
            }
            if !dropped && !self.is_pending(cx) {
                // Its machine took all of it, and has the text.
                let said = self.says_waiting();
                self.say(if said { SAVED } else { "" }, cx);
            }
            if self.off.is_none() {
                return self.ask_there();
            }
        }
        self.text_read(answer, cx);
        if waiting && let Some(written) = self.written() {
            written.waits = true;
            let said = self.says_waiting();
            match (self.is_pending(cx) || dropped, sent, &self.off) {
                (true, ..) => {}
                (_, false, _) => self.say_waits(cx),
                // It is there, and went off before this machine had its text back.
                (_, true, Some(_)) if said => self.say(SAVED, cx),
                (_, true, _) => {}
            }
        }
        // It was opened on what its machine alone has.
        let wanted = self.shown.as_mut().map(|shown| &mut shown.wanted);
        if self.away.is_some()
            && wanted
                .is_some_and(|wanted| std::mem::replace(wanted, Showing::Text) != Showing::Text)
        {
            self.say_only_there(cx);
        }
    }

    /// The header says that something waits, or saves.
    fn says_waiting(&self) -> bool {
        let kept = self.machine.as_deref().map(last_copy::kept);
        self.status == SAVING || Some(self.status.as_ref()) == kept.as_deref()
    }

    /// Says what was dropped since the document was opened of what waited, in the notice's words:
    /// whether something was. The text goes back to its machine's.
    fn say_dropped(&mut self, answer: &Value, cx: &mut Context<Self>) -> bool {
        let dropped = &answer["dropped"];
        let (Some(at), Some(text)) = (dropped["at"].as_u64(), dropped["text"].as_str()) else {
            return false;
        };
        if at <= self.dropped {
            return false;
        }
        self.dropped = at;
        let machine = self.machine.as_deref().unwrap_or_default();
        toast(
            Toast::failure(format!("Not made on {machine}")).detail(text.to_owned()),
            cx,
        );
        if !self.is_pending(cx) {
            self.say("", cx);
        }
        true
    }

    /// Something the user wrote of it is not sent yet.
    fn is_pending(&self, cx: &App) -> bool {
        let shown = self.shown.as_ref();
        shown.is_some_and(|shown| corrections::pending(&shown.id, cx).is_some())
    }

    fn text_read(&mut self, answer: &Value, cx: &mut Context<Self>) {
        let Some(shown) = &mut self.shown else {
            return;
        };
        let document = Document::of(&answer["document"]);
        // How many writes of the user's it reads with: a last copy's alone says it.
        let copy = answer["document"]["waiting"].as_u64();
        if let Some(document) = &document {
            shown.title = document.title.clone().into();
        }
        // What the user writes stays: it is merged with this one as it is saved, then read.
        if let Some((known, text)) = corrections::pending(&shown.id, cx) {
            shown.late = true;
            if shown.written.is_none() {
                self.write_in(&text, &known, cx);
                self.say(SAVING, cx);
            }
            return;
        }
        let version = document.map(|document| document.version);
        let made = |version: &Option<Version>| version.as_ref().map(|v| (v.number, v.at));
        // A copy its machine went off before it was brought up to date: what is read is newer.
        if copy.is_some() && shown.written.is_some() && made(&version) < made(&shown.of) {
            return;
        }
        // What the agent just wrote is marked a moment, never what the user reads first, nor what
        // of theirs waits.
        let by_agent = version.as_ref().is_some_and(|version| version.by_agent)
            && copy.is_none_or(|waiting| waiting == 0 && version != shown.of);
        let text = answer["text"].as_str().unwrap_or_default();
        // A letter is being composed: the field takes no other text until it is written or given
        // up, and this one is read again then.
        shown.late = (shown.written.as_mut()).is_some_and(|w| !w.read(text, by_agent, cx));
        if shown.late {
            return;
        }
        shown.of = version;
        shown.choices = Choice::all(&answer["choices"]);
        let of = shown.of.as_ref().map(|of| (of.number, of.at));
        match &mut shown.written {
            Some(_) => {}
            None => self.write_in(text, text, cx),
        }
        self.titled();
        self.show_choices(cx);
        self.seek(cx);
        // One handed while this one was on its way: the list has it, and says it once.
        let listed = self.list.read(cx).documents().iter();
        let mut listed = listed.filter(|listed| Some(&listed.id) == self.open.as_ref());
        let newer = listed.any(|listed| Some((listed.version.number, listed.version.at)) > of);
        if newer && copy.is_none() {
            self.read_again(cx);
        }
    }

    /// Whether the text's own title is out of sight, and the title being read.
    fn place(&self, cx: &App) -> (bool, Option<usize>) {
        let shown = self.shown.as_ref();
        shown.map_or((false, None), |shown| {
            (title_is_away(shown, cx), being_read(shown, cx))
        })
    }

    /// Puts the field on `text`, a correction of `known` when it is another one.
    fn write_in(&mut self, text: &str, known: &str, cx: &mut Context<Self>) {
        let field = cx.new(|cx| Written::field_on(text, cx));
        cx.subscribe(&field, |page, _, event, cx| match event {
            MarkdownFieldEvent::Changed => page.corrected(cx),
            // Drawn again when another title is read, not at each line it scrolls.
            MarkdownFieldEvent::Scrolled => {
                if page.place(cx) != page.drawn_at {
                    cx.notify();
                }
            }
        })
        .detach();
        cx.observe(&field, |page, _, cx| {
            let left = |shown: &Shown| shown.late && corrections::pending(&shown.id, cx).is_none();
            if page.shown.as_ref().is_some_and(left) {
                page.read_again(cx);
            }
        })
        .detach();
        let written = Written::new(field, known, cx);
        if let Some(shown) = &mut self.shown {
            shown.written = Some(written);
        }
        // Once this page is no longer being updated: it reads its field.
        let page = cx.entity();
        cx.defer(move |cx| {
            let ask = (page.read(cx).field().is_some()).then(|| cx.new(|cx| Ask::new(&page, cx)));
            page.update(cx, |page, cx| {
                if let Some(shown) = &mut page.shown {
                    shown.ask = ask;
                    cx.notify();
                }
            });
        });
        self.titled();
    }

    /// The titles of the text as it is written now.
    fn titled(&mut self) {
        if let Some(shown) = &mut self.shown
            && let Some(written) = &shown.written
        {
            let titles = written.titles();
            let kept = shown
                .titles
                .iter()
                .map(|(at, level, words)| (*at, *level, words.as_ref()));
            // Those that are the same draw nothing again.
            if !titles.eq(kept) {
                let titles = written.titles();
                shown.titles = titles
                    .map(|(at, level, words)| (at, level, words.to_owned().into()))
                    .collect();
            }
        }
    }

    /// The agent's last version is read, which the line in the margin is told from; with the last
    /// version the agent's own, nothing is corrected since.
    fn ask_handed(&mut self) {
        let Some(shown) = &self.shown else {
            return;
        };
        let mut kept = shown.versions.iter().rev();
        let (last, handed) = (kept.next(), kept.find(|version| version.by_agent));
        if let (Some(last), Some(handed)) = (last, handed)
            && !last.by_agent
        {
            let params = json!({"version": handed.number});
            self.ask("document.show", &shown.id, params, Asked::Handed);
        }
    }

    /// The user corrected the text: it saves once they pause (`corrections.rs`).
    fn corrected(&mut self, cx: &mut Context<Self>) {
        let Some(shown) = &mut self.shown else {
            return;
        };
        let Some(written) = &mut shown.written else {
            return;
        };
        written.corrected(shown.of.as_ref().is_some_and(|of| of.by_agent), cx);
        let (text, known) = (written.text(cx), written.known.clone());
        let saves = self
            .correction()
            .is_some_and(|of| corrections::wrote(&of, &known, text, cx));
        self.titled();
        self.say(if saves { SAVING } else { "" }, cx);
    }

    /// The document shown, for what the user corrects of it.
    fn correction(&self) -> Option<corrections::Of> {
        let shown = self.shown.as_ref()?;
        Some(corrections::Of {
            document: shown.id.clone(),
            title: shown.title.to_string(),
            asks: self.asks.clone(),
            machine: self.machine.clone(),
        })
    }

    /// What became of the correction of `document` that was sent.
    pub(crate) fn saved(&mut self, document: &str, said: &Kept, cx: &mut Context<Self>) {
        let Some(shown) = self.shown.as_mut().filter(|shown| shown.id == document) else {
            return;
        };
        let Some(written) = &mut shown.written else {
            return;
        };
        match said {
            Kept::NotSaved { again: true } => self.say(NOT_SAVED, cx),
            Kept::NotSaved { again: false } => self.say("Not saved", cx),
            Kept::Gone => self.say("", cx),
            Kept::Saved { text, waits, more } => {
                written.known = text.clone();
                if *waits {
                    self.kept_here(cx);
                }
                match (*more, self.waits()) {
                    (true, _) => return,
                    // Its machine has yet to take what was written before, and this after it.
                    (false, true) => {}
                    (false, false) => self.say(SAVED, cx),
                }
                self.read_again(cx);
            }
            Kept::Chosen { waits, more } => {
                if *waits {
                    self.kept_here(cx);
                }
                if !*more {
                    self.read_again(cx);
                }
            }
        }
    }

    /// The word of the header; `Saved` goes by itself.
    fn say(&mut self, said: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.status = said.into();
        self._quiet = (self.status == SAVED).then(|| {
            cx.spawn(async move |page, cx| {
                cx.background_executor().timer(QUIET).await;
                page.update(cx, |page, cx| page.say("", cx)).ok();
            })
        });
        cx.notify();
    }

    /// The passages both wrote, each under the user's words.
    fn show_choices(&mut self, cx: &mut Context<Self>) {
        let me = cx.entity().downgrade();
        let agent = match &self.bot {
            Some(bot) => (SharedString::from(bot.name.clone()), "Take the bot's"),
            None => ("The agent".into(), "Take the agent's"),
        };
        if let Some(shown) = &mut self.shown
            && let Some(written) = &mut shown.written
        {
            written.show_choices(&shown.choices, agent, me, cx);
        }
    }

    /// Keeps the user's words of a passage both wrote, or takes the others.
    pub fn choose(&mut self, choice: u64, take: bool, cx: &mut Context<Self>) {
        let (Some(of), Some(shown)) = (self.correction(), &mut self.shown) else {
            return;
        };
        // Pressed again as its card goes: the first counts.
        if !shown.choices.iter().any(|other| other.id == choice) {
            return;
        }
        let Some(written) = &shown.written else {
            return;
        };
        let known = written.known.clone();
        shown.choices.retain(|other| other.id != choice);
        self.show_choices(cx);
        corrections::choose(&of, &known, choice, take, cx);
        cx.notify();
    }

    /// What the document was opened on, once its versions are read.
    fn show_wanted(&mut self, cx: &mut Context<Self>) {
        let Some(shown) = &mut self.shown else {
            return;
        };
        if self.away.is_some() {
            if std::mem::replace(&mut shown.wanted, Showing::Text) != Showing::Text {
                self.say_only_there(cx);
            }
            return;
        }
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
        if self.away.is_some() {
            return self.say_only_there(cx);
        }
        self.compares += 1;
        let params = match from {
            Some(from) => json!({"from": from, "to": to}),
            None => json!({"to": to}),
        };
        self.ask("document.compare", &id, params, Asked::Changes);
        cx.notify();
    }

    fn compare_read(
        &mut self,
        text: &str,
        from: Option<u64>,
        to: u64,
        changes: &Value,
        cx: &mut Context<Self>,
    ) {
        let asked = self.compares;
        let Some(shown) = &mut self.shown else {
            return;
        };
        let said = |value: &Value| value.as_str().map(str::to_owned);
        let changes: Vec<Change> = changes
            .as_array()
            .into_iter()
            .flatten()
            // With none before it, it is as it was: nothing of it is a change.
            .filter(|_| from.is_some())
            .map(|change| Change {
                at: change["at"].as_u64().unwrap_or_default() as usize,
                passages: change["passages"].as_u64().unwrap_or(1) as usize,
                before: said(&change["before"]),
                after: said(&change["after"]),
            })
            .collect();
        let text = text.to_owned();
        let reading = cx.background_spawn(async move { reading::compared(&text, &changes) });
        shown._comparing = Some(cx.spawn(async move |this, cx| {
            let passages = reading.await;
            this.update(cx, |this, cx| {
                if this.compares == asked {
                    this.passages_read(passages, (from, to), cx);
                }
            })
            .ok();
        }));
    }

    fn passages_read(&mut self, passages: Vec<Compared>, pair: Pair, cx: &mut Context<Self>) {
        let Some(shown) = &mut self.shown else {
            return;
        };
        let drawn = passages.into_iter().map(|passage| match passage.body {
            Body::Cells(cells) => Drawn::Row {
                cells,
                head: passage.kind == Kind::Head,
                moved: passage.moved,
            },
            _ => Drawn::Passage {
                passage,
                view: None,
            },
        });
        shown.drawn = drawn.collect();
        shown.list.reset(shown.drawn.len());
        shown.compared = Some(pair);
        shown.bar = pair;
        shown.before_it = pair.0.or(shown.before_it);
        shown.swaps += 1;
        cx.notify();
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
        shown.swaps += 1;
        if let Some(written) = &shown.written {
            written.field().update(cx, |field, cx| field.to_start(cx));
        }
        cx.notify();
    }

    /// A version was clicked: what it changed; the one compared, back to the text.
    pub(crate) fn show_version(&mut self, number: u64, cx: &mut Context<Self>) {
        self.leave_side(cx);
        let Some(shown) = &self.shown else {
            return;
        };
        if shown.compared.is_some_and(|(_, to)| to == number) {
            return self.to_text(cx);
        }
        // The first kept has none before it: it is shown as it was.
        self.compare(shown.before(number), number, cx);
    }

    fn restore(&mut self, number: u64) {
        // On its way out, the button is of the last one, which is what it says.
        if self
            .shown
            .as_ref()
            .is_none_or(|shown| shown.last() == number)
        {
            return;
        }
        if let Some(id) = &self.open {
            self.ask(
                "document.restore",
                id,
                json!({"version": number}),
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

    /// Brings the title `at` under the top of the text.
    pub(crate) fn go_to(&mut self, at: usize, cx: &mut Context<Self>) {
        self.leave_side(cx);
        self.to_text(cx);
        if let Some(field) = self.field().cloned() {
            field.update(cx, |field, cx| field.go_to(at, cx));
        }
        cx.notify();
    }

    /// Whom the versions that are not the user's are of.
    fn agent(&self) -> SharedString {
        match &self.bot {
            Some(bot) => bot.name.clone().into(),
            None => "The agent".into(),
        }
    }

    /// Tells the side what it says, when that is no longer what it said.
    fn tell_side(&self, cx: &mut Context<Self>) {
        let Some(shown) = &self.shown else {
            return;
        };
        let said = Said {
            document: shown.id.clone(),
            titles: shown.titles.clone(),
            reading: being_read(shown, cx),
            versions: match self.away {
                Some(_) => Arc::default(),
                None => shown.versions.clone(),
            },
            away: self.away.as_ref().and_then(|_| self.only_there()),
            chosen: shown.compared.map(|(_, to)| to),
            agent: self.agent(),
        };
        if !self.outline.read(cx).said().is(&said) {
            let side = self.outline.clone();
            // Once this frame is drawn: where the titles are is known from the one before.
            cx.defer(move |cx| side.update(cx, |side, cx| side.says(said, cx)));
        }
    }

    fn header(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let me = cx.entity().downgrade();
        let shown = self.shown.as_ref();
        // Its title comes once the text's own is scrolled away.
        let away = shown.is_some_and(|shown| title_is_away(shown, cx));
        let title = shown.map(|shown| shown.title.clone()).unwrap_or_default();
        let named = fade("document-title-shown", away, PANEL, window, cx);
        let heard = fade("document-heard", self.heard, PANEL, window, cx);
        // A last copy has no version but its own.
        let of = shown.and_then(|shown| shown.of.as_ref());
        let last = shown
            .map_or(0, Shown::last)
            .max(of.map_or(0, |of| of.number));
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
                    .text_color(p.text)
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
        // A narrow document has no room for it, a comparison nothing to save.
        let said_now = match width < STATUS_ROOM || self.compared().is_some() {
            true => SharedString::default(),
            false => self.status.clone(),
        };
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
            .text_color(p.faint)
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
                    .text_color(p.text)
                    .semibold()
                    .when(away, |d| d.reads(title.clone()))
                    .child(title.clone()),
                title,
                window,
                cx,
            ))
            .child(changing("document-status-shown", said_now, |said| {
                div()
                    .id(STATUS)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_size(px(12.5))
                    .reads(said.clone())
                    .child(said)
                    .test_support()
                    .into_any_element()
            }))
            .child(div().flex_1())
            .child(self.share.clone())
            .child(toggle)
            .children(close)
            .into_any_element()
    }

    /// How many passages both wrote are still to choose.
    fn left(&self) -> usize {
        self.shown.as_ref().map_or(0, |shown| shown.choices.len())
    }

    /// What is left to choose, said over the text, and Show.
    fn choices_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let who = match &self.bot {
            Some(bot) => bot.name.clone(),
            None => "the agent".to_owned(),
        };
        // The last ones said, while it folds away.
        let passages = match self.left() {
            0 | 1 => "1 passage".to_owned(),
            left => format!("{left} passages"),
        };
        let said = SharedString::from(format!(
            "You and {who} both changed {passages}. Your words are kept."
        ));
        let me = cx.entity().downgrade();
        div()
            .flex()
            .items_center()
            .gap(space::SM)
            .pl(space::XL)
            .pr(space::LG)
            .py(space::SM)
            .border_b_1()
            .border_color(p.line)
            .bg(p.wait_bg)
            .text_size(px(13.))
            .child(div().flex_none().size(px(8.)).rounded_full().bg(p.wait))
            .child(
                div()
                    .id(CHOICES)
                    .flex_1()
                    .min_w_0()
                    .reads(said.clone())
                    .child(said)
                    .test_support(),
            )
            .child(
                Button::secondary("document-choices-show", "Show").on_click(move |_, _, cx| {
                    me.update(cx, |page, cx| page.show_first_choice(cx)).ok();
                }),
            )
            .into_any_element()
    }

    /// The line over a last copy: why its machine does not give the text, and when this was written.
    fn copy_line(&self, cx: &App) -> impl IntoElement + use<> {
        let p = palette(cx);
        let shown = self.shown.as_ref().filter(|shown| shown.written.is_some());
        let of = shown.and_then(|shown| shown.of.as_ref());
        let line = self.away.as_ref().zip(of).map(|(why, of)| {
            let from = crate::message_times::said(of.at, crate::shell::now_ms());
            SharedString::from(last_copy::line(why, &from))
        });
        presence_of("document-copy-shown", line, move |line| {
            div()
                .id(COPY)
                .pl(space::XL)
                .pr(space::LG)
                .py(space::SM)
                .border_b_1()
                .border_color(p.line)
                .text_size(px(13.))
                .text_color(p.mute)
                .reads(line.clone())
                .child(line)
                .test_support()
                .into_any_element()
        })
    }

    fn show_first_choice(&mut self, cx: &mut Context<Self>) {
        let first = self.shown.as_ref().and_then(|shown| {
            let written = shown.written.as_ref()?;
            written.place_of(shown.choices.first()?)
        });
        if let Some(at) = first {
            self.go_to(at, cx);
        }
    }

    /// The two versions compared, each chosen among those kept, Restore and the way back.
    fn bar(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let Some(shown) = &self.shown else {
            return div().into_any_element();
        };
        let (from, to) = shown.bar;
        let agent = self.agent();
        let now = crate::shell::now_ms();
        // The first version kept stands alone: what it is compared to goes with its label.
        let two = fade("document-compare-two", from.is_some(), PANEL, window, cx);
        let page = cx.entity().downgrade();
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
                    author(version, &agent),
                    ago(now, version.at)
                ))
            });
            let mut options: Vec<SelectOption> = options.collect();
            let mut numbers: Vec<u64> = among.iter().map(|version| version.number).collect();
            let mut at = numbers.iter().position(|number| Some(*number) == chosen);
            if let (None, Some(chosen)) = (at, chosen) {
                // No longer kept since it was read: still what is compared.
                let place = numbers.partition_point(|number| *number > chosen);
                numbers.insert(place, chosen);
                let name = format!("Version {chosen}");
                options.insert(place, SelectOption::new(chosen.to_string(), name));
                at = Some(place);
            }
            let me = page.clone();
            Select::new(id, options, at.unwrap_or_default())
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
        let first = from.or(shown.before_it);
        let since = (two > 0. && first.is_some()).then(|| {
            div()
                .flex()
                .items_center()
                .gap(space::SM)
                .max_w(px(280. * two))
                .overflow_hidden()
                .opacity(two)
                .child("From")
                .child(choice(FROM, first, befores, |number, (_, to)| {
                    (Some(number), to)
                }))
                .child("to")
        });
        let restore = (to != shown.last()).then(|| format!("Restore version {to}").into());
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
            .children(since)
            // In a line of its own, on the middle of the bar's: a select alone goes to its top.
            .child(
                div()
                    .flex_none()
                    .child(choice(TO, Some(to), afters, |number, (from, _)| {
                        (from, number)
                    })),
            )
            .child(div().flex_1())
            .child(div().flex_none().child(presence_of(
                "document-restore-shown",
                restore,
                move |said| {
                    Button::quiet(RESTORE, said)
                        .on_click(move |_, _, cx| {
                            restores.update(cx, |page, _| page.restore(to)).ok();
                        })
                        .into_any_element()
                },
            )))
            .child(
                Button::secondary(TO_TEXT, "Back to the text").on_click(move |_, _, cx| {
                    backs.update(cx, |page, cx| page.to_text(cx)).ok();
                }),
            )
            .test_support()
            .into_any_element()
    }

    /// A passage of a comparison, as the list draws it.
    fn item(&mut self, at: usize, cx: &mut Context<Self>) -> AnyElement {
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
        let content = match drawn {
            Drawn::Passage { passage, view } => {
                let level = passage.level as f32;
                let (done, was) = (passage.done, passage.was_done);
                let content = match &passage.body {
                    Body::Same(mark, text) => {
                        let same = view
                            .get_or_insert_with(|| MarkdownPiece::article(text, scope, cx))
                            .clone();
                        match passage.kind {
                            Kind::Item => item_line(item_mark(numbered(mark), done, cx), same),
                            _ => same.into_any_element(),
                        }
                    }
                    Body::Words(mark, runs) => {
                        let words = changed_words(passage, runs, cx);
                        match (passage.kind, was) {
                            (Kind::Item, Some(_)) => item_line(box_changed(was, done, cx), words),
                            (Kind::Item, None) => {
                                item_line(item_mark(numbered(mark), done, cx), words)
                            }
                            _ => words,
                        }
                    }
                    Body::Cells(_) => div().into_any_element(),
                };
                let content = div()
                    .when(passage.kind != Kind::Heading, |d| d.ml(px(UNDER * level)))
                    .when(passage.moved, |d| d.child(moved_here(cx)))
                    .child(content);
                content.into_any_element()
            }
            Drawn::Row { cells, head, moved } => table_row(cells, *head, *moved, cx),
        };
        div()
            .w_full()
            .flex()
            .justify_center()
            .pt(above)
            .when(at + 1 == count, |d| d.pb(space::XXXL))
            .child(
                div()
                    .w_full()
                    .max_w(px(COLUMN))
                    .px(space::XXL)
                    .child(div().id(block_id(at)).child(content).test_support()),
            )
            .into_any_element()
    }
}

/// The text's own title is scrolled out of sight.
fn title_is_away(shown: &Shown, cx: &App) -> bool {
    let Some(field) = shown.written.as_ref().map(|written| written.field()) else {
        return false;
    };
    let field = field.read(cx);
    if shown.compared.is_some() {
        return shown.list.logical_scroll_top().item_ix > 0;
    }
    let title = shown.titles.iter().find(|(_, level, _)| *level == 1);
    let at = title.map_or(0, |(at, ..)| *at);
    match field.top_of(at) {
        // The room over it, and its line.
        Some(top) => top < px(-60.),
        None => field.first_in_sight() > at,
    }
}

/// The passage of the title being read: the last one over what is in sight.
fn being_read(shown: &Shown, cx: &App) -> Option<usize> {
    if shown.compared.is_some() {
        return None;
    }
    let field = shown.written.as_ref()?.field().read(cx);
    let first = field.first_in_sight();
    let under = shown.titles.iter().filter(|(_, level, _)| *level > 1);
    under
        .filter(|(at, ..)| match field.top_of(*at) {
            Some(top) => top < px(READING),
            None => *at < first,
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
    /// A row under the head of a table, or under another row.
    Row,
    Text,
}

fn form(drawn: &Drawn) -> Form {
    match drawn {
        Drawn::Passage { passage, .. } => match passage.kind {
            Kind::Heading => Form::Title(passage.level),
            Kind::Item => Form::Item,
            _ => Form::Text,
        },
        Drawn::Row { head: true, .. } => Form::Table,
        Drawn::Row { head: false, .. } => Form::Row,
    }
}

/// The room over a block: the larger of what the one before leaves under it and what it takes.
fn gap(before: Option<Form>, this: Form) -> Pixels {
    let Some(before) = before else {
        return space::XXL;
    };
    if this == Form::Row && matches!(before, Form::Table | Form::Row) {
        return px(0.);
    }
    let under = match before {
        Form::Title(1) => space::MD,
        Form::Title(2) => space::SM,
        Form::Title(_) => space::XS,
        // As far apart as the prototype's, between two steps of the scale.
        Form::Item if this == Form::Item => return px(6.),
        Form::Item | Form::Text => space::MD,
        Form::Table | Form::Row => space::LG,
    };
    let over = match this {
        Form::Title(1 | 2) => space::XXL,
        Form::Title(_) => space::XL,
        Form::Table | Form::Row => space::SM,
        Form::Item | Form::Text => space::XS,
    };
    under.max(over)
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
                .min_w(px(UNDER))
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

/// Said over a passage that is the same as before, at another place.
fn moved_here(cx: &App) -> Div {
    div()
        .text_size(px(12.))
        .text_color(palette(cx).faint)
        .child("Moved")
}

/// The box of an item that was done or no longer is: the one it had, then the one it has, in the
/// colours of what goes and of what comes.
fn box_changed(was: Option<bool>, done: Option<bool>, cx: &App) -> AnyElement {
    let p = palette(cx);
    let one = |done: Option<bool>, fill| {
        let one = div().rounded(px(3.)).bg(fill);
        one.child(item_mark(None, done, cx))
    };
    div()
        .flex()
        .items_center()
        .gap(space::XS)
        .child(one(was, p.del))
        .child(one(done, p.add))
        .into_any_element()
}

fn changed_words(passage: &Compared, runs: &[Run], cx: &App) -> AnyElement {
    let p = palette(cx);
    let words = marked(runs, cx);
    let line = |d: Div| d.text_size(px(15.)).line_height(relative(1.65));
    match passage.kind {
        Kind::Heading => {
            let (size, height) = title_size(passage.level.min(6) as u8);
            div()
                .text_size(px(size))
                .line_height(relative(height))
                .font_weight(FontWeight::SEMIBOLD)
                .child(words)
                .into_any_element()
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

/// A row of a table of a comparison, its first column at the left and the others at the right.
fn table_row(cells: &[Vec<Run>], head: bool, moved: bool, cx: &App) -> AnyElement {
    let p = palette(cx);
    div()
        .w_full()
        .flex()
        .border_b_1()
        .border_color(p.line)
        .text_size(px(14.))
        .when(head, |d| d.text_size(px(12.5)).text_color(p.faint))
        .children(cells.iter().enumerate().map(|(column, cell)| {
            div()
                .flex_1()
                .min_w_0()
                .py(space::SM)
                .pr(space::MD)
                // Not by the text's own alignment, which leaves its marks at the left.
                .flex()
                .when(column > 0, |d| d.justify_end())
                .when(moved && column == 0, |d| d.flex_col().child(moved_here(cx)))
                .child(marked(cell, cx))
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
        self.drawn_at = self.place(cx);
        self.tell_side(cx);
        let header = self.header(window, cx);
        let comparing = self.compared().is_some();
        let bar = presence("document-compare-shown", comparing, self.bar(window, cx));
        let me = cx.entity().downgrade();
        // Escape goes back to the text, once the side that covers it is closed.
        if comparing && self.open.is_some() {
            let me = me.clone();
            open_overlay(
                BAR.into(),
                move |_, cx| {
                    me.update(cx, |page, cx| page.to_text(cx)).ok();
                },
                window,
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
                window,
                cx,
            );
        }
        let (body, swaps, read) = match &self.shown {
            Some(shown) => {
                let body = match (&shown.compared, &shown.written) {
                    (Some(_), _) => list(
                        shown.list.clone(),
                        cx.processor(|this, at, _, cx| this.item(at, cx)),
                    )
                    .size_full()
                    .into_any_element(),
                    (None, Some(written)) => written.field().clone().into_any_element(),
                    (None, None) => div().into_any_element(),
                };
                (Some(body), shown.swaps, shown.written.is_some())
            }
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
                crate::text_scope::press(scope, window, cx)
            })
            .child(
                div()
                    .size_full()
                    .relative()
                    .top(px(RISE * (1. - swapped)))
                    .opacity(swapped * (1. - pending))
                    .children(body),
            )
            .children(self.shown.as_ref().and_then(|shown| shown.ask.clone()))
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
                .child(self.outline.clone())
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
            .child(self.copy_line(cx))
            .child(presence(
                "document-choices-shown",
                self.left() > 0 && !comparing,
                self.choices_bar(cx),
            ))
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

//! A shell block of an agent's message, which the user runs where they read it (#2445,
//! `docs/design.md` §10): Copy, then **Run** at its right, whose tooltip says where it runs or why
//! it does not; a click starts it, and its foot unfolds under the code with the command under way,
//! its time and its output, then how it ended. While it runs, Run is Stop and the commands not
//! started are dimmed.
//!
//! The reply is cut so that each such block is a Markdown piece of its own ([`cut`]), drawn by the
//! text view as any block is, on the ground its foot shares. The daemon keeps the block's name with
//! the run ([`RunBlock::key`]): a block drawn anew, by another window too, finds its last run.

use std::borrow::Cow;
use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use flottille_core::ansi;
use flottille_core::user_line::{self, Block, Step};
use gpui_design_system::color::mix;
use gpui_design_system::motion::{HOVER, PANEL};
use gpui_design_system::{
    Button, Icon, Palette, ScrollArea, Toast, changing, fade, hoverable, icon, presence, space,
    toast,
};
use gpui_kit::base::text::CodeBlock;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, FocusHandle, HighlightStyle,
    Hsla, InteractiveElement, IntoElement, ParentElement, Pixels, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, StyledText, TestSupportExt as _, Transformation,
    WeakEntity, Window, canvas, div, px, radians,
};

use crate::a11y::Told as _;
use crate::clock;
use crate::conversation::Ending;
use crate::design::{Scale as _, radius};
use crate::highlight::Highlighter;
use crate::run_line::{LineRead, NotStarted, is_shell};
use crate::runs::{CommandRow, ink, mark_of};
use crate::session::{COPIED, MarkdownPiece, SessionPage, seconds};
use crate::shell::now_ms;
use crate::state::{AgentState, StateIcon, Status};
use crate::stream_markdown::{Fences, Read};

/// How much of its ink a command that did not start keeps.
const DIMMED: f32 = 0.42;
/// The tallest the output is under the block; a longer one scrolls in it.
const OUTPUT: Pixels = px(190.);
/// How long after it was last drawn a block that runs is still taken to be in sight: it is drawn
/// again for its time, ten times a second, three when the window is not in front.
const IN_SIGHT: Duration = Duration::from_secs(1);
/// How long Stop, or Run again, does nothing once the block started or ended: the second click of
/// a double one is not for it.
const HELD: Duration = Duration::from_millis(600);

/// A part of a reply: one of its shell blocks, or what is between two of them.
#[derive(Debug, PartialEq)]
pub struct Cut<'a> {
    pub text: Cow<'a, str>,
    /// Where it starts in the reply.
    pub at: usize,
    /// How many lists deep it is: the part is written as if it were outside them.
    pub depth: usize,
    /// It is a shell block, its fence closed or still open.
    pub block: Option<ShellBlock>,
}

/// A shell block of a reply, as Markdown reads it.
#[derive(Clone, Debug, PartialEq)]
pub struct ShellBlock {
    /// Its number among those of the reply.
    pub nth: usize,
    /// The shell it is marked with.
    pub language: String,
    pub code: String,
}

/// The first bytes of a line that are its indentation, up to `most` columns, and how many columns
/// they are: a tab goes to the next fourth one, as in Markdown.
fn indentation(line: &str, most: usize) -> (usize, usize) {
    let (mut bytes, mut columns) = (0, 0);
    for c in line.chars().take_while(|c| matches!(c, ' ' | '\t')) {
        if columns >= most {
            break;
        }
        columns += match c {
            '\t' => 4 - columns % 4,
            _ => 1,
        };
        bytes += 1;
    }
    (bytes, columns)
}

/// The text, `columns` of its lines' indentation taken off.
fn dedented(text: &str, columns: usize) -> Cow<'_, str> {
    if columns == 0 {
        return text.into();
    }
    // A tab that covers more goes whole, as the Markdown parser takes it off.
    let line = |line: &str| line[indentation(line, columns).0..].to_owned();
    text.split_inclusive('\n')
        .map(line)
        .collect::<String>()
        .into()
}

/// Cuts a reply where its shell blocks start and end, one in a list too: the item goes on in the
/// next part. One in a quote, or on the line of its item's marker, stays where it is, with Copy
/// alone.
pub fn cut(text: &str) -> Vec<Cut<'_>> {
    let mut cuts: Vec<Cut> = Vec::new();
    let mut fences = Fences::default();
    // Where the text of each list item the line is in starts, the outermost first.
    let mut items: Vec<usize> = Vec::new();
    let (mut start, mut at, mut blocks) = (0, 0, 0);
    // The indentation of the part being read, known at its first line with something on it.
    let mut columns = Some(0);
    let mut in_block = false;
    let depth = |items: &[usize], columns: usize| items.iter().filter(|c| **c <= columns).count();
    let mut inside = 0;
    for line in text.split_inclusive('\n') {
        let next = at + line.len();
        let trimmed = line.trim();
        let (_, column) = indentation(line, usize::MAX);
        let was_open = fences.open();
        if !was_open && !trimmed.is_empty() {
            while items.last().is_some_and(|item| *item > column) {
                items.pop();
            }
            // The item the part was in ended.
            if columns.is_some_and(|columns| column < columns) {
                push(
                    &mut cuts,
                    &text[start..at],
                    (start, columns.unwrap_or(0), inside),
                    None,
                );
                (start, columns) = (at, None);
            }
            if columns.is_none() {
                let own = items.last().copied().unwrap_or(0);
                (columns, inside) = (Some(own), depth(&items, own));
            }
            if let Some(marker) = marker(trimmed) {
                items.push(column + marker);
            }
        }
        let read = fences.read(line);
        let info = trimmed.trim_start_matches(['`', '~']);
        let opens = !was_open && fences.open() && info.len() < trimmed.len() && is_shell(info);
        if opens {
            push(
                &mut cuts,
                &text[start..at],
                (start, columns.unwrap_or(0), inside),
                None,
            );
            inside = depth(&items, column);
            (start, columns, in_block) = (at, Some(column), true);
        } else if in_block && (matches!(read, Read::Closes) || !fences.open()) {
            // Closed by its marks, or by the end of its item, whose line is not its own.
            let end = match read {
                Read::Closes => next,
                _ => at,
            };
            let part = &text[start..end];
            push(
                &mut cuts,
                part,
                (start, columns.unwrap_or(0), inside),
                Some(blocks),
            );
            blocks += 1;
            (start, columns, in_block) = (end, None, false);
            if end == at {
                let own = items.last().copied().unwrap_or(0);
                (columns, inside) = (Some(own), depth(&items, own));
            }
        }
        at = next;
    }
    let block = in_block.then_some(blocks);
    push(
        &mut cuts,
        &text[start..],
        (start, columns.unwrap_or(0), inside),
        block,
    );
    if cuts.is_empty() {
        cuts.push(Cut {
            text: text.into(),
            at: 0,
            depth: 0,
            block: None,
        });
    }
    cuts
}

fn push<'a>(
    cuts: &mut Vec<Cut<'a>>,
    text: &'a str,
    (at, columns, depth): (usize, usize, usize),
    block: Option<usize>,
) {
    if text.trim().is_empty() {
        return;
    }
    let text = dedented(text, columns);
    let block = block.and_then(|nth| shell_block(nth, &text));
    cuts.push(Cut {
        text,
        at,
        depth,
        block,
    });
}

/// The shell block a part of a reply is, read by the parser of the text view that draws it: what
/// runs is what is drawn. None when it reads anything else there, which then has Copy alone.
fn shell_block(nth: usize, text: &str) -> Option<ShellBlock> {
    let read = markdown::to_mdast(text, &markdown::ParseOptions::gfm()).ok()?;
    match read.children()?.as_slice() {
        [markdown::mdast::Node::Code(code)] => {
            let language = code.lang.clone().filter(|lang| is_shell(lang))?;
            Some(ShellBlock {
                nth,
                language,
                code: code.value.clone(),
            })
        }
        _ => None,
    }
}

/// How far after a list item's marker its text starts.
fn marker(trimmed: &str) -> Option<usize> {
    let digits = trimmed.len()
        - trimmed
            .trim_start_matches(|c: char| c.is_ascii_digit())
            .len();
    let after = &trimmed[digits..];
    let marks = match digits {
        0 => ["- ", "* ", "+ "]
            .iter()
            .any(|mark| after.starts_with(mark)),
        _ => after.starts_with(". ") || after.starts_with(") "),
    };
    let blank = after.get(1..)?;
    let blank = blank.len() - blank.trim_start_matches(' ').len();
    marks.then_some(digits + 1 + blank)
}

/// What the page asks its machine for a block, and what tells the block from the others.
#[derive(Clone, Debug, PartialEq)]
pub struct Asked {
    /// The block's name, the same for whoever reads the conversation: the number of the event
    /// that made its message, and its place among the shell blocks of it.
    pub key: String,
    pub language: String,
    pub code: String,
}

/// How the foot says it: the words in the text's ink between those that are not.
#[derive(Clone, Debug, Default, PartialEq)]
struct Said {
    before: String,
    strong: String,
    after: String,
}

impl Said {
    fn whole(&self) -> String {
        format!("{}{}{}", self.before, self.strong, self.after)
    }
}

/// A shell block and its last run.
pub struct RunBlock {
    asked: Asked,
    /// Where each of its commands is in its text; none for one that needs a shell, or that is not
    /// read.
    commands: Vec<Range<usize>>,
    /// What its machine answered: nothing yet, or what it would run.
    read: Option<LineRead>,
    /// That machine, when it is another than this one.
    machine: Option<String>,
    /// `run.check` was asked and is not answered.
    asking: bool,
    /// Clicked, and its run is not known yet.
    starting: bool,
    /// The run its last click started, before the list says whose it is.
    run: Option<String>,
    /// Its last run.
    row: Option<CommandRow>,
    /// Why its last click started nothing.
    not_run: Option<String>,
    /// Its output shows.
    open: bool,
    /// The user folded or unfolded it: it does not unfold by itself any more.
    chosen: bool,
    scroll: ScrollHandle,
    spinner: Option<Entity<StateIcon>>,
    /// When it last started or ended: what a click does changed then ([`HELD`]).
    turned: Option<Instant>,
    /// When it was last drawn within the window.
    drawn: Rc<Cell<Option<Instant>>>,
    /// The highlighter of its dimmed commands, and what it was made from.
    dimmer: Option<(Highlighter, Vec<f32>, Highlighter)>,
}

impl RunBlock {
    pub fn new(seq: u64, block: ShellBlock) -> Self {
        let mut made = Self {
            asked: Asked {
                key: format!("{seq}:{}", block.nth),
                language: String::new(),
                code: String::new(),
            },
            commands: Vec::new(),
            read: None,
            machine: None,
            asking: false,
            starting: false,
            run: None,
            row: None,
            not_run: None,
            open: false,
            chosen: false,
            scroll: ScrollHandle::new(),
            spinner: None,
            turned: None,
            drawn: Rc::default(),
            dimmer: None,
        };
        made.set_block(block);
        made
    }

    /// The block's commands as its reply arrives. Whether they changed.
    pub fn set_block(&mut self, block: ShellBlock) -> bool {
        let ShellBlock { language, code, .. } = block;
        if (&self.asked.code, &self.asked.language) == (&code, &language) {
            return false;
        }
        self.asked.language = language;
        self.commands = match user_line::read(&code, "/") {
            Ok(Block::Steps(steps)) => steps
                .into_iter()
                .filter(|(_, step)| matches!(step, Step::Command(_)))
                .map(|(at, _)| at)
                .collect(),
            _ => Vec::new(),
        };
        self.asked.code = code;
        self.read = None;
        true
    }

    pub fn key(&self) -> &str {
        &self.asked.key
    }

    /// Its last run, as the window last read it.
    pub fn row(&self) -> Option<&CommandRow> {
        self.row.as_ref()
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// What the foot says, its time left out; none while it has no foot.
    pub fn said(&self) -> Option<String> {
        self.has_foot().then(|| self.saying().whole())
    }

    fn running(&self) -> bool {
        self.starting || self.row.as_ref().is_some_and(CommandRow::running)
    }

    /// Whether it started or ended so lately that a click was meant for what Run was before.
    fn held(&self, now: Instant) -> bool {
        (self.turned).is_some_and(|at| now.saturating_duration_since(at) < HELD)
    }

    /// What Run is: started and not known yet, or Stop.
    fn turn(&self) -> (bool, bool) {
        let runs = self.row.as_ref().is_some_and(CommandRow::running);
        (self.starting, runs)
    }

    fn has_foot(&self) -> bool {
        self.starting || self.not_run.is_some() || self.row.is_some()
    }

    /// Whether its machine is still to be asked what it would run.
    pub(crate) fn unread(&self) -> bool {
        self.read.is_none() && !self.asking
    }

    /// Whether the user sees it now.
    pub(crate) fn in_sight(&self, now: Instant) -> bool {
        self.drawn
            .get()
            .is_some_and(|at| now.saturating_duration_since(at) < IN_SIGHT)
    }

    /// What its machine answered to `run.check`.
    pub(crate) fn checked(&mut self, read: Result<LineRead, String>, cx: &mut App) {
        self.asking = false;
        let read = read.unwrap_or_else(|why| LineRead {
            refused: Some(why),
            ..LineRead::default()
        });
        let mut read = read.or_update(&self.asked.code);
        if let Some(last) = read.last.take()
            && self.row.is_none()
        {
            self.follow(last, cx);
        }
        self.read = Some(read);
    }

    /// What its machine answered to `run.start`.
    pub(crate) fn started(&mut self, started: Result<String, NotStarted>, now: Instant) {
        match started {
            Ok(run) => {
                self.starting = self.row.as_ref().is_none_or(|row| row.run != run);
                self.run = Some(run);
                self.turned = Some(now);
            }
            Err(why) => {
                self.starting = false;
                self.open = false;
                self.not_run = Some(match why {
                    // Read again, for Run to say where it runs now.
                    NotStarted::Changed => {
                        self.read = None;
                        crate::run_line::CHANGED.to_owned()
                    }
                    NotStarted::Refused(why) => why,
                });
            }
        }
    }

    /// The last of its runs among the `rows` of its conversation's agent, when it is not the one
    /// shown as it is.
    pub(crate) fn newer(&self, rows: &[CommandRow], agent: &str) -> Option<CommandRow> {
        let its = |row: &&CommandRow| {
            row.agent == agent
                && (row.block.as_deref() == Some(self.key())
                    || self.run.as_deref() == Some(row.run.as_str()))
        };
        let last = rows.iter().filter(its).max_by_key(|row| row.started_at)?;
        let shown = self.row.as_ref();
        let older = shown.is_some_and(|row| row.started_at > last.started_at);
        (!older && shown != Some(last)).then(|| last.clone())
    }

    /// `row` is its last run, or how it goes on.
    pub(crate) fn follow(&mut self, row: CommandRow, cx: &mut App) {
        let turn = self.turn();
        let was = self.row.replace(row);
        let row = self.row.as_ref().expect("just put there");
        let another = was.as_ref().is_none_or(|was| was.run != row.run);
        let ended_already = !another && was.is_some_and(|was| !was.running());
        // Started by a click on it, or seen running: not one found again.
        let watched = self.starting || self.run.as_deref() == Some(row.run.as_str()) || !another;
        if self.run.as_deref() == Some(row.run.as_str()) {
            self.starting = false;
        }
        if self.turn() != turn {
            self.turned = Some(cx.background_executor().now());
        }
        if another {
            self.not_run = None;
            self.chosen = false;
        }
        let wrote = !output(row).is_empty();
        if row.running() {
            // It unfolds as soon as it has something to show, at once when it says its commands.
            self.open |= !self.chosen && (wrote || self.commands.len() > 1);
        } else if !ended_already {
            // It keeps what it wrote in sight; found again, ended before, it is its line alone.
            self.open = wrote && (if self.chosen { self.open } else { watched });
        }
        match row.running() {
            true if self.spinner.is_none() => {
                let status = cx.new(|_| Status::new(AgentState::Running));
                self.spinner = Some(cx.new(|cx| StateIcon::new(status, cx)));
            }
            true => {}
            false => self.spinner = None,
        }
        // It follows its end, unless the user scrolled back in it.
        if self.scroll.max_offset().y + self.scroll.offset().y <= px(2.) {
            self.scroll.scroll_to_bottom();
        }
    }

    /// The command `nth`, as written, on one line.
    fn command(&self, nth: usize) -> String {
        let code = &self.asked.code;
        let whole = match self.commands.get(nth) {
            Some(at) => &code[at.clone()],
            None => {
                let mut lines = code.lines().map(str::trim);
                return match (lines.find(|line| !line.is_empty()), lines.next()) {
                    (Some(first), Some(_)) => format!("{first} …"),
                    (first, _) => first.unwrap_or_default().to_owned(),
                };
            }
        };
        match whole.split_once('\n') {
            Some((first, _)) => format!("{} …", first.trim_end_matches('\\').trim_end()),
            None => whole.to_owned(),
        }
    }

    /// The command under way, or the last that started.
    fn at(&self) -> usize {
        let begun = match (&self.row, self.starting) {
            (Some(row), false) => row.begun,
            _ => 1,
        };
        begun.clamp(1, self.commands.len().max(1)) - 1
    }

    fn saying(&self) -> Said {
        let strong = |strong: &str, after: String| Said {
            strong: strong.to_owned(),
            after,
            ..Said::default()
        };
        if let Some(why) = &self.not_run {
            return strong("Not run", format!(" · {why}"));
        }
        let (count, at) = (self.commands.len(), self.at());
        let row = self.row.as_ref().filter(|_| !self.starting);
        let how = match row.map_or(Ending::Running, CommandRow::ending) {
            Ending::Running => {
                return Said {
                    before: match count > 1 {
                        true => format!("{} of {count} · ", at + 1),
                        false => String::new(),
                    },
                    strong: self.command(at),
                    after: String::new(),
                };
            }
            Ending::Exited(0) => {
                return strong(
                    "Done",
                    match count > 1 {
                        true => format!(" · {count} commands"),
                        false => String::new(),
                    },
                );
            }
            Ending::Stopped(_) => return strong("Stopped", String::new()),
            Ending::Interrupted => return strong("Interrupted", String::new()),
            Ending::Exited(code) => format!("exit {code}"),
            Ending::Killed(signal) => format!("signal {signal}"),
        };
        strong("Failed", format!(" · {} · {how}", self.command(at)))
    }

    /// How dim each command is: those not started, while it runs and once it stopped before them.
    fn dims(&self, window: &mut Window, cx: &mut App) -> Vec<f32> {
        let from = match self.has_foot() && self.not_run.is_none() {
            true => self.at() + 1,
            false => usize::MAX,
        };
        (0..self.commands.len())
            .map(|nth| {
                let id = ElementId::Name(format!("run-block-dim-{}-{nth}", self.key()).into());
                fade(id, nth >= from, PANEL, window, cx)
            })
            .collect()
    }

    /// `base` with the commands that did not start dimmed: another one only when they change, for
    /// the view reads a block's colours again only from a new one.
    pub(crate) fn dimmed(
        &mut self,
        base: Highlighter,
        (ink, ground): (Hsla, Hsla),
        window: &mut Window,
        cx: &mut App,
    ) -> Highlighter {
        let dims = self.dims(window, cx);
        if dims.iter().all(|dim| *dim == 0.) {
            self.dimmer = None;
            return base;
        }
        if let Some((from, kept, dimmer)) = &self.dimmer
            && Arc::ptr_eq(from, &base)
            && *kept == dims
        {
            return dimmer.clone();
        }
        let ranges: Vec<_> = (self.commands.iter().cloned())
            .zip(dims.iter().copied())
            .collect();
        let from = base.clone();
        let dimmer: Highlighter = Arc::new(move |block: &CodeBlock| {
            dim(from(block), block.code().len(), &ranges, (ink, ground))
        });
        self.dimmer = Some((base, dims, dimmer.clone()));
        dimmer
    }
}

/// `styles` over a text of `length` bytes in `ink` on `ground`, each of `ranges` dimmed as far as it
/// says.
fn dim(
    styles: Vec<(Range<usize>, HighlightStyle)>,
    length: usize,
    ranges: &[(Range<usize>, f32)],
    (ink, ground): (Hsla, Hsla),
) -> Vec<(Range<usize>, HighlightStyle)> {
    let mut drawn: Vec<Option<HighlightStyle>> = vec![None; length];
    for (range, style) in styles {
        if let Some(at) = drawn.get_mut(range) {
            at.fill(Some(style));
        }
    }
    for (range, dim) in ranges {
        for style in drawn.get_mut(range.clone()).into_iter().flatten() {
            let style = style.get_or_insert_with(HighlightStyle::default);
            let from = style.color.unwrap_or(ink);
            // Mixed with what is under it: a text lays a colour that lets through over its own ink.
            style.color = Some(mix(from, ground, (1. - DIMMED) * dim));
        }
    }
    let mut runs: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
    for (at, style) in drawn.into_iter().enumerate() {
        let Some(style) = style else { continue };
        match runs.last_mut() {
            Some((range, last)) if range.end == at && *last == style => range.end = at + 1,
            _ => runs.push((at..at + 1, style)),
        }
    }
    runs
}

/// The lines it wrote, the blank ones at its end left out.
fn output(row: &CommandRow) -> &[String] {
    let last = row.tail.iter().rposition(|line| !line.trim().is_empty());
    &row.tail[..last.map_or(0, |last| last + 1)]
}

/// What the corner of a block needs to draw its two icons.
#[derive(Clone)]
pub(crate) struct Corner {
    /// What tells its elements from those of the reply's other blocks.
    at: usize,
    code: String,
    running: bool,
    /// Run does something: the reply ended, and the block was read and runs.
    enabled: bool,
    said: SharedString,
    /// It was refused: looked at again when the pointer comes.
    refused: bool,
    piece: WeakEntity<MarkdownPiece>,
}

impl RunBlock {
    pub(crate) fn corner(
        &self,
        at: usize,
        arriving: bool,
        piece: WeakEntity<MarkdownPiece>,
    ) -> Corner {
        let running = self.running();
        let read = self.read.as_ref();
        let refused = read.and_then(|read| read.refused.as_deref());
        let said = match (running, refused, read) {
            (true, ..) => "Stop".to_owned(),
            (_, Some(why), _) => broken(why),
            (_, None, Some(read)) => read.run_said(self.machine.as_deref(), self.row.is_some()),
            (_, None, None) => "Run".to_owned(),
        };
        Corner {
            at,
            code: self.asked.code.clone(),
            running,
            enabled: match running {
                true => !self.starting,
                false => !arriving && read.is_some_and(LineRead::runs),
            },
            said: said.into(),
            refused: refused.is_some() && !running,
            piece,
        }
    }
}

/// A sentence on lines a tooltip has room for.
fn broken(text: &str) -> String {
    const LINE: usize = 48;
    let mut lines = vec![String::new()];
    for word in text.split_whitespace() {
        let line = lines.last_mut().expect("there is one");
        if !line.is_empty() && line.chars().count() + word.chars().count() >= LINE {
            lines.push(word.to_owned());
        } else {
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
    }
    lines.join("\n")
}

/// A stop of the Tab key, kept by the element `id`.
fn stop(id: ElementId, window: &mut Window, cx: &mut App) -> FocusHandle {
    window
        .use_keyed_state(id, cx, |_, cx| cx.focus_handle().tab_stop(true))
        .read(cx)
        .clone()
}

/// The corner of a shell block: Copy, then Run, which is Stop while it runs.
pub(crate) fn corner(corner: Corner, window: &mut Window, cx: &mut App) -> AnyElement {
    let Corner {
        at,
        code,
        running,
        enabled,
        said,
        refused,
        piece,
    } = corner;
    let id = |part: &str| ElementId::Name(format!("{part}-{at}").into());
    let copies = stop(id("copy-code-focus"), window, cx);
    let runs = stop(id("run-code-focus"), window, cx).tab_stop(enabled);
    let (button, glyph) = match running {
        true => (id("run-code"), crate::glyphs::STOP),
        false => (id("run-code"), Icon::Play),
    };
    let clicked = piece.clone();
    let run = changing(
        id("run-code-icon"),
        if running { "stop" } else { "run" },
        move |_| {
            Button::icon(button, glyph, said)
                .disabled(!enabled)
                .track_focus(&runs)
                .on_click(move |click, _, cx| {
                    // One click of a sequence counts.
                    if click.click_count() <= 1 {
                        clicked.update(cx, |piece, cx| piece.press_run(cx)).ok();
                    }
                })
                .into_any_element()
        },
    );
    div()
        .flex()
        .items_center()
        .gap(space::XS)
        .child(
            Button::icon(id("copy-code"), Icon::Copy, "Copy")
                .track_focus(&copies)
                .on_click(move |_, _, cx| {
                    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(code.clone()));
                    toast(Toast::success(COPIED), cx);
                }),
        )
        .child(
            div()
                .id(id("run-code-around"))
                .on_hover(move |hovered, _, cx| {
                    // What refused it may have changed: a folder made since, a session resumed.
                    if *hovered && refused {
                        piece.update(cx, |piece, cx| piece.check_run(cx)).ok();
                    }
                })
                .child(run),
        )
        .into_any_element()
}

impl RunBlock {
    /// Its foot, under the code: what runs, then how it ended, over what it wrote.
    pub(crate) fn foot(
        &self,
        at: usize,
        p: &Palette,
        window: &mut Window,
        cx: &mut Context<MarkdownPiece>,
    ) -> AnyElement {
        let id = |part: &str| ElementId::Name(format!("run-foot{part}-{at}").into());
        let shown = self.has_foot();
        if self.running() {
            // Ten times a second, on the window's clock, for its time alone.
            let now = cx.background_executor().now();
            let (weak, view) = (cx.weak_entity(), cx.entity_id());
            clock::draw_at("run", weak, view, now, clock::EVERY_THIRD, window, cx);
        }
        let lines = (self.row.as_ref())
            .filter(|_| !self.starting && self.not_run.is_none())
            .map_or(&[][..], output);
        let (unfolds, open) = (!lines.is_empty(), self.open && !lines.is_empty());
        let time = (self.row.as_ref())
            .filter(|_| !self.starting && self.not_run.is_none())
            .map(|row| seconds(row.elapsed_ms(now_ms())));
        let said = self.saying();
        let whole = match &time {
            Some(time) => format!("{} · {time}", said.whole()),
            None => said.whole(),
        };
        let (mark, ink_of, _) = match (&self.not_run, &self.row) {
            (Some(_), _) => (Icon::Close, p.fail, String::new()),
            (None, Some(row)) if !self.starting => match row.ending() {
                // What the user did, no failure: the square of Stop, quiet.
                Ending::Stopped(_) => (crate::glyphs::STOP, p.faint, String::new()),
                ending => mark_of(ending, p),
            },
            _ => mark_of(Ending::Running, p),
        };
        let spinner = self.spinner.clone().filter(|_| self.running());
        let marked = format!("{mark:?}");
        let mark = changing(id("-mark"), marked, move |_| {
            div()
                .flex_none()
                .size(px(14.))
                .flex()
                .items_center()
                .justify_center()
                .map(|d| match spinner {
                    Some(spinner) => d.child(spinner),
                    None => d.child(icon(mark).size(px(12.)).text_color(ink_of)),
                })
                .into_any_element()
        });
        let (text, muted) = (p.text, p.mute);
        let words = {
            let said = said.clone();
            changing(id("-words"), said.whole(), move |whole| {
                let strong = said.before.len()..said.before.len() + said.strong.len();
                let style = HighlightStyle {
                    color: Some(text),
                    font_weight: Some(gpui_kit::FontWeight::MEDIUM),
                    ..Default::default()
                };
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(StyledText::new(whole).with_highlights([(strong, style)]))
                    .into_any_element()
            })
        };
        let focus = stop(id("-focus"), window, cx).tab_stop(unfolds);
        // Where the keyboard is, as a button's: a click shows none.
        let focused = focus.is_focused(window) && window.last_input_was_keyboard();
        let ring = fade(id("-ring"), focused, HOVER, window, cx);
        let turn = fade(id("-turn"), open, PANEL, window, cx);
        let piece = cx.weak_entity();
        let line = div()
            .id(id(""))
            .relative()
            .flex()
            .items_center()
            .gap(space::SM)
            .px(space::LG)
            .py(space::SM)
            .border_t_1()
            .border_color(p.line)
            .text_detail()
            .text_color(muted)
            .child(mark)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .child(words)
                    .children(time.map(|time| {
                        div()
                            .id(id("-time"))
                            .flex_none()
                            .noted(time.clone())
                            .child(SharedString::from(format!(" · {time}")))
                            .test_support()
                    })),
            )
            .child(
                div()
                    .flex_none()
                    .opacity(fade(id("-unfolds"), unfolds, HOVER, window, cx))
                    .child(
                        icon(Icon::Chevron)
                            .size(px(12.))
                            .text_color(p.faint)
                            .with_transformation(Transformation::rotate(radians(
                                std::f32::consts::PI * turn,
                            ))),
                    ),
            )
            .when(ring > 0., |d| {
                d.child(
                    div()
                        .absolute()
                        .inset(px(2.))
                        .rounded(radius::SMALL)
                        .border_1()
                        .border_color(p.ring_ink().opacity(ring)),
                )
            });
        let line = match unfolds {
            true => {
                let (hover, pressed) = (p.hover, piece.clone());
                let line = line
                    .aria_label(SharedString::from(whole))
                    .aria_expanded(open)
                    .cursor_pointer()
                    .track_focus(&focus)
                    .presses(move |_, _, cx| {
                        pressed.update(cx, |piece, cx| piece.fold_run(cx)).ok();
                    });
                hoverable(line, move |d, t| d.bg(hover.opacity(t))).into_any_element()
            }
            // Nothing to unfold: what it says, no button.
            false => line.reads(whole).test_support().into_any_element(),
        };
        let headings: Vec<String> = match self.commands.len() > 1 {
            true => (0..self.commands.len())
                .map(|nth| format!("$ {}", self.command(nth)))
                .collect(),
            false => Vec::new(),
        };
        let written = presence(
            id("-output"),
            open,
            div().px(space::LG).pb(space::MD).child(
                ScrollArea::new(id("-lines"), &self.scroll, OUTPUT).children(
                    (lines.iter().enumerate()).map(|(nth, line)| {
                        let base = match headings.contains(line) {
                            true => p.faint,
                            false => p.mute,
                        };
                        output_line(id(&format!("-line-{nth}")), line, base, p)
                    }),
                ),
            ),
        );
        presence(
            id("-shown"),
            shown,
            div().flex().flex_col().child(line).child(written),
        )
        .into_any_element()
    }

    /// Notes when it is drawn within the window: what [`in_sight`](Self::in_sight) reads.
    pub(crate) fn seen(&self) -> impl IntoElement + use<> {
        let drawn = self.drawn.clone();
        canvas(
            |_, _, _| {},
            move |bounds, _, window, cx| {
                let shown = bounds.intersect(&window.content_mask().bounds);
                if shown.size.height > px(0.) && shown.size.width > px(0.) {
                    drawn.set(Some(cx.background_executor().now()));
                }
            },
        )
        .absolute()
        .inset_0()
    }
}

/// A line of the output with its colours, wrapped.
fn output_line(id: ElementId, text: &str, base: Hsla, p: &Palette) -> AnyElement {
    let mut plain = String::new();
    let mut styles = Vec::new();
    for span in ansi::spans(text) {
        let from = plain.len();
        plain.push_str(&span.text);
        let style = HighlightStyle {
            color: span.color.map(|color| ink(color, p)),
            font_weight: span.bold.then_some(gpui_kit::FontWeight::SEMIBOLD),
            ..Default::default()
        };
        styles.push((from..plain.len(), style));
    }
    // An empty line keeps its height.
    let shown = SharedString::from(match plain.is_empty() {
        true => " ".to_owned(),
        false => plain.clone(),
    });
    div()
        .id(id)
        .flex_none()
        .mono_small()
        .text_color(base)
        .reads(plain)
        .child(StyledText::new(shown).with_highlights(styles))
        .test_support()
        .into_any_element()
}

/// The ground of a shell block and its foot, `depth` lists deep.
pub(crate) fn ground(depth: usize, p: &Palette, window: &Window) -> gpui_kit::Div {
    let body = window.text_style().font_size.to_pixels(window.rem_size());
    div()
        .relative()
        .ml(indent(depth, body))
        .rounded(radius::CARD)
        .bg(p.card)
        .border_1()
        .border_color(p.card)
}

/// How far in the text of a list `depth` deep is drawn: the text view's own indentation.
pub(crate) fn indent(depth: usize, body: Pixels) -> Pixels {
    body * (1.4 * depth as f32)
}

impl MarkdownPiece {
    pub fn run_block(&self) -> Option<&RunBlock> {
        self.run.as_ref()
    }

    /// Asks the machine of the conversation what the block would run, unless it is asked already.
    pub(crate) fn check_run(&mut self, cx: &mut Context<Self>) {
        let (Some(run), Some(page)) = (&mut self.run, self.page.clone()) else {
            return;
        };
        if std::mem::replace(&mut run.asking, true) {
            return;
        }
        let (asked, piece) = (run.asked.clone(), cx.weak_entity());
        // Asked as it is drawn too, by the page itself: once it is.
        cx.defer(move |cx| {
            page.update(cx, |page, _| page.check_block(asked, piece))
                .ok();
        });
    }

    /// Run, or Stop while it runs.
    pub(crate) fn press_run(&mut self, cx: &mut Context<Self>) {
        let (Some(run), Some(page)) = (&mut self.run, self.page.clone()) else {
            return;
        };
        let now = cx.background_executor().now();
        if run.held(now) {
            return;
        }
        if let Some(row) = run.row.as_ref().filter(|row| row.running()) {
            let id = row.run.clone();
            cx.defer(move |cx| {
                page.update(cx, |page, cx| page.stop_command(&id, cx)).ok();
            });
            return;
        }
        let Some(read) = run.read.clone().filter(|read| read.runs() && !run.starting) else {
            return;
        };
        run.starting = true;
        run.turned = Some(now);
        run.not_run = None;
        run.chosen = false;
        run.open = false;
        let (asked, piece) = (run.asked.clone(), cx.weak_entity());
        cx.defer(move |cx| {
            page.update(cx, |page, _| page.start_block(asked, read, piece))
                .ok();
        });
        cx.notify();
    }

    /// Folds or unfolds what the block wrote.
    pub(crate) fn fold_run(&mut self, cx: &mut Context<Self>) {
        if let Some(run) = &mut self.run {
            run.open = !run.open;
            run.chosen = true;
            cx.notify();
        }
    }

    pub(crate) fn run_checked(
        &mut self,
        read: Result<LineRead, String>,
        machine: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if let Some(run) = &mut self.run {
            run.machine = machine;
            run.checked(read, cx);
            cx.notify();
        }
    }

    pub(crate) fn run_started(
        &mut self,
        started: Result<String, NotStarted>,
        cx: &mut Context<Self>,
    ) {
        if let Some(run) = &mut self.run {
            run.started(started, cx.background_executor().now());
            cx.notify();
        }
    }

    pub(crate) fn follow_run(&mut self, row: CommandRow, cx: &mut Context<Self>) {
        if let Some(run) = &mut self.run {
            run.follow(row, cx);
            cx.notify();
        }
    }
}

impl SessionPage {
    /// Where a block of the conversation shown runs: the session its answers name, its agent.
    fn block_of(&self) -> (String, String) {
        // The answers of a launch of another machine name it, not the page (`Shell`).
        let (_, agent) = self.shown_there();
        (self.answers_name(), agent)
    }

    pub(crate) fn check_block(&mut self, asked: Asked, piece: WeakEntity<MarkdownPiece>) {
        let (session, agent) = self.block_of();
        let ask = self.ask_of(piece);
        let (asks, _) = self.shown_there();
        asks.send(crate::actions::Command::CheckLine {
            session,
            agent,
            line: asked.code,
            language: asked.language,
            block: asked.key,
            ask,
        });
    }

    pub(crate) fn start_block(
        &mut self,
        asked: Asked,
        read: LineRead,
        piece: WeakEntity<MarkdownPiece>,
    ) {
        let (session, agent) = self.block_of();
        let ask = self.ask_of(piece);
        let (asks, _) = self.shown_there();
        asks.send(crate::actions::Command::RunLine {
            session,
            agent,
            line: asked.code,
            language: asked.language,
            block: asked.key,
            ask,
            read: Box::new(read),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A part, how deep it is, and the block it is.
    type Part = (String, usize, Option<ShellBlock>);

    fn parts(text: &str) -> Vec<Part> {
        cut(text)
            .into_iter()
            .map(|part| (part.text.into_owned(), part.depth, part.block))
            .collect()
    }

    fn shell(nth: usize, language: &str, code: &str) -> ShellBlock {
        ShellBlock {
            nth,
            language: language.to_owned(),
            code: code.to_owned(),
        }
    }

    fn block(nth: usize, code: &str) -> Option<ShellBlock> {
        Some(shell(nth, "sh", code))
    }

    #[test]
    fn a_reply_is_cut_where_its_shell_blocks_start_and_end() {
        let text =
            "Do:\n\n```sh\ncd app\nmake\n```\n\nThen:\n\n```rust\nx\n```\n\n~~~bash\nls\n~~~";
        assert_eq!(
            parts(text),
            [
                ("Do:\n\n".into(), 0, None),
                (
                    "```sh\ncd app\nmake\n```\n".into(),
                    0,
                    block(0, "cd app\nmake")
                ),
                ("\nThen:\n\n```rust\nx\n```\n\n".into(), 0, None),
                ("~~~bash\nls\n~~~".into(), 0, Some(shell(1, "bash", "ls"))),
            ]
        );
        let whole: String = cut(text).iter().map(|part| part.text.as_ref()).collect();
        assert_eq!(whole, text);
        for text in ["", "Only words.\n", "```\nls\n```\n", "```rust\nx\n```"] {
            assert_eq!(parts(text), [(text.to_owned(), 0, None)], "{text:?}");
        }
    }

    #[test]
    fn a_block_in_a_list_is_cut_and_the_item_goes_on() {
        let text = "1. First:\n\n   ```sh\n   make\n     x\n   ```\n\n   then look.\n   - deep:\n     \
                    ```sh\n     ls\n     ```\n2. Second\n";
        assert_eq!(
            parts(text),
            [
                ("1. First:\n\n".into(), 0, None),
                ("```sh\nmake\n  x\n```\n".into(), 1, block(0, "make\n  x")),
                ("\nthen look.\n- deep:\n".into(), 1, None),
                ("```sh\nls\n```\n".into(), 2, block(1, "ls")),
                ("2. Second\n".into(), 0, None),
            ]
        );
    }

    /// Every shell block of a text, as the Markdown parser reads the whole of it.
    fn of_markdown(text: &str) -> Vec<String> {
        fn blocks(node: &markdown::mdast::Node, into: &mut Vec<String>) {
            if let markdown::mdast::Node::Code(code) = node
                && code.lang.as_deref().is_some_and(is_shell)
            {
                into.push(code.value.clone());
            }
            for child in node.children().into_iter().flatten() {
                blocks(child, into);
            }
        }
        let mut found = Vec::new();
        let read = markdown::to_mdast(text, &markdown::ParseOptions::gfm()).unwrap();
        blocks(&read, &mut found);
        found
    }

    #[test]
    fn the_text_that_runs_is_the_markdown_s_own_code_of_the_block() {
        // But for the blank lines a block never closed ends with.
        let ended = |code: &str| code.trim_end_matches('\n').to_owned();
        let mut other = Vec::new();
        for text in [
            "```sh\nls\n```\n",
            "1. Do:\n\n\t```sh\n\tls\n\t```\n",
            "- Do:\n\n\t```sh\n\tls\n\t\tdeep\n\t```\n\n\tthen.\n",
            "- a\n\t- b\n\n\t\t```sh\n\t\tls\n\t\t```\n",
            "- a\n  \n  ```sh\n\tls\n  ```\n",
            "1. Do:\n\n    ```sh\n\tls\n    ```\n",
            "   ```sh\n   ls\n     x\n  y\n   ```\n",
            "````sh\nls\n```\n````\n",
            "```sh\nls\n\n```\n",
            "~~~sh\nls\n```\n~~~\n",
            "- Do:\n\n  ```sh\n  ls\n\nAfter.\n",
        ] {
            let cut: Vec<String> = (cut(text).into_iter())
                .filter_map(|part| Some(ended(&part.block?.code)))
                .collect();
            let whole: Vec<String> = of_markdown(text).iter().map(|code| ended(code)).collect();
            assert_eq!(whole.len(), 1, "{text:?}");
            if cut != whole {
                other.push((text, cut, whole));
            }
        }
        assert!(other.is_empty(), "{other:#?}");
    }

    #[test]
    fn a_block_still_arriving_is_one_already() {
        assert_eq!(
            parts("Do:\n\n```sh\nmake\nca"),
            [
                ("Do:\n\n".into(), 0, None),
                ("```sh\nmake\nca".into(), 0, block(0, "make\nca")),
            ]
        );
    }

    #[test]
    fn a_block_in_a_quote_or_in_another_block_is_not_one_to_run() {
        for text in [
            "> ```sh\n> ls\n> ```\n",
            "````md\n```sh\nls\n```\n````\n",
            "- ```sh\n  ls\n  ```\n",
        ] {
            assert!(
                cut(text).iter().all(|part| part.block.is_none()),
                "{text:?}"
            );
        }
    }

    #[test]
    fn a_command_not_started_keeps_its_colours_dimmed() {
        let red = Hsla {
            h: 0.,
            s: 1.,
            l: 0.5,
            a: 1.,
        };
        let style = HighlightStyle {
            color: Some(red),
            ..Default::default()
        };
        let (ink, ground) = (Hsla { s: 0., ..red }, Hsla { l: 0.1, ..red });
        let styles = vec![(0..2, style), (4..5, style)];
        let drawn = dim(styles, 8, &[(3..6, 1.)], (ink, ground));
        let colours: Vec<_> = (drawn.iter())
            .map(|(at, style)| (at.clone(), style.color.unwrap()))
            .collect();
        let dimmed = |from| mix(from, ground, 1. - DIMMED);
        assert_eq!(
            colours,
            [
                (0..2, red),
                (3..4, dimmed(ink)),
                (4..5, dimmed(red)),
                (5..6, dimmed(ink)),
            ]
        );
        // Opaque: one that lets through is laid over the text's own ink, and dims nothing.
        assert!(colours.iter().all(|(_, colour)| colour.a == 1.));
    }

    fn row(state: &str, begun: usize, code: Option<i32>) -> CommandRow {
        CommandRow {
            begun,
            exit_code: code,
            ..CommandRow::of(
                &serde_json::json!({"run": "r1", "agent": "a", "state": state,
                "block": "7:0", "started_at": 5, "by_user": true}),
            )
        }
    }

    #[test]
    fn the_foot_says_the_command_under_way_then_how_it_ended() {
        let mut one = RunBlock::new(7, shell(0, "sh", "cd app\nmake  all\nls \\\n -l && pwd"));
        assert_eq!(one.key(), "7:0");
        assert_eq!(one.said(), None, "no run, no foot");
        let mut said = |row: CommandRow| {
            one.row = Some(row);
            one.said().unwrap()
        };
        assert_eq!(said(row("running", 1, None)), "1 of 3 · make  all");
        assert_eq!(said(row("running", 2, None)), "2 of 3 · ls …");
        assert_eq!(said(row("exited", 3, Some(0))), "Done · 3 commands");
        assert_eq!(said(row("exited", 3, Some(1))), "Failed · pwd · exit 1");
        assert_eq!(said(row("stopped", 2, None)), "Stopped");
        one.not_run = Some("why".into());
        assert_eq!(one.said().unwrap(), "Not run · why");
        // One a shell runs is one command, its first line.
        let mut shell = RunBlock::new(7, shell(1, "sh", "for x in a; do\n  echo $x\ndone"));
        shell.row = Some(row("running", 1, None));
        assert_eq!(shell.said().unwrap(), "for x in a; do …");
        shell.row = Some(row("exited", 1, Some(0)));
        assert_eq!(shell.said().unwrap(), "Done");
    }

    #[test]
    fn a_block_follows_the_last_of_its_own_runs() {
        let mut block = RunBlock::new(7, shell(0, "sh", "make"));
        let of = |run: &str, agent: &str, key: Option<&str>, at| CommandRow {
            run: run.into(),
            agent: agent.into(),
            block: key.map(str::to_owned),
            started_at: at,
            ..row("running", 1, None)
        };
        let rows = [
            of("r1", "a", Some("7:0"), 5),
            of("r2", "a", Some("7:0"), 9),
            of("r3", "b", Some("7:0"), 12),
            of("r4", "a", Some("7:1"), 14),
            of("r5", "a", None, 20),
        ];
        assert_eq!(block.newer(&rows, "a").unwrap().run, "r2");
        block.row = Some(rows[1].clone());
        assert_eq!(block.newer(&rows, "a"), None, "shown as it is");
        // The one its click started, before the list says whose it is.
        block.run = Some("r5".into());
        assert_eq!(block.newer(&rows, "a").unwrap().run, "r5");
    }

    #[test]
    fn a_long_reason_is_broken_between_its_words() {
        let said = broken(&"word ".repeat(30));
        assert!(
            said.lines().all(|line| line.chars().count() <= 48),
            "{said}"
        );
        assert_eq!(said.split_whitespace().count(), 30);
    }
}

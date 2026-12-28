//! The text of a document as the user writes it (`docs/documents.md`, "When both write"): the
//! kit's Markdown field on it, the line in the margin of what they corrected since the agent's last
//! version, and the passages both wrote, the user's words in the text and the others under them
//! until one is chosen. What of it is left to save is the window's (`corrections.rs`).

use std::collections::HashSet;
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use flottille_core::document::merge;
use flottille_core::document::reading::{self, Mark};
use gpui_design_system::{Button, MarkdownField, PassageKind, Type as _, palette, space};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, HighlightStyle,
    InteractiveElement as _, IntoElement as _, ParentElement as _, SharedString, Styled as _,
    StyledText, Task, TestSupportExt as _, WeakEntity, Window, div, px, relative,
};
use serde_json::Value;

use crate::a11y::Told as _;
use crate::document_page::DocumentPage;
use crate::documents::LIT;

/// How long the user stops writing for before what they corrected is looked for.
const LOOK: Duration = Duration::from_millis(150);

/// The words the margin's line says.
pub const CORRECTED: &str = "You corrected this";

pub fn choice_id(choice: u64) -> ElementId {
    ElementId::Name(format!("document-choice-{choice}").into())
}
pub fn keep_id(choice: u64) -> ElementId {
    ElementId::Name(format!("document-choice-{choice}-keep").into())
}
pub fn take_id(choice: u64) -> ElementId {
    ElementId::Name(format!("document-choice-{choice}-take").into())
}

/// A passage both wrote, as `document.show` gives it.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub id: u64,
    at: usize,
    mine: Option<String>,
    other: Option<String>,
    /// The other words are the user's own, from another client.
    by_user: bool,
}

impl Choice {
    /// What names its card.
    fn name(&self) -> SharedString {
        format!("choice-{}", self.id).into()
    }

    pub fn all(choices: &Value) -> Vec<Choice> {
        let text = |value: &Value| value.as_str().map(str::to_owned);
        let choices = choices.as_array().into_iter().flatten();
        choices
            .filter_map(|choice| {
                Some(Choice {
                    id: choice["id"].as_u64()?,
                    at: choice["at"].as_u64().unwrap_or_default() as usize,
                    mine: text(&choice["mine"]),
                    other: text(&choice["other"]),
                    by_user: choice["by"] == "user",
                })
            })
            .collect()
    }
}

/// What draws a card under a passage.
type Draw = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>;

/// What of a passage tells it from the others.
type Seen = (PassageKind, String);

/// The text of a document open, as it is written.
pub struct Written {
    field: Entity<MarkdownField>,
    /// The text as its machine has it, which the next correction is written from.
    pub known: String,
    /// The text as of the agent's last version.
    handed: Option<String>,
    /// Its machine is off and has yet to take a correction: what it says meanwhile is older.
    pub waits: bool,
    /// The passages as they were last, which say where each went as the user writes.
    seen: Vec<Seen>,
    /// Those the user corrected, those the agent just wrote, and the cards of those both wrote.
    marked: HashSet<usize>,
    lit: HashSet<usize>,
    cards: Vec<(usize, SharedString, Draw)>,
    /// What it said before the agent's version that came, until what is new in it is lit.
    news: Option<String>,
    /// The passages being compared, away from the window's thread: a newer text takes its place.
    looking: Task<()>,
    unlight: Option<Task<()>>,
}

impl Written {
    pub fn field_on(text: &str, cx: &mut Context<MarkdownField>) -> MarkdownField {
        let kept = std::cell::RefCell::new(std::collections::HashMap::new());
        MarkdownField::new("document-block", "Text of the document", text, cx)
            .mono_links(reading::is_reference)
            .on_link(|url, _, cx| crate::tunnels::open_markdown_link(url, cx))
            .highlighter(move |code, language, cx| {
                let Some(lang) = crate::highlight::Lang::of(language) else {
                    return Vec::new();
                };
                let mut kept = kept.borrow_mut();
                if kept.len() > 64 {
                    kept.clear();
                }
                // Read once: it is asked again each time the block is drawn.
                let tokens = kept
                    .entry((language.to_owned(), code.to_owned()))
                    .or_insert_with(|| crate::highlight::tokens(lang, code));
                let syntax = gpui_design_system::syntax(cx);
                let inks = tokens.iter().map(|(range, token)| {
                    let style = HighlightStyle {
                        color: Some(token.ink(&syntax)),
                        ..Default::default()
                    };
                    (range.clone(), style)
                });
                inks.collect()
            })
    }

    /// `known`: the text as its machine has it, which the field's may be a correction of.
    pub fn new(field: Entity<MarkdownField>, known: &str, cx: &App) -> Written {
        let seen = seen(&field, cx);
        Written {
            field,
            known: known.to_owned(),
            handed: None,
            waits: false,
            seen,
            marked: HashSet::new(),
            lit: HashSet::new(),
            cards: Vec::new(),
            news: None,
            looking: Task::ready(()),
            unlight: None,
        }
    }

    pub fn field(&self) -> &Entity<MarkdownField> {
        &self.field
    }

    /// The words of each passage.
    pub fn passages(&self) -> Vec<String> {
        self.seen.iter().map(|(_, words)| words.clone()).collect()
    }

    /// Its titles: the passage each is, its level and its words.
    pub fn titles(&self) -> impl Iterator<Item = (usize, u8, &str)> {
        let passages = self.seen.iter().enumerate();
        passages.filter_map(|(at, (kind, words))| match kind {
            PassageKind::Title(level) => Some((at, *level, words.as_str())),
            _ => None,
        })
    }

    /// The text as it is kept.
    pub fn text(&self, cx: &App) -> String {
        merge::normal(&self.field.read(cx).text())
    }

    /// Its machine says the text is `text`, of which nothing the user wrote is left to save. What
    /// the agent wrote is lit a moment. False when the field does not take it, a letter being
    /// composed in it: what is written next is still written from the text it has.
    pub fn read(&mut self, text: &str, by_agent: bool, cx: &mut Context<DocumentPage>) -> bool {
        let was = self.text(cx);
        if was != text {
            let under = self.changed_under(text, cx);
            self.field.update(cx, |field, cx| {
                if let Some(under) = under {
                    field.set_text(&under, cx);
                }
                field.set_text(text, cx);
            });
            if self.text(cx) != merge::normal(text) {
                return false;
            }
            self.moved(cx);
            if by_agent {
                self.news = Some(was);
            }
        }
        self.known = text.to_owned();
        if by_agent {
            // Its last version is what it handed: nothing is corrected since.
            self.handed = None;
        }
        self.look(Duration::ZERO, cx);
        true
    }

    /// What it says now down to the passage being read, then `text`: put in place first, for the
    /// field keeps the place read through one change at a time, not through one above it and one
    /// under it at once. None when that passage is not found in `text`.
    fn changed_under(&self, text: &str, cx: &App) -> Option<String> {
        let field = self.field.read(cx);
        let now = field.text();
        let read = field.passages().skip(field.first_in_sight()).take(20);
        let mut starts = read.map(|passage| passage.source);
        starts.find_map(|passage| {
            let said = now.get(passage.clone())?.trim_end();
            let alone = |text: &str| said.len() > 1 && text.matches(said).count() == 1;
            (alone(&now) && alone(text)).then(|| {
                let there = text.find(said).unwrap_or_default();
                format!("{}{}", &now[..passage.start], &text[there..])
            })
        })
    }

    /// The text as of the agent's last version, whose passages the user's differ from.
    pub fn handed_is(&mut self, handed: &str, cx: &mut Context<DocumentPage>) {
        self.handed = Some(handed.to_owned());
        self.look(Duration::ZERO, cx);
    }

    /// The user wrote: `of_agent`, the version they correct is the agent's own.
    pub fn corrected(&mut self, of_agent: bool, cx: &mut Context<DocumentPage>) {
        if self.handed.is_none() && of_agent {
            self.handed = Some(self.known.clone());
        }
        self.moved(cx);
        self.look(LOOK, cx);
    }

    /// Passages came or went: what is beside the others goes with them, at once.
    fn moved(&mut self, cx: &mut App) {
        let now = seen(&self.field, cx);
        let was = std::mem::replace(&mut self.seen, now);
        let now = &self.seen;
        if was.len() == now.len() || now.is_empty() {
            return;
        }
        let same = |(a, b): &(&Seen, &Seen)| a == b;
        let first = was.iter().zip(now).take_while(same).count();
        let ends = was[first..].iter().rev().zip(now[first..].iter().rev());
        let last = ends.take_while(same).count();
        let (after, end) = (was.len() - last, now.len() - last);
        let to = |at: usize| match at {
            at if at < first => at,
            at if at >= after => at - after + end,
            at => at.min(end.max(first + 1) - 1),
        };
        self.marked = self.marked.iter().map(|at| to(*at)).collect();
        self.lit = self.lit.iter().map(|at| to(*at)).collect();
        for (at, ..) in &mut self.cards {
            *at = to(*at);
        }
        let (marked, lit, cards) = (self.marked.clone(), self.lit.clone(), self.cards.clone());
        self.field.update(cx, |field, cx| {
            field.set_marked(marked, CORRECTED, cx);
            field.set_lit(lit, cx);
            if !cards.is_empty() {
                field.set_under(cards, cx);
            }
        });
    }

    /// Looks for what the user corrected since the agent's last version, and for what the agent
    /// just wrote, `after` a while: the whole text is compared, not at each key.
    fn look(&mut self, after: Duration, cx: &mut Context<DocumentPage>) {
        let (handed, news) = (self.handed.clone(), self.news.clone());
        if handed.is_none() && news.is_none() {
            self.looking = Task::ready(());
            return self.looked(HashSet::new(), None, cx);
        }
        let field = self.field.clone();
        self.looking = cx.spawn(async move |page, cx| {
            cx.background_executor().timer(after).await;
            let read = page.update(cx, |_, cx| {
                let field = field.read(cx);
                let sources: Vec<_> = field.passages().map(|p| p.source).collect();
                (field.text(), sources)
            });
            let Ok((text, sources)) = read else {
                return;
            };
            let looking = cx.background_spawn(async move {
                let rows = rows(&text, sources);
                let marked = handed.map(|handed| changed(&handed, &text, &rows));
                let lit = news.map(|news| changed(&news, &text, &rows));
                (marked.unwrap_or_default(), lit)
            });
            let (marked, lit) = looking.await;
            page.update(cx, |page, cx| {
                if let Some(written) = page.written() {
                    written.looked(marked, lit, cx);
                }
            })
            .ok();
        });
    }

    fn looked(
        &mut self,
        marked: HashSet<usize>,
        lit: Option<HashSet<usize>>,
        cx: &mut Context<DocumentPage>,
    ) {
        self.marked = marked.clone();
        self.field
            .update(cx, |field, cx| field.set_marked(marked, CORRECTED, cx));
        let Some(lit) = lit else {
            return;
        };
        self.news = None;
        self.light(lit, cx);
    }

    /// Where the passages `quoted` are written, by their words; none when they are not there.
    pub(crate) fn places_of(&self, quoted: &str, cx: &mut App) -> Option<Range<usize>> {
        let quoted = cx.new(|cx| Written::field_on(quoted, cx));
        places(&self.seen, &seen(&quoted, cx))
    }

    /// Fills the passages `lit` a moment.
    pub(crate) fn light(&mut self, lit: HashSet<usize>, cx: &mut Context<DocumentPage>) {
        self.lit = lit.clone();
        self.field.update(cx, |field, cx| field.set_lit(lit, cx));
        self.unlight = Some(cx.spawn(async move |page, cx| {
            cx.background_executor().timer(LIT).await;
            page.update(cx, |page, cx| {
                if let Some(written) = page.written() {
                    written.lit = HashSet::new();
                    let field = written.field.clone();
                    field.update(cx, |field, cx| field.set_lit(HashSet::new(), cx));
                }
            })
            .ok();
        }));
    }

    /// The passage of the field a choice is shown under.
    pub fn place_of(&self, choice: &Choice) -> Option<usize> {
        let name = choice.name();
        let card = self.cards.iter().find(|(_, card, _)| *card == name);
        card.map(|(at, ..)| *at)
    }

    /// Shows the other words of each choice under the user's; a card there already stays where it
    /// is. `agent`: its name, and what takes its words.
    pub fn show_choices(
        &mut self,
        choices: &[Choice],
        agent: (SharedString, &'static str),
        page: WeakEntity<DocumentPage>,
        cx: &mut App,
    ) {
        if choices.is_empty() && self.cards.is_empty() {
            return;
        }
        let text = self.field.read(cx).text();
        let sources = self.field.read(cx).passages().map(|p| p.source).collect();
        // Both wrote few passages, if any: read here, as they are shown.
        let rows = rows(&text, sources);
        // Where they are is said of the text its machine has: of another, they stay.
        let same = merge::normal(&text) == self.known;
        self.cards = (choices.iter())
            .map(|choice| {
                let at = match choice.mine {
                    Some(_) => choice.at,
                    // Deleted: under what is before the place it had.
                    None => choice.at.saturating_sub(1),
                };
                let there = rows.get(at).copied();
                let at = match self.place_of(choice).filter(|_| !same) {
                    Some(at) => at,
                    None => there.unwrap_or(self.seen.len().saturating_sub(1)),
                };
                let (name, choice) = (choice.name(), choice.clone());
                let (agent, page) = (agent.clone(), page.clone());
                let draw: Draw = Rc::new(move |_, cx| card(&choice, &agent, &page, cx));
                (at, name, draw)
            })
            .collect();
        let cards = self.cards.clone();
        self.field
            .update(cx, |field, cx| field.set_under(cards, cx));
    }
}

/// Where the passages `quoted` are among `said`: the first of them that holds its words (a part of
/// a passage may have been selected), with the most of the others after it.
fn places(said: &[Seen], quoted: &[Seen]) -> Option<Range<usize>> {
    let quoted: Vec<&str> = (quoted.iter().map(|(_, words)| words.trim()))
        .filter(|words| !words.is_empty())
        .collect();
    let first = quoted.first()?;
    let follows = |at: usize| {
        let there = said[at..].iter().zip(&quoted);
        there.take_while(|((_, words), quoted)| words.contains(*quoted))
    };
    let starts = (0..said.len()).filter(|at| said[*at].1.contains(first));
    let whole = |at: usize| said[at].1.trim() == *first;
    let best =
        starts.max_by_key(|at| (follows(*at).count(), whole(*at), std::cmp::Reverse(*at)))?;
    Some(best..best + follows(best).count())
}

fn seen(field: &Entity<MarkdownField>, cx: &App) -> Vec<Seen> {
    let passages = field.read(cx).passages();
    passages.map(|p| (p.kind, p.words)).collect()
}

/// The passage of the field each passage of the merge is, by where both are written: `sources`,
/// where the field's are in `text`.
fn rows(text: &str, sources: Vec<Range<usize>>) -> Vec<usize> {
    // The text as it is kept starts at its first words.
    let before = text.len() - text.trim_start_matches('\n').len();
    merge::places(&merge::normal(text))
        .into_iter()
        .map(|start| {
            let next = sources.partition_point(|source| source.end <= start + before);
            next.min(sources.len().saturating_sub(1))
        })
        .collect()
}

/// The passages of the field, whose text is `after`, that `before` had not or had otherwise.
fn changed(before: &str, after: &str, rows: &[usize]) -> HashSet<usize> {
    merge::placed(before, after)
        .into_iter()
        .filter(|placed| !matches!(placed.change, merge::Changed::Moved(_)))
        .flat_map(|placed| placed.at..placed.at + placed.passages)
        .filter_map(|at| rows.get(at).copied())
        .collect()
}

/// The other words of a passage both wrote, and what the user does of them.
fn card(
    choice: &Choice,
    (agent, take): &(SharedString, &'static str),
    page: &WeakEntity<DocumentPage>,
    cx: &App,
) -> AnyElement {
    let p = palette(cx);
    let id = choice.id;
    let mine = choice.mine.as_deref().map(reading::plain);
    let (said, words) = match (&choice.other, choice.by_user) {
        (Some(other), by_user) => {
            let who = match by_user {
                true => "You wrote elsewhere".into(),
                false if mine.is_none() => format!("You took this out, {agent} changed it"),
                false => format!("{agent} wrote"),
            };
            (who, Some(reading::plain(other)))
        }
        (None, true) => ("You took this out elsewhere".into(), None),
        (None, false) => (format!("{agent} took this out"), None),
    };
    let said = SharedString::from(said);
    let take = if choice.by_user {
        "Take those words"
    } else {
        *take
    };
    // What is new in them, in the green of what a version adds.
    let words = words.map(|words| {
        let runs = reading::words(mine.as_deref().unwrap_or(&words), &words);
        let (mut text, mut marks) = (String::new(), Vec::new());
        for (mark, run) in runs.iter().filter(|(mark, _)| *mark != Mark::Removed) {
            let start = text.len();
            // The blank a word taken out leaves is not said twice.
            let run = match text.ends_with(' ') {
                true => run.trim_start(),
                false => run,
            };
            text.push_str(run);
            if *mark == Mark::Added {
                let style = HighlightStyle {
                    background_color: Some(p.add),
                    ..Default::default()
                };
                marks.push((start..text.len(), style));
            }
        }
        // The blank before a word taken out at the end.
        text.truncate(text.trim_end().len());
        marks.retain_mut(|(range, _): &mut (Range<usize>, HighlightStyle)| {
            range.end = range.end.min(text.len());
            range.start < range.end
        });
        div()
            .id(ElementId::Name(
                format!("document-choice-{id}-words").into(),
            ))
            .text_size(px(14.))
            .line_height(relative(1.6))
            .reads(text.clone())
            .child(StyledText::new(text).with_highlights(marks))
            .test_support()
    });
    let press = |take: bool| {
        let page = page.clone();
        move |_: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut App| {
            page.update(cx, |page, cx| page.choose(id, take, cx)).ok();
        }
    };
    div()
        .id(choice_id(id))
        .w_full()
        .px(space::LG)
        .py(space::MD)
        .rounded(px(10.))
        .border_1()
        .border_color(p.wait_line)
        .bg(p.card)
        .child(
            div()
                .pb(space::XS)
                .text_size(px(12.5))
                .medium()
                .text_color(p.wait)
                .child(said),
        )
        .children(words)
        .child(
            div()
                .pt(space::SM)
                .flex()
                .flex_wrap()
                .justify_end()
                .gap(space::SM)
                .child(Button::quiet(keep_id(id), "Keep mine").on_click(press(false)))
                .child(Button::secondary(take_id(id), take).on_click(press(true))),
        )
        .test_support()
        .into_any_element()
}

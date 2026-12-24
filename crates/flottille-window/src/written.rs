//! The text of a document as the user writes it (`docs/documents.md`, "When both write"): the
//! kit's Markdown field on it, what of it is saved, the line in the margin of what they corrected
//! since the agent's last version, and the passages both wrote, the user's words in the text and
//! the others under them until one is chosen.

use std::collections::HashSet;
use std::ops::Range;
use std::rc::Rc;

use flottille_core::document::merge;
use flottille_core::document::reading::{self, Mark};
use gpui_design_system::{Button, MarkdownField, Type as _, palette, space};
use gpui_kit::{
    AnyElement, App, Context, ElementId, Entity, HighlightStyle, InteractiveElement as _,
    IntoElement as _, ParentElement as _, SharedString, Styled as _, StyledText, Task,
    TestSupportExt as _, WeakEntity, Window, div, px, relative,
};
use serde_json::Value;

use crate::a11y::Told as _;
use crate::document_page::DocumentPage;
use crate::documents::LIT;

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

/// The text of a document open, and what of it its machine knows.
pub struct Written {
    field: Entity<MarkdownField>,
    /// The text as its machine has it, which the next correction is written from.
    known: String,
    /// What the agent handed last.
    handed: Option<String>,
    /// A correction is on its way.
    saving: bool,
    save: Option<Task<()>>,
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

    pub fn new(field: Entity<MarkdownField>, text: &str) -> Written {
        Written {
            field,
            known: text.to_owned(),
            handed: None,
            saving: false,
            save: None,
            unlight: None,
        }
    }

    pub fn field(&self) -> &Entity<MarkdownField> {
        &self.field
    }

    /// The words of each passage.
    pub fn passages(&self, cx: &App) -> Vec<String> {
        self.field.read(cx).passages().map(|p| p.words).collect()
    }

    fn text(&self, cx: &App) -> String {
        merge::normal(&self.field.read(cx).text())
    }

    /// Its machine says the text is `text`: it goes in, unless the user wrote since, whose
    /// correction is merged with it once it is saved. What the agent wrote is lit a moment.
    pub fn read(&mut self, text: &str, by_agent: bool, cx: &mut Context<DocumentPage>) {
        if by_agent {
            // Its last version is what it handed: nothing is corrected since.
            self.handed = None;
        }
        let now = self.text(cx);
        if self.saving || now != self.known {
            return;
        }
        self.known = text.to_owned();
        if now != text {
            self.field.update(cx, |field, cx| field.set_text(text, cx));
            if by_agent {
                let news = changed(&now, text, &self.field, cx);
                self.field.update(cx, |field, cx| field.set_lit(news, cx));
                let field = self.field.downgrade();
                self.unlight = Some(cx.spawn(async move |_, cx| {
                    cx.background_executor().timer(LIT).await;
                    field
                        .update(cx, |field, cx| field.set_lit(HashSet::new(), cx))
                        .ok();
                }));
            }
        }
        self.mark(cx);
    }

    /// What the agent handed last, whose passages the user's differ from.
    pub fn handed_is(&mut self, handed: &str, cx: &mut App) {
        self.handed = Some(handed.to_owned());
        self.mark(cx);
    }

    /// The user wrote: `of_agent`, the version they correct is the agent's own.
    pub fn corrected(&mut self, of_agent: bool, cx: &mut App) {
        if self.handed.is_none() && of_agent {
            self.handed = Some(self.known.clone());
        }
        self.mark(cx);
    }

    fn mark(&self, cx: &mut App) {
        let marked = match &self.handed {
            Some(handed) => changed(handed, &self.text(cx), &self.field, cx),
            None => HashSet::new(),
        };
        self.field
            .update(cx, |field, cx| field.set_marked(marked, CORRECTED, cx));
    }

    /// The save that waits for a pause, in place of the one before.
    pub fn saves(&mut self, save: Task<()>) {
        self.save = Some(save);
    }

    pub fn is_saving(&self) -> bool {
        self.saving
    }

    /// What is to be saved: the text it was written from, and the text. None while another is on
    /// its way, or when there is nothing new.
    pub fn to_save(&mut self, cx: &App) -> Option<(String, String)> {
        let text = self.text(cx);
        if self.saving || text == self.known {
            return None;
        }
        self.saving = true;
        Some((self.known.clone(), text))
    }

    /// The correction was taken (the text it was) or refused: whether there is more to save.
    pub fn saved(&mut self, saved: Result<String, ()>, cx: &App) -> bool {
        self.saving = false;
        if let Ok(text) = saved {
            self.known = text;
        }
        self.text(cx) != self.known
    }

    /// The passage of the field a choice is about.
    pub fn place_of(&self, choice: &Choice, cx: &App) -> Option<usize> {
        let text = self.field.read(cx).text();
        let at = match &choice.mine {
            Some(_) => choice.at,
            // Deleted: under what is before the place it had.
            None => choice.at.saturating_sub(1),
        };
        rows(&text, &self.field, cx).get(at).copied()
    }

    /// Shows the other words of each choice under the user's. `agent`: its name, and what takes
    /// its words.
    pub fn show_choices(
        &self,
        choices: &[Choice],
        agent: (SharedString, &'static str),
        page: WeakEntity<DocumentPage>,
        cx: &mut App,
    ) {
        type Draw = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>;
        let under: Vec<(usize, SharedString, Draw)> = choices
            .iter()
            .map(|choice| {
                let at = self.place_of(choice, cx).unwrap_or(usize::MAX);
                let (choice, agent, page) = (choice.clone(), agent.clone(), page.clone());
                let name = SharedString::from(format!("choice-{}", choice.id));
                let draw: Draw = Rc::new(move |_, cx| card(&choice, &agent, &page, cx));
                (at, name, draw)
            })
            .collect();
        self.field
            .update(cx, |field, cx| field.set_under(under, cx));
    }
}

/// The passage of the field each passage of the merge is, by where both are written.
fn rows(text: &str, field: &Entity<MarkdownField>, cx: &App) -> Vec<usize> {
    let sources: Vec<Range<usize>> = field.read(cx).passages().map(|p| p.source).collect();
    merge::places(text)
        .into_iter()
        .map(|start| {
            let next = sources.partition_point(|source| source.end <= start);
            next.min(sources.len().saturating_sub(1))
        })
        .collect()
}

/// The passages of the field, whose text is `after`, that `before` had not or had otherwise.
fn changed(before: &str, after: &str, field: &Entity<MarkdownField>, cx: &App) -> HashSet<usize> {
    let rows = rows(after, field, cx);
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

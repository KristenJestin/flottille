//! The documents a bot or a session hands its user (`docs/documents.md`), where the window lists
//! them: the card of each version in the conversation, and the Documents section of the rail. A
//! click opens the document beside the conversation (`document_page.rs`).

use std::cmp::Reverse;
use std::collections::HashMap;

use gpui_design_system::color::mix;
use gpui_design_system::motion::PANEL;
use gpui_design_system::{
    Button, EmptyLine, Icon, Item, Listing, Menu, Type as _, changing, fade, hoverable, icon,
    palette, presence, selectable, space, tipped_when_cut, with_menu,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, StatefulInteractiveElement as _, Styled,
    TestSupportExt as _, WeakEntity, Window, div, px,
};
use serde_json::Value;

use crate::a11y::Told as _;
use crate::session::SessionPage;

/// One version of a document, as `document.history` gives it.
#[derive(Clone, Debug, PartialEq)]
pub struct Version {
    pub number: u64,
    /// The agent wrote it; the user otherwise.
    pub by_agent: bool,
    /// What it changed, in one line.
    pub said: String,
    pub at: u64,
}

impl Version {
    pub fn of(value: &Value) -> Option<Version> {
        Some(Version {
            number: value["number"].as_u64()?,
            by_agent: value["by"] != "user",
            said: value["said"].as_str().unwrap_or_default().to_owned(),
            at: value["at"].as_u64().unwrap_or_default(),
        })
    }
}

/// A document, as `document.list` gives it.
#[derive(Clone, Debug, PartialEq)]
pub struct Document {
    pub id: String,
    pub title: String,
    pub kind: String,
    /// The bot or the session that handed it, and its name then.
    pub agent: String,
    pub author: Option<String>,
    /// The session's project, by its name there; none for a bot's.
    pub project: Option<String>,
    /// The machine it is on; none for this one, or the one that was asked.
    pub machine: Option<String>,
    /// Who handed it is closed for good.
    pub closed: bool,
    /// What it is about; none from a machine that does not say it.
    pub line: Option<String>,
    /// Its last version.
    pub version: Version,
}

impl Document {
    pub fn of(value: &Value) -> Option<Document> {
        let text = |key: &str| value[key].as_str().map(str::to_owned);
        Some(Document {
            id: value["id"].as_str()?.to_owned(),
            title: value["title"].as_str().unwrap_or_default().to_owned(),
            kind: value["kind"].as_str().unwrap_or_default().to_owned(),
            agent: text("agent").unwrap_or_default(),
            author: text("author"),
            project: text("project"),
            machine: text("machine"),
            closed: value["closed"] == true,
            line: text("line"),
            version: Version::of(&value["version"])?,
        })
    }

    /// The documents of a `document.list` answer, the last changed first.
    pub fn all(answer: &Value) -> Vec<Document> {
        let mut documents: Vec<Document> = answer["documents"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Document::of)
            .collect();
        // Read by pages, they come by creation.
        documents.sort_by_key(|document| Reverse(document.version.at));
        documents
    }

    /// `Plan · 4m ago`: the second line of its row.
    fn line(&self, now: u64) -> String {
        format!("{} · {}", capital(&self.kind), ago(now, self.version.at))
    }
}

/// `plan` as the window writes it: `Plan`.
pub fn capital(word: &str) -> String {
    let mut letters = word.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => String::new(),
    }
}

/// `now`, `4m ago`, `2d ago`.
pub fn ago(now: u64, then: u64) -> String {
    match crate::model::ago(now, then) {
        said if said == "now" => said,
        said => format!("{said} ago"),
    }
}

/// What a document is opened on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Showing {
    /// Its text.
    Text,
    /// What changed since the version of that number.
    Since(u64),
    /// What the version of that number changed of the agent's one before.
    Made(u64),
}

/// The heading of the rail's section, its count `<heading>-count`; its name in what the window
/// keeps of a bot's rail; where it scrolls.
pub const HEADING: &str = "rail-documents-heading";
pub const SECTION: &str = "documents";
pub const AREA: &str = "rail-documents-area";
/// The rows of the section, and what it says when a bot handed none.
pub const LIST: &str = "rail-documents-list";
pub const NONE: &str = "rail-documents-none";

pub fn row_id(document: &str) -> ElementId {
    ElementId::Name(format!("rail-document-{document}").into())
}
pub fn row_line_id(document: &str) -> ElementId {
    ElementId::Name(format!("rail-document-{document}-line").into())
}

/// The card of a version, and its parts: `open` (the button), `slim` (the line it folds to once
/// the document has a newer version), `whole` (what folds), `kind`, `line`, `said`, `changes`.
pub fn card_id(document: &str, version: u64) -> ElementId {
    ElementId::Name(format!("document-card-{document}-{version}").into())
}
pub fn card_part(document: &str, version: u64, part: &str) -> ElementId {
    ElementId::Name(format!("document-card-{document}-{version}-{part}").into())
}

/// A version an agent handed, as its card says it (`agent.document_handed`).
#[derive(Clone, Debug, PartialEq)]
pub struct Handed {
    pub document: String,
    pub title: String,
    pub kind: String,
    /// What the document is about; none from a machine that does not say it.
    pub line: Option<String>,
    pub version: u64,
    /// What it changed.
    pub said: String,
    /// The agent handed a newer one since: the card is folded to a line.
    pub newer: bool,
}

impl Handed {
    pub fn of(data: &Value) -> Handed {
        let text = |key: &str| data[key].as_str().unwrap_or_default().to_owned();
        Handed {
            document: text("document"),
            title: text("title"),
            kind: text("kind"),
            line: data["line"].as_str().map(str::to_owned),
            version: data["version"].as_u64().unwrap_or(1),
            said: text("said"),
            newer: false,
        }
    }
}

/// How large the icon's tile of a card is.
const TILE: f32 = 36.;

/// The card of a version handed in the conversation: its title, its kind and number, one line of
/// what it is about, Open; and, for one that is not the first, what it changed. Once the document
/// has a newer version it folds to one line. `open`: the document is the one beside.
pub fn card(
    handed: &Handed,
    open: bool,
    page: &WeakEntity<SessionPage>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = palette(cx);
    let id = |part: &str| card_part(&handed.document, handed.version, part);
    let shows = |showing: Showing| {
        let (page, document) = (page.clone(), handed.document.clone());
        move |cx: &mut App| {
            page.update(cx, |page, cx| page.open_document(&document, showing, cx))
                .ok();
        }
    };
    let title = SharedString::from(handed.title.clone());
    let number = SharedString::from(format!("version {}", handed.version));
    let lit = fade(id("lit"), open && !handed.newer, PANEL, window, cx);

    let since = shows(Showing::Since(handed.version));
    // Its ink is the line's, which the pointer changes.
    let cut = tipped_when_cut(
        div()
            .id(id("slim-title"))
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis()
            .text_size(px(13.))
            .child(title.clone()),
        title.clone(),
        window,
        cx,
    );
    let slim = hoverable(
        div()
            .id(id("slim"))
            .w_full()
            .flex()
            .items_center()
            .gap(space::SM)
            .px(space::LG)
            .py(space::SM)
            .rounded(px(10.))
            .text_size(px(13.))
            .cursor_pointer()
            .aria_label(format!("What changed in {title} since {number}"))
            .presses(move |_, _, cx| since(cx)),
        {
            let number = number.clone();
            move |d, t| {
                let ink = mix(p.faint, p.text, t);
                d.bg(p.hover.opacity(t))
                    .text_color(ink)
                    .child(icon(Icon::Text).size(px(15.)).text_color(ink))
                    .child(cut)
                    .child(div().flex_none().mono(12.).child(number))
            }
        },
    );

    let (whole, button) = (shows(Showing::Text), shows(Showing::Text));
    let kind = SharedString::from(format!("{} · {number}", capital(&handed.kind)));
    // The whole of it opens the document, and says so once, by its button.
    let head = div()
        .id(id("head"))
        .flex()
        .items_start()
        .gap(space::MD)
        .p(space::LG)
        .cursor_pointer()
        .on_click(move |_, _, cx| whole(cx))
        .child(
            div()
                .flex_none()
                .size(px(TILE))
                .rounded(px(8.))
                .border_1()
                .border_color(p.line2)
                .bg(p.bg)
                .flex()
                .items_center()
                .justify_center()
                .child(icon(Icon::Text).size(px(15.)).text_color(p.mute)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .id(id("title"))
                        .text_size(px(14.))
                        .semibold()
                        .reads(title.clone())
                        .child(title)
                        .test_support(),
                )
                .child(
                    div()
                        .id(id("kind"))
                        .mono(12.)
                        .text_color(p.faint)
                        .reads(kind.clone())
                        .child(kind)
                        .test_support(),
                )
                .children(handed.line.clone().map(|line| {
                    div()
                        .id(id("line"))
                        .pt(space::XS)
                        .text_size(px(13.5))
                        .text_color(p.mute)
                        .reads(line.clone())
                        .child(line)
                        .test_support()
                })),
        )
        .child(
            // Open beside, there is nothing to open: the button fades out and keeps its place.
            div().flex_none().opacity(1. - lit).child(
                Button::secondary(id("open"), "Open")
                    .disabled(open)
                    .on_click(move |_, _, cx| button(cx)),
            ),
        );
    let changed = (handed.version > 1).then(|| {
        let made = shows(Showing::Made(handed.version));
        let said = SharedString::from(handed.said.clone());
        div()
            .flex()
            .gap(space::MD)
            .px(space::LG)
            .py(space::SM)
            .border_t_1()
            .border_color(p.line)
            .text_size(px(13.))
            .text_color(p.mute)
            // Under the words of the head, past its tile.
            .child(div().flex_none().w(px(TILE)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_wrap()
                    .items_baseline()
                    .gap_x(space::MD)
                    .gap_y(space::XS)
                    .child(
                        div()
                            .id(id("said"))
                            .flex_1()
                            .min_w(px(180.))
                            .reads(said.clone())
                            .child(said)
                            .test_support(),
                    )
                    .child(hoverable(
                        div()
                            .id(id("changes"))
                            .flex_none()
                            .cursor_pointer()
                            .border_b_1()
                            .text_color(p.text)
                            .aria_label(SEE_WHAT_CHANGED)
                            .presses(move |_, _, cx| made(cx))
                            .child(SEE_WHAT_CHANGED),
                        move |d, t| d.border_color(mix(p.line2, p.text, t)),
                    )),
            )
    });
    let frame = div()
        .id(card_id(&handed.document, handed.version))
        .w_full()
        .rounded(px(10.))
        .border_1()
        .bg(p.card)
        .child(presence(id("slim-shown"), handed.newer, slim))
        .child(presence(
            id("whole"),
            !handed.newer,
            div().child(head).children(changed),
        ));
    hoverable(frame, move |d, t| {
        d.border_color(mix(mix(p.line, p.line2, t), p.focus_line, lit))
    })
    .into_any_element()
}

pub const SEE_WHAT_CHANGED: &str = "See what changed";

/// The documents of a session or a bot in its rail: a row each, a click on which opens it.
pub struct DocumentList {
    page: WeakEntity<SessionPage>,
    documents: Vec<Document>,
    rows: Listing<Document>,
    /// The one open.
    open: Option<String>,
    /// The bot whose rail it is: it says what to ask it for while it handed none.
    bot: Option<String>,
    /// When it was, as its rows last said it.
    now: u64,
    /// The menu of each row, by its document.
    menus: HashMap<String, Entity<Menu>>,
}

impl DocumentList {
    pub fn new(page: WeakEntity<SessionPage>) -> Self {
        Self {
            page,
            documents: Vec::new(),
            rows: Listing::default(),
            open: None,
            bot: None,
            now: crate::shell::now_ms(),
            menus: HashMap::new(),
        }
    }

    /// The menu of the row of `id`, made once.
    fn menu(&mut self, id: &str, cx: &mut Context<Self>) -> Entity<Menu> {
        let (page, document) = (self.page.clone(), id.to_owned());
        let made = self.menus.entry(id.to_owned()).or_insert_with(|| {
            cx.new(|cx| {
                let row = format!("rail-document-{document}");
                let remove = move |cx: &mut App| {
                    page.update(cx, |page, cx| page.ask_document_removal(&document, cx))
                        .ok();
                };
                crate::document_share::row_menu(&row, remove, cx).context()
            })
        });
        made.clone()
    }

    pub fn documents(&self) -> &[Document] {
        &self.documents
    }

    pub fn set(&mut self, documents: Vec<Document>, cx: &mut Context<Self>) {
        if self.documents != documents {
            self.documents = documents;
            self.now = crate::shell::now_ms();
            cx.notify();
        }
    }

    pub fn set_open(&mut self, open: Option<String>, cx: &mut Context<Self>) {
        if self.open != open {
            self.open = open;
            cx.notify();
        }
    }

    pub fn set_bot(&mut self, bot: &str, cx: &mut Context<Self>) {
        if self.bot.as_deref() != Some(bot) {
            self.bot = Some(bot.to_owned());
            cx.notify();
        }
    }

    /// The times ago are looked at: the rows are drawn again only when one says another.
    pub fn tick(&mut self, now: u64, cx: &mut Context<Self>) {
        let moved = |document: &Document| document.line(now) != document.line(self.now);
        if self.documents.iter().any(moved) {
            self.now = now;
            cx.notify();
        }
    }
}

impl Render for DocumentList {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let (at, reduce) = (cx.background_executor().now(), cx.reduce_motion());
        let ids: Vec<String> = self.documents.iter().map(|one| one.id.clone()).collect();
        self.menus.retain(|id, _| ids.contains(id));
        for id in &ids {
            self.menu(id, cx);
        }
        let named = |document: &Document| (document.id.clone(), document.clone());
        self.rows.sync(self.documents.iter().map(named), at, reduce);
        let now = self.now;
        let rows: Vec<AnyElement> = self
            .rows
            .rows()
            .map(|row| {
                let document = row.value;
                let chosen = self.open.as_ref() == Some(&document.id);
                let (page, id) = (self.page.clone(), document.id.clone());
                let title = SharedString::from(document.title.clone());
                let line = SharedString::from(document.line(now));
                let words = tipped_when_cut(
                    div()
                        .id(ElementId::Name(
                            format!("rail-document-{}-title", document.id).into(),
                        ))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_size(px(13.5))
                        .text_color(p.text)
                        .child(title.clone()),
                    title.clone(),
                    window,
                    cx,
                );
                let when = tipped_when_cut(
                    div()
                        .id(ElementId::Name(
                            format!("rail-document-{}-when", document.id).into(),
                        ))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .mono(12.)
                        .text_color(p.faint)
                        .child(changing(
                            row_line_id(&document.id),
                            line.clone(),
                            move |line| {
                                div()
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .child(line)
                                    .into_any_element()
                            },
                        )),
                    line.clone(),
                    window,
                    cx,
                );
                let drawn = div()
                    .id(row_id(&document.id))
                    .w_full()
                    .flex()
                    .items_start()
                    .gap(space::SM)
                    .px(space::SM)
                    .py(space::XS)
                    .rounded(px(7.))
                    .cursor_pointer()
                    .aria_label(format!("{title} · {line}"))
                    .aria_selected(chosen)
                    .presses(move |_, _, cx| {
                        page.update(cx, |page, cx| page.open_document(&id, Showing::Text, cx))
                            .ok();
                    })
                    .child(
                        div()
                            .flex_none()
                            .pt(space::XS)
                            .child(icon(Icon::Text).size(px(14.)).text_color(p.faint)),
                    )
                    .child(div().flex_1().min_w_0().child(words).child(when));
                // One removed folds away with no menu.
                let (drawn, lit) = match self.menus.get(&document.id) {
                    Some(menu) => with_menu(drawn, menu, window, cx),
                    None => (drawn, 0.),
                };
                let shown = selectable(drawn, chosen, move |d, hover, chosen| {
                    d.bg(mix(p.hover.opacity(hover.max(lit)), p.sel, chosen))
                });
                let item = format!("rail-document-{}-item", document.id);
                Item::new(ElementId::Name(item.into()), row.placement, shown).into_any_element()
            })
            .collect();
        let none = self.bot.clone().map(|bot| {
            presence(
                "rail-documents-none-shown",
                self.documents.is_empty(),
                EmptyLine::new(
                    NONE,
                    Icon::Text,
                    format!("No document yet. Ask {bot} for a summary, a plan or a note."),
                ),
            )
        });
        div()
            .id(LIST)
            .w_full()
            .flex()
            .flex_col()
            .children(none)
            .children(rows)
            .test_support()
    }
}

/// A toggle of a page's header that opens and closes what is at its right, filled while it is
/// open: `<id>` the toggle, its words after its icon.
pub(crate) fn panel_toggle(
    id: &'static str,
    said: SharedString,
    tip: &'static str,
    open: bool,
    on_click: impl Fn(&mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = palette(cx);
    let toggle = selectable(
        div()
            .id(id)
            .flex()
            .flex_none()
            .items_center()
            .gap(space::SM)
            .h(px(28.))
            .px(space::SM)
            .rounded(px(7.))
            .mono(12.)
            .cursor_pointer()
            .aria_label(format!("{tip}, {said}"))
            .aria_expanded(open)
            .presses(move |_, _, cx| on_click(cx))
            .child(icon(Icon::PanelRight).size(px(15.)).text_color(p.mute))
            .when(!said.is_empty(), |d| {
                d.child(changing(
                    ElementId::Name(format!("{id}-said").into()),
                    said,
                    |said| div().child(said).into_any_element(),
                ))
            }),
        open,
        move |d, hover, chosen| {
            d.bg(mix(p.hover.opacity(hover), p.sel, chosen))
                .text_color(mix(mix(p.mute, p.text, hover), p.text, chosen))
        },
    );
    gpui_design_system::tipped(
        div()
            .id(ElementId::Name(format!("{id}-tip").into()))
            .flex_none()
            .child(toggle),
        tip,
        28.,
        window,
        cx,
    )
    .into_any_element()
}

/// How long a mark on what is new stays before it fades.
pub(crate) const LIT: std::time::Duration = std::time::Duration::from_millis(2_200);

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_document_s_row_says_its_kind_and_when_it_changed() {
        let listed = json!({"documents": [{"id": "d1", "title": "Plan", "kind": "plan",
            "version": {"number": 2, "by": "user", "said": "1 changed", "at": 1_000}}, {}]});
        let found = Document::all(&listed);
        assert_eq!(found.len(), 1);
        assert!(!found[0].version.by_agent);
        assert_eq!(found[0].line(1_000), "Plan · now");
        assert_eq!(found[0].line(1_000 + 4 * 60_000), "Plan · 4m ago");
        assert_eq!(capital(""), "");
    }

    #[test]
    fn documents_read_by_pages_are_listed_the_last_changed_first() {
        let one = |id: &str, at: u64| {
            json!({"id": id, "title": id, "kind": "plan",
                "version": {"number": 1, "by": "agent", "said": "", "at": at}})
        };
        let listed = json!({"documents": [one("a", 5), one("b", 9), one("c", 7)]});
        let found = Document::all(&listed);
        let ids: Vec<&str> = found.iter().map(|document| document.id.as_str()).collect();
        assert_eq!(ids, ["b", "c", "a"]);
    }

    #[test]
    fn a_card_of_a_machine_that_says_no_line_has_none() {
        let handed = Handed::of(&json!({"document": "d1", "title": "Plan", "kind": "plan",
            "version": 3, "said": "The new date"}));
        assert_eq!(
            (handed.version, handed.line, handed.newer),
            (3, None, false)
        );
    }
}

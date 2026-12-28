//! Under Work: the documents of the project's closed sessions, of every machine that has it, the
//! last changed first (`docs/documents.md`). A click opens one on the page of its session; only its
//! menu removes one.

use std::collections::HashMap;

use gpui_design_system::{
    Icon, ListCard, ListRow, Listing, Menu, icon, palette, presence, section_label, space,
};
use gpui_kit::{
    AppContext as _, Context, ElementId, Entity, InteractiveElement, IntoElement, ParentElement,
    Pixels, Render, ScrollHandle, Styled, TestSupportExt as _, Window, div, px,
};

use crate::a11y::Told as _;
use crate::documents::{Document, ago, capital};

/// The heading, and the list under it.
pub const HEADING: &str = "Documents of closed sessions";
pub const SECTION: &str = "project-documents";
pub const LIST: &str = "project-documents-list";

/// How tall the list grows before it scrolls.
const TALL: Pixels = px(320.);

pub fn row_id(document: &str) -> ElementId {
    ElementId::Name(format!("project-document-{document}").into())
}

pub struct ClosedDocuments {
    shell: crate::commands::ShellOf,
    documents: Vec<Document>,
    rows: Listing<Document>,
    menus: HashMap<String, Entity<Menu>>,
    scroll: ScrollHandle,
    /// When it was, as its rows last said it.
    now: u64,
}

impl ClosedDocuments {
    pub(super) fn new(shell: crate::commands::ShellOf) -> Self {
        Self {
            shell,
            documents: Vec::new(),
            rows: Listing::default(),
            menus: HashMap::new(),
            scroll: ScrollHandle::new(),
            now: crate::shell::now_ms(),
        }
    }

    pub fn documents(&self) -> &[Document] {
        &self.documents
    }

    pub(crate) fn set(&mut self, documents: Vec<Document>, cx: &mut Context<Self>) {
        if self.documents == documents {
            return;
        }
        self.menus
            .retain(|id, _| documents.iter().any(|one| one.id == *id));
        for document in &documents {
            if self.menus.contains_key(&document.id) {
                continue;
            }
            let (this, id) = (cx.entity().downgrade(), document.id.clone());
            let menu = cx.new(|cx| {
                let row = format!("project-document-{id}");
                let remove = move |cx: &mut gpui_kit::App| {
                    this.update(cx, |this, cx| this.ask_removal(&id, cx)).ok();
                };
                crate::document_share::row_menu(&row, remove, cx)
            });
            self.menus.insert(document.id.clone(), menu);
        }
        self.documents = documents;
        self.now = crate::shell::now_ms();
        cx.notify();
    }

    fn ask_removal(&self, id: &str, cx: &mut Context<Self>) {
        if let Some(document) = self.documents.iter().find(|one| one.id == id).cloned() {
            self.shell
                .update(cx, |shell, cx| shell.ask_document_removal(document, cx))
                .ok();
        }
    }

    /// The times ago are looked at: the rows are drawn again only when one says another.
    pub(super) fn tick(&mut self, now: u64, cx: &mut Context<Self>) {
        let moved = |one: &Document| ago(now, one.version.at) != ago(self.now, one.version.at);
        if self.documents.iter().any(moved) {
            self.now = now;
            cx.notify();
        }
    }
}

impl Render for ClosedDocuments {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let (at, reduce) = (cx.background_executor().now(), cx.reduce_motion());
        let named = |document: &Document| (document.id.clone(), document.clone());
        self.rows.sync(self.documents.iter().map(named), at, reduce);
        let mut list = ListCard::new(LIST).scrolling(&self.scroll, TALL);
        for row in self.rows.rows() {
            let document = row.value;
            let (shell, id) = (self.shell.clone(), document.id.clone());
            let from = [Some(capital(&document.kind)), document.author.clone()];
            let on = document.machine.as_ref().map(|name| format!("on {name}"));
            let line: Vec<String> = from.into_iter().flatten().chain(on).collect();
            let mut drawn = ListRow::new(row_id(&document.id), document.title.clone())
                .leading(icon(Icon::Text).size(px(14.)).text_color(p.faint))
                .line(line.join(" · "))
                .meta(ago(self.now, document.version.at))
                .on_click(move |_, window, cx| {
                    shell
                        .update(cx, |shell, cx| shell.open_document(&id, window, cx))
                        .ok();
                });
            // One removed folds away with no menu.
            if let Some(menu) = self.menus.get(&document.id) {
                drawn = drawn.more(menu.clone());
            }
            let item = format!("project-document-{}-item", document.id);
            list = list.item(ElementId::Name(item.into()), row.placement, drawn);
        }
        presence(
            "project-documents-shown",
            !self.documents.is_empty(),
            div()
                .id(SECTION)
                .reads(HEADING)
                .pt(space::MD)
                .flex()
                .flex_col()
                .gap(space::SM)
                .child(section_label(HEADING, cx))
                .child(list)
                .test_support(),
        )
    }
}

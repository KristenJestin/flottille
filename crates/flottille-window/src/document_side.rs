//! At the right of a document (`docs/documents.md`, "In the window"): the outline of its text and
//! its versions. A view of its own, drawn again when one of them changes or another title is being
//! read, not at each line the text scrolls.

use std::sync::Arc;

use gpui_design_system::color::mix;
use gpui_design_system::{Item, Listing, palette, presence_of, selectable, space, tipped_when_cut};
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement, Render,
    SharedString, StatefulInteractiveElement as _, Styled, TestSupportExt as _, WeakEntity, Window,
    div, px,
};

use crate::a11y::Told as _;
use crate::document_page::{DocumentPage, TextTitle, title_row_id, version_id};
use crate::documents::{Version, ago};

/// What it says.
#[derive(Clone, Default)]
pub(crate) struct Said {
    /// The document: another one's rows are not the same rows.
    pub document: String,
    pub titles: Arc<[TextTitle]>,
    /// The title being read, by its block.
    pub reading: Option<usize>,
    pub versions: Arc<[Version]>,
    /// In their place, while its machine is off and has them alone.
    pub away: Option<SharedString>,
    /// The version whose changes are shown.
    pub chosen: Option<u64>,
    /// Who hands them: a bot's name.
    pub agent: SharedString,
}

impl Said {
    pub fn is(&self, other: &Said) -> bool {
        Arc::ptr_eq(&self.titles, &other.titles)
            && Arc::ptr_eq(&self.versions, &other.versions)
            && (&self.document, self.reading, self.chosen, &self.agent)
                == (&other.document, other.reading, other.chosen, &other.agent)
            && self.away == other.away
    }
}

/// The line in place of the versions.
pub const AWAY: &str = "document-versions-away";

pub(crate) struct DocumentSide {
    page: WeakEntity<DocumentPage>,
    said: Said,
    outline: Listing<TextTitle>,
    versions: Listing<Version>,
    outline_open: bool,
    versions_open: bool,
    /// When it was, as the versions last said it.
    now: u64,
}

impl DocumentSide {
    pub fn new(page: WeakEntity<DocumentPage>) -> Self {
        Self {
            page,
            said: Said::default(),
            outline: Listing::default().at_rest(),
            versions: Listing::default().at_rest(),
            outline_open: true,
            versions_open: true,
            now: crate::shell::now_ms(),
        }
    }

    pub fn said(&self) -> &Said {
        &self.said
    }

    pub fn says(&mut self, said: Said, cx: &mut Context<Self>) {
        if self.said.document != said.document {
            // It opens with its rows.
            self.outline = Listing::default().at_rest();
            self.versions = Listing::default().at_rest();
        }
        self.said = said;
        self.now = crate::shell::now_ms();
        cx.notify();
    }

    /// The times ago are looked at: it is drawn again only when a version says another.
    pub fn tick(&mut self, now: u64, cx: &mut Context<Self>) {
        let moved = |version: &Version| ago(now, version.at) != ago(self.now, version.at);
        if self.said.versions.iter().any(moved) {
            self.now = now;
            cx.notify();
        }
    }

    fn title(
        &self,
        (at, level, words): &TextTitle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        let (at, page) = (*at, self.page.clone());
        let reading = self.said.reading == Some(at);
        let name = ElementId::Name(format!("document-outline-{at}-words").into());
        let cut = tipped_when_cut(
            div()
                .id(name)
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_size(px(13.))
                .child(words.clone()),
            words.clone(),
            window,
            cx,
        );
        selectable(
            div()
                .id(title_row_id(at))
                .w_full()
                .pl(if *level > 2 { space::XL } else { space::SM })
                .pr(space::SM)
                .py(space::XS)
                .rounded(px(6.))
                .cursor_pointer()
                .aria_label(words.clone())
                .aria_selected(reading)
                .presses(move |_, _, cx| {
                    page.update(cx, |page, cx| page.go_to(at, cx)).ok();
                })
                .child(cut),
            reading,
            move |d, hover, chosen| {
                d.bg(mix(p.hover.opacity(hover), p.sel, chosen))
                    .text_color(mix(p.mute, p.text, hover.max(chosen)))
            },
        )
        .into_any_element()
    }

    fn version(&self, version: &Version, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let now = self.now;
        let (number, page) = (version.number, self.page.clone());
        let chosen = self.said.chosen == Some(number);
        let name = SharedString::from(format!("Version {number}"));
        let author = author(version, &self.said.agent);
        let by = SharedString::from(format!("{author} · {}", ago(now, version.at)));
        let said = SharedString::from(version.said.clone());
        selectable(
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
                    page.update(cx, |page, cx| page.show_version(number, cx))
                        .ok();
                })
                .child(div().text_size(px(13.5)).text_color(p.text).child(name))
                .child(div().text_size(px(12.5)).text_color(p.faint).child(by))
                .child(div().text_size(px(12.5)).text_color(p.faint).child(said)),
            chosen,
            move |d, hover, chosen| d.bg(mix(p.hover.opacity(hover), p.sel, chosen)),
        )
        .into_any_element()
    }
}

/// Whose a version is: the user's, or the one's who hands them.
pub(crate) fn author(version: &Version, agent: &SharedString) -> SharedString {
    match version.by_agent {
        true => agent.clone(),
        false => "You".into(),
    }
}

impl Render for DocumentSide {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (at, reduce) = (cx.background_executor().now(), cx.reduce_motion());
        // A title is the same row as long as its words are, wherever it goes.
        let mut seen = std::collections::HashMap::new();
        let titles = self.said.titles.iter().filter(|(_, level, _)| *level > 1);
        let titles = titles.map(|title| {
            let again = seen.entry(title.2.clone()).or_insert(0);
            *again += 1;
            (format!("{again}-{}", title.2), title.clone())
        });
        self.outline.sync(titles, at, reduce);
        let versions = self.said.versions.iter().rev();
        let versions = versions.map(|version| (version.number.to_string(), version.clone()));
        self.versions.sync(versions, at, reduce);

        let outline: Vec<AnyElement> = (self.outline.rows())
            .map(|row| {
                let id = ElementId::Name(format!("document-outline-row-{}", row.key).into());
                let shown = self.title(row.value, window, cx);
                Item::new(id, row.placement, shown).into_any_element()
            })
            .collect();
        let versions: Vec<AnyElement> = (self.versions.rows())
            .map(|row| {
                let id = ElementId::Name(format!("document-version-row-{}", row.key).into());
                Item::new(id, row.placement, self.version(row.value, cx)).into_any_element()
            })
            .collect();
        let ink = palette(cx).faint;
        let away = presence_of(
            "document-versions-away-shown",
            self.said.away.clone(),
            move |line| {
                div()
                    .id(AWAY)
                    .px(space::SM)
                    .py(space::XS)
                    .text_size(px(12.5))
                    .text_color(ink)
                    .reads(line.clone())
                    .child(line)
                    .test_support()
                    .into_any_element()
            },
        );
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
                    crate::runs::rail_fold(me.clone(), |side: &mut Self, open| {
                        side.outline_open = open
                    }),
                )
                .children(outline),
            )
            .child(
                gpui_design_system::Group::new(
                    "document-versions-heading",
                    "Versions",
                    self.said.versions.len(),
                )
                .kept()
                .header_height(px(32.))
                .open(self.versions_open)
                .on_toggle(crate::runs::rail_fold(me, |side: &mut Self, open| {
                    side.versions_open = open
                }))
                .child(away)
                .children(versions),
            )
    }
}

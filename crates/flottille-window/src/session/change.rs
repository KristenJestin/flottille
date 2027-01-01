//! What a session changed, file by file, beside its talk: one file, or all of them. It is made of
//! the edits the talk knows; what a command changed is not in them, and it says so.

use crate::a11y::Told as _;
use crate::design::{self, Scale as _, steps};
use std::collections::HashSet;

use gpui_design_system::motion::PANEL;
use gpui_design_system::{
    Button, Icon, Item, Listing, TextStep, changing, fade, icon, palette, path_line, presence,
    space,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement as _, Render, ScrollHandle, SharedString, Size, StatefulInteractiveElement as _,
    Styled as _, TestSupportExt as _, WeakEntity, Window, div, px,
};

use super::SessionPage;
use super::column::stands_beside;
use super::edit::Edit;
use super::row::steps::{Line, counted};
use crate::conversation::FileChange;
use crate::design::list::BETWEEN;
use crate::sentences::{say, say_count};

/// The files a session changed.
pub struct ChangeView {
    page: WeakEntity<SessionPage>,
    files: Listing<File>,
    /// What it was made from: the talk, and how many edits it knew.
    seen: Option<(String, usize)>,
    /// Older events than those read remain: there may be changes in them.
    earlier: bool,
    /// The files that are open, by their path.
    open: HashSet<String>,
    /// The file to bring in sight, once it is drawn.
    wanted: Option<String>,
    scroll: ScrollHandle,
    focus: gpui_kit::FocusHandle,
    /// It is on a raised ground: its drawer's, or a session's panel.
    raised: bool,
}

/// A file, its edits ready to be drawn.
#[derive(Clone, Debug, PartialEq)]
struct File {
    edits: Vec<Edit>,
    added: usize,
    removed: usize,
}

impl File {
    fn of(change: &FileChange) -> Self {
        let (added, removed) = change.counts();
        Self {
            edits: (change.edits.iter())
                .map(|lines| Edit::new(lines.clone(), &change.path))
                .collect(),
            added,
            removed,
        }
    }
}

impl ChangeView {
    pub(super) fn new(page: WeakEntity<SessionPage>, cx: &mut Context<Self>) -> Self {
        Self {
            page,
            files: Listing::default().at_rest(),
            seen: None,
            earlier: false,
            open: HashSet::new(),
            wanted: None,
            scroll: ScrollHandle::new(),
            focus: cx.focus_handle(),
            raised: false,
        }
    }

    /// The paths of its files, in order.
    pub fn paths(&self) -> Vec<String> {
        let rows = self.files.rows().filter(|row| !row.placement.is_gone());
        rows.map(|row| row.key.to_owned()).collect()
    }

    /// Shows `path` alone, in sight.
    fn show(&mut self, path: &str, cx: &mut Context<Self>) {
        self.open = HashSet::from([path.to_owned()]);
        self.wanted = Some(path.to_owned());
        cx.notify();
    }

    fn all_open(&self) -> bool {
        self.paths().iter().all(|path| self.open.contains(path))
    }

    /// Opens every file, or folds them all.
    fn turn_all(&mut self, cx: &mut Context<Self>) {
        self.open = match self.all_open() {
            true => HashSet::new(),
            false => self.paths().into_iter().collect(),
        };
        cx.notify();
    }

    fn header(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let p = palette(cx);
        let files: Vec<_> = (self.files.rows())
            .filter(|row| !row.placement.is_gone())
            .map(|row| (row.value.added, row.value.removed))
            .collect();
        let count = files.len();
        let (added, removed) = (files.iter()).fold((0, 0), |(more, less), (added, removed)| {
            (more + added, less + removed)
        });
        let said = SharedString::from(say_count!("steps.change.files", count as u64));
        let all = match self.all_open() {
            true => say!("steps.change.close_all"),
            false => say!("steps.change.open_all"),
        };
        let (view, page) = (cx.entity().downgrade(), self.page.clone());
        div()
            .flex_none()
            .h(design::HEADER)
            .pl(space::XL)
            .pr(space::MD)
            .flex()
            .items_center()
            .gap(space::MD)
            .child(
                div()
                    .id("change-title")
                    .flex_none()
                    .text_heading()
                    .reads(say!("steps.change.title"))
                    .child(say!("steps.change.title"))
                    .test_support(),
            )
            .child(changing("change-count", said, move |said| {
                div()
                    .id("change-files")
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_detail()
                    .text_color(p.mute)
                    .reads(said.clone())
                    .child(said)
                    .test_support()
                    .into_any_element()
            }))
            .child(counted("change-lines".into(), added, removed, cx))
            .child(div().flex_1())
            .when(count > 1, |d| {
                d.child(changing("change-all-said", all, move |all| {
                    Button::quiet("change-all", all)
                        .on_click(move |_, _, cx| {
                            view.update(cx, |view, cx| view.turn_all(cx)).ok();
                        })
                        .into_any_element()
                }))
            })
            .child(
                Button::icon("change-close", Icon::Close, say!("steps.change.close")).on_click(
                    move |_, _, cx| {
                        page.update(cx, |page, cx| page.show_change(false, cx)).ok();
                    },
                ),
            )
    }

    fn file(
        &self,
        path: &str,
        file: &File,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        let name = format!("change-{path}");
        let id = |part: &str| ElementId::Name(format!("{name}-{part}").into());
        let open = self.open.contains(path);
        let words = path_line(
            id("path"),
            path,
            design::size_of(TextStep::Code),
            window,
            cx,
        )
        .into_any_element();
        let body = div()
            .flex()
            .flex_col()
            .children(file.edits.iter().enumerate().map(|(n, edit)| {
                // Where each edit is in its file is not known: a rule parts them.
                div()
                    .when(n > 0, |d| d.border_t_1().border_color(p.line))
                    .child(edit.drawn(&match n {
                        0 => name.clone(),
                        n => format!("{name}-{n}"),
                    }))
            }));
        let (view, turned) = (cx.entity().downgrade(), path.to_owned());
        let press = move |_: &mut Window, cx: &mut gpui_kit::App| {
            view.update(cx, |view, cx| {
                if !view.open.remove(&turned) {
                    view.open.insert(turned.clone());
                }
                cx.notify();
            })
            .ok();
        };
        let (copy, copied) = (id("copy"), path.to_owned());
        let ground = match self.raised {
            true => design::on_raised(p).card,
            false => p.card,
        };
        let line = Line {
            id: name.clone(),
            toggle: id("toggle"),
            label: SharedString::from(path.to_owned()),
            lead: icon(Icon::File)
                .size(steps::ICON)
                .text_color(p.faint)
                .into_any_element(),
            words,
            actions: Some((
                1,
                Box::new(move || vec![super::row::copy_path(copy, &copied)]),
            )),
            ends: vec![counted(id("count"), file.added, file.removed, cx)],
            opens: true,
            open,
        };
        line.drawn(Vec::new(), body, press, ground, window, cx)
    }
}

impl Render for ChangeView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::timings::built::<Self>(cx);
        let p = palette(cx);
        let files: Vec<_> = (self.files.rows())
            .map(|row| (row.key.to_owned(), row.value.clone(), row.placement))
            .collect();
        if let Some(wanted) = self.wanted.take()
            && let Some(at) = files.iter().position(|(path, ..)| *path == wanted)
        {
            self.scroll.scroll_to_item(at);
        }
        let rows: Vec<AnyElement> = files
            .iter()
            .map(|(path, file, placement)| {
                Item::new(
                    ElementId::Name(format!("change-{path}-item").into()),
                    *placement,
                    self.file(path, file, window, cx),
                )
                .gap(BETWEEN)
                .into_any_element()
            })
            .collect();
        let page = self.page.clone();
        let note = |said: &'static str, id: &'static str| {
            div()
                .id(id)
                .text_detail()
                .text_color(p.faint)
                .reads(said)
                .child(said)
                .test_support()
        };
        let earlier = div()
            .flex()
            .flex_col()
            .items_start()
            .gap(space::XS)
            .child(note(say!("steps.change.earlier"), "change-earlier"))
            .child(
                Button::quiet("change-show-earlier", say!("steps.change.show_earlier")).on_click(
                    move |_, _, cx| {
                        page.update(cx, |page, cx| page.show_earlier(cx)).ok();
                    },
                ),
            );
        div()
            .id("change")
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    this.page
                        .update(cx, |page, cx| page.show_change(false, cx))
                        .ok();
                }
            }))
            .flex()
            .flex_col()
            .child(self.header(cx))
            .child(
                div()
                    .id("change-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .px(space::MD)
                    .flex()
                    .flex_col()
                    .gap(BETWEEN)
                    .children(rows),
            )
            .child(
                div()
                    .flex_none()
                    .px(space::XL)
                    .py(space::MD)
                    .flex()
                    .flex_col()
                    .child(note(say!("steps.change.commands"), "change-commands"))
                    .child(presence("change-earlier-fold", self.earlier, earlier).space(space::SM)),
            )
            .test_support()
    }
}

impl SessionPage {
    /// Shows what the session changed beside its talk: the file `path` alone, or as it was left.
    pub fn open_change(&mut self, path: Option<&str>, cx: &mut Context<Self>) {
        crate::timings::opened("panel", cx);
        self.show_change(true, cx);
        if let Some(path) = path {
            self.change.update(cx, |view, cx| view.show(path, cx));
        }
    }

    /// Shows what it changed, or puts it away.
    pub(super) fn show_change(&mut self, shown: bool, cx: &mut Context<Self>) {
        if self.change_open == shown {
            return;
        }
        self.change_open = shown;
        self.sync_change(cx);
        self.place_change(cx);
        cx.notify();
    }

    /// What it changed, when it is shown.
    pub fn change(&self) -> Option<&gpui_kit::Entity<ChangeView>> {
        self.change_open.then_some(&self.change)
    }

    /// Whether what it changed stands beside the talk, which keeps its room; else it is over it.
    pub(super) fn change_beside(&self) -> bool {
        self.bot.is_none()
            && self
                .sheet
                .is_some_and(|sheet: Size<_>| stands_beside(sheet.width))
    }

    /// The drawer holds it where there is no room beside the talk.
    pub(super) fn place_change(&mut self, cx: &mut Context<Self>) {
        let over = self.change_open && !self.change_beside();
        self.change_drawer
            .update(cx, |drawer, cx| match (over, drawer.is_open()) {
                (true, false) => drawer.open(cx),
                (false, true) => drawer.close(cx),
                _ => {}
            });
    }

    /// The drawer was closed by itself: Escape, a page left.
    pub(super) fn change_drawer_closed(&mut self, cx: &mut Context<Self>) {
        // It closes too as the change goes beside the talk.
        if !self.change_beside() {
            self.show_change(false, cx);
        }
    }

    /// The talk may know more edits: the files follow while they are shown.
    pub(super) fn sync_change(&mut self, cx: &mut Context<Self>) {
        if !self.change_open {
            return;
        }
        let talk = self.conversation.read(cx);
        let (seen, earlier) = ((talk.id.clone(), talk.model.edited()), talk.has_earlier());
        let view = self.change.read(cx);
        // The drawer's ground is raised, as a session's panel is.
        let raised = self.over.is_some() || !self.change_beside();
        if view.seen.as_ref() == Some(&seen) && (view.earlier, view.raised) == (earlier, raised) {
            return;
        }
        let files: Vec<_> = (talk.model.changes().iter())
            .map(|change| (change.path.clone(), File::of(change)))
            .collect();
        let (now, reduce) = (cx.background_executor().now(), cx.reduce_motion());
        self.change.update(cx, |view, cx| {
            // Another talk's files are not its own that went.
            if view.seen.as_ref().is_none_or(|(id, _)| *id != seen.0) {
                view.files = Listing::default().at_rest();
                view.open.clear();
            }
            view.files.sync(files, now, reduce);
            view.seen = Some(seen);
            (view.earlier, view.raised) = (earlier, raised);
            cx.notify();
        });
    }

    /// The talk, then what the session changed or its rail at its right: one gives its room to
    /// the other as it opens.
    pub(super) fn with_change(
        &self,
        talk: impl IntoElement,
        rail: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        let open = self.change_open && self.change_beside();
        let shown = fade("session-change-open", open, PANEL, window, cx);
        let side = |d: gpui_kit::Stateful<gpui_kit::Div>| {
            d.flex_none()
                .h_full()
                .overflow_hidden()
                .bg(p.side)
                .border_color(p.line)
        };
        div()
            .size_full()
            .flex()
            .child(talk)
            .when(rail && shown < 1., |d| {
                let wide = px(super::RAIL);
                d.child(
                    side(div().id("session-rail"))
                        .w(wide * (1. - shown))
                        .border_l_1()
                        .child(
                            div()
                                .w(wide - design::list::BORDER)
                                .h_full()
                                .opacity(1. - shown)
                                .child(self.rail.clone()),
                        )
                        .test_support(),
                )
            })
            .when(shown > 0., |d| {
                d.child(
                    side(div().id("session-change"))
                        .w(design::CHANGE * shown)
                        .border_l_1()
                        .child(
                            div()
                                .w(design::CHANGE - design::list::BORDER)
                                .h_full()
                                .opacity(shown)
                                .child(self.change.clone()),
                        )
                        .test_support(),
                )
            })
            .into_any_element()
    }
}

//! What a local service says, opened at the right of the settings: its lines as they come, a
//! field that finds in them, and the end, which is followed until the user goes up to read. The
//! page that opens it reads the output ([`super::ServicesPage`]); lines that did not change ask
//! for no frame.
//!
//! What moves: a line that arrives unfolds, "To the end" fades in as the user leaves the end.

use gpui_design_system::motion::PANEL;
use gpui_design_system::{
    Button, Icon, Item, Listing, Palette, SearchField, Toast, fade, follow_theme, palette, space,
    toast,
};
use gpui_kit::base::input::{InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, ElementId, Entity, HighlightStyle, InteractiveElement,
    IntoElement, ParentElement, Pixels, Render, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, StyledText, Subscription, TestSupportExt as _, WeakEntity,
    Window, div, px,
};

use super::ServicesPage;
use crate::a11y::Told as _;
use crate::design::Scale as _;
use crate::runs::{CommandOutput, coloured_words, slid};
use crate::sentences::{say, say_count};

/// How far from the end the lines still count as at the end.
const NEAR_THE_END: Pixels = px(30.);

/// The lines a service said, and what is looked for in them.
pub struct Said {
    page: WeakEntity<ServicesPage>,
    /// The service, as its row names it.
    name: SharedString,
    run: Option<String>,
    shown: Option<CommandOutput>,
    /// The number of the first line shown, counted from the first one read: the daemon gives the
    /// last ones only.
    first: usize,
    /// How many lines there were when it was first read: the ones after it unfold.
    opened: usize,
    arrivals: Listing<String>,
    find: Entity<InputState>,
    query: String,
    _typed: Subscription,
    scroll: ScrollHandle,
}

impl Said {
    pub(super) fn new(
        page: WeakEntity<ServicesPage>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let find = cx.new(|cx| {
            let mut field = InputState::new(window, cx);
            follow_theme(&mut field, cx);
            field
        });
        let _typed = cx.subscribe(&find, |this, find, event, cx| {
            if matches!(event, InputEvent::Change) {
                let query = find.read(cx).value().trim().to_ascii_lowercase();
                if query != this.query {
                    this.query = query;
                    this.scroll.scroll_to_bottom();
                    cx.notify();
                }
            }
        });
        Self {
            page,
            name: SharedString::default(),
            run: None,
            shown: None,
            first: 0,
            opened: 0,
            arrivals: Listing::default(),
            find,
            query: String::new(),
            _typed,
            scroll: ScrollHandle::new(),
        }
    }

    /// Opens on the `run` of the service `name`: nothing is looked for yet.
    pub(super) fn open(
        &mut self,
        name: &str,
        run: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.name = name.to_owned().into();
        self.run = Some(run.to_owned());
        self.forget_lines();
        self.query.clear();
        self.find
            .update(cx, |find, cx| find.set_value("", window, cx));
        cx.notify();
    }

    /// The service was started again: what the new run says takes the place of what the last did.
    pub(super) fn follow(&mut self, run: &str, cx: &mut Context<Self>) {
        if self.run.as_deref() != Some(run) {
            self.run = Some(run.to_owned());
            self.forget_lines();
            cx.notify();
        }
    }

    fn forget_lines(&mut self) {
        self.shown = None;
        self.first = 0;
        self.opened = 0;
        self.arrivals = Listing::default();
        self.scroll = ScrollHandle::new();
    }

    /// Whether `output` says something this does not show yet.
    pub(super) fn takes(&self, output: &CommandOutput) -> bool {
        self.run.as_deref() == Some(output.row.run.as_str())
            && self
                .shown
                .as_ref()
                .is_none_or(|shown| shown.lines != output.lines || shown.earlier != output.earlier)
    }

    /// The lines as the daemon gives them now. The end is followed only by who is at the end.
    pub(super) fn set(&mut self, output: CommandOutput, cx: &mut Context<Self>) {
        let at_end = self.is_at_end();
        match &self.shown {
            None => self.opened = output.lines.len(),
            Some(before) => self.first += slid(&before.lines, &output.lines),
        }
        self.shown = Some(output);
        if at_end {
            self.scroll.scroll_to_bottom();
        }
        cx.notify();
    }

    fn is_at_end(&self) -> bool {
        self.shown.is_none() || self.scroll.offset().y <= NEAR_THE_END - self.scroll.max_offset().y
    }

    /// The lines without their colours, each with its number.
    fn lines(&self) -> impl Iterator<Item = (usize, &String)> {
        let lines = self.shown.iter().flat_map(|shown| &shown.lines);
        lines.enumerate().map(|(at, line)| (self.first + at, line))
    }

    /// The line `n`, on as many lines as it needs, what is looked for in it brought out.
    fn line(&self, n: usize, text: &str, p: &Palette) -> AnyElement {
        let line = |said: SharedString| {
            div()
                .id(ElementId::Name(format!("service-said-line-{n}").into()))
                .w_full()
                .flex_none()
                .mono_small()
                .text_color(p.mute)
                .reads(said)
        };
        if self.query.is_empty() {
            let (plain, words) = coloured_words(text, p);
            return line(plain).child(words).test_support().into_any_element();
        }
        let plain = flottille_core::ansi::strip(text);
        let mark = HighlightStyle {
            color: Some(p.text),
            background_color: Some(p.run.opacity(0.28)),
            ..HighlightStyle::default()
        };
        let marks: Vec<_> = (plain.to_ascii_lowercase().match_indices(&self.query))
            .map(|(at, found)| (at..at + found.len(), mark))
            .collect();
        let said = SharedString::from(plain);
        line(said.clone())
            .child(StyledText::new(said).with_highlights(marks))
            .test_support()
            .into_any_element()
    }

    /// The lines drawn: those that hold what is looked for, or all of them.
    fn drawn(&mut self, p: &Palette, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if !self.query.is_empty() {
            return self
                .lines()
                .filter(|(_, line)| self.holds(line))
                .map(|(n, line)| self.line(n, line, p))
                .collect();
        }
        let opened = self.opened;
        let arrived: Vec<(String, String)> = self
            .lines()
            .filter(|(n, _)| *n >= opened)
            .map(|(n, line)| (n.to_string(), line.clone()))
            .collect();
        let (now, reduce) = (cx.background_executor().now(), cx.reduce_motion());
        self.arrivals.sync(arrived, now, reduce);
        let there = self
            .lines()
            .filter(|(n, _)| *n < opened)
            .map(|(n, line)| self.line(n, line, p));
        let arrived = self.arrivals.rows().map(|row| {
            let n = row.key.parse().unwrap_or_default();
            Item::new(
                ElementId::Name(format!("service-said-item-{n}").into()),
                row.placement,
                self.line(n, row.value, p),
            )
            .into_any_element()
        });
        there.chain(arrived).collect()
    }

    fn holds(&self, line: &str) -> bool {
        flottille_core::ansi::strip(line)
            .to_ascii_lowercase()
            .contains(&self.query)
    }

    fn header(&self, p: &Palette) -> impl IntoElement + use<> {
        let page = self.page.clone();
        let title = say!("settings.subjects.services.said.title", name = self.name);
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(space::MD)
            .pl(space::XL)
            .pr(space::MD)
            .py(space::MD)
            .child(
                div()
                    .id("service-said-title")
                    .reads(SharedString::from(title.clone()))
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_heading()
                    .text_color(p.text)
                    .child(SharedString::from(title))
                    .test_support(),
            )
            .child(
                Button::icon(
                    "service-said-close",
                    Icon::Close,
                    say!("settings.subjects.services.said.close"),
                )
                .on_click(move |_, _, cx| {
                    page.update(cx, |page, cx| page.close_said(cx)).ok();
                }),
            )
    }
}

impl Render for Said {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let all = self.lines().count();
        let lines = self.drawn(&p, cx);
        let count = match self.query.is_empty() {
            true => say_count!("settings.subjects.services.said.lines", all as u64),
            false => say_count!(
                "settings.subjects.services.said.found",
                all as u64,
                found = lines.len()
            ),
        };
        let nothing = match (&self.shown, all, lines.is_empty()) {
            (None, ..) => Some(say!("settings.subjects.services.said.reading")),
            (_, 0, _) => Some(say!("settings.subjects.services.said.none")),
            (_, _, true) => Some(say!("settings.subjects.services.said.not_said")),
            _ => None,
        };
        let earlier = (self.shown.as_ref())
            .filter(|shown| shown.earlier)
            .map(|_| say!("settings.subjects.services.said.earlier"));
        let quiet = |id: &'static str, said: SharedString| {
            div()
                .id(id)
                .reads(said.clone())
                .flex_none()
                .text_detail()
                .text_color(p.faint)
                .child(said)
                .test_support()
        };
        let copied = (self.lines())
            .map(|(_, line)| flottille_core::ansi::strip(line))
            .collect::<Vec<_>>()
            .join("\n");
        let find = say!("settings.subjects.services.said.find");
        let top =
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap(space::MD)
                .pl(space::XL)
                .pr(space::MD)
                .pb(space::SM)
                .child(div().flex_1().min_w_0().child(
                    SearchField::new("service-said-find", &self.find, find).placeholder(find),
                ))
                .child(quiet("service-said-count", count.into()))
                .child(
                    Button::icon(
                        "service-said-copy",
                        Icon::Copy,
                        say!("settings.subjects.services.said.copy"),
                    )
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(copied.clone()));
                        toast(
                            Toast::success(say!("settings.subjects.services.said.copied")),
                            cx,
                        );
                    }),
                );
        let away = fade("service-said-away", !self.is_at_end(), PANEL, window, cx);
        let to_end = (away > 0.).then(|| {
            div()
                .absolute()
                .bottom(space::LG)
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .opacity(away)
                .child(
                    Button::secondary(
                        "service-said-end",
                        say!("settings.subjects.services.said.to_end"),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.scroll.scroll_to_bottom();
                        cx.notify();
                    })),
                )
        });
        div()
            .id("service-said")
            .size_full()
            .flex()
            .flex_col()
            .child(self.header(&p))
            .child(top)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .border_t_1()
                    .border_color(p.line)
                    .child(
                        div()
                            .id("service-said-lines")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .flex()
                            .flex_col()
                            .px(space::XL)
                            .py(space::SM)
                            .when_some(earlier, |d, said| {
                                d.child(quiet("service-said-earlier", said.into()))
                            })
                            .children(lines)
                            .when_some(nothing, |d, said| {
                                d.child(quiet("service-said-nothing", said.into()))
                            })
                            .test_support(),
                    )
                    .children(to_end),
            )
            .test_support()
    }
}

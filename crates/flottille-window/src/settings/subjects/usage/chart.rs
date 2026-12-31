//! The chart of the usage: a bar for each hour, day or week, which is a button that says its date
//! and its figure. The kit's chart is a drawing with a tooltip, whose bars are neither pressed nor
//! read one by one: this one is drawn here, with rectangles.
//!
//! It is one stop of the Tab key: the arrows go from a bar to the next that has something, Home and
//! End to the first and the last, Enter goes in. It is a view of its own, so that the pointer over
//! it draws nothing else again. With more bars than the page is wide it scrolls, from the latest,
//! and draws those in sight alone.

use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use gpui_design_system::motion::{COVER, HOVER, Motion, PANEL};
use gpui_design_system::{Afloat, Type as _, fade, palette, space};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent,
    MouseMoveEvent, ParentElement, Render, Role, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, Subscription, TestSupportExt as _, Window, div, point, px,
    relative,
};

use super::figures::{Bar, Grain, Spot, is_said, scale, tokens};
use crate::a11y::Told as _;
use crate::design::{self, Scale as _, radius, step};
use crate::sentences::say;

/// The height of the tallest bar, and of what is under the bars.
const HEIGHT: f32 = 150.;
const WORDS: f32 = 26.;
/// What the figures of the scale take at the right.
const SCALE: f32 = 40.;
/// The widest a bar is.
const WIDEST: f32 = 24.;
/// Past so many bars each is a line; and the least one takes then, which makes the chart scroll.
const MANY: usize = 100;
const LEAST: f32 = 3.5;
/// How much later than the first the last bar starts to grow, in shares of the growth.
const STAGGER: f32 = 0.4;

type OnGo = Rc<dyn Fn(Spot, &mut Window, &mut App)>;

pub struct Chart {
    /// What a screen reader is told of the whole.
    name: SharedString,
    grain: Grain,
    bars: Vec<Bar>,
    /// The figure at the top of the scale, and the step between two.
    top: f64,
    step: f64,
    /// The hour one is in.
    chosen: Option<Spot>,
    /// The bar the keys are on.
    at: usize,
    pointed: Option<usize>,
    /// The bar whose words are shown, or were last: they fade out.
    told: usize,
    grown: Motion,
    focus: FocusHandle,
    /// It is drawn again as the keyboard comes and goes.
    _focused: Vec<Subscription>,
    scroll: ScrollHandle,
    /// It is to be scrolled to the latest bar.
    to_end: bool,
    on_go: OnGo,
}

impl Chart {
    pub fn new(
        on_go: impl Fn(Spot, &mut Window, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            name: SharedString::default(),
            grain: Grain::Day,
            bars: Vec::new(),
            top: 1.,
            step: 1.,
            chosen: None,
            at: 0,
            pointed: None,
            told: 0,
            grown: Motion::settled(1.),
            focus: cx.focus_handle().tab_stop(true),
            _focused: Vec::new(),
            scroll: ScrollHandle::new(),
            to_end: false,
            on_go: Rc::new(on_go),
        }
    }

    /// Other bars grow in; the same ones with another figure, or another chosen, stay.
    pub fn set(
        &mut self,
        name: String,
        grain: Grain,
        bars: Vec<Bar>,
        chosen: Option<Spot>,
        cx: &mut Context<Self>,
    ) {
        let spots = |bars: &[Bar]| bars.iter().map(|bar| bar.spot).collect::<Vec<_>>();
        if spots(&self.bars) != spots(&bars) {
            let now = cx.background_executor().now();
            let long = COVER + Duration::from_secs_f32(COVER.as_secs_f32() * STAGGER);
            self.grown
                .play(0., 1., Duration::ZERO, long, now, cx.reduce_motion());
            self.at = (bars.iter().rposition(|bar| bar.weighted > 0.)).unwrap_or_default();
            self.pointed = None;
            self.told = self.at;
            self.to_end = true;
        }
        let most = bars.iter().map(|bar| bar.weighted).fold(0., f64::max);
        (self.top, self.step) = scale(most);
        self.name = name.into();
        self.grain = grain;
        self.bars = bars;
        if let Some(at) = chosen.and_then(|spot| self.bars.iter().position(|bar| bar.spot == spot))
        {
            self.at = at;
        }
        self.chosen = chosen;
        cx.notify();
    }

    pub fn bars(&self) -> &[Bar] {
        &self.bars
    }

    fn cell(&self) -> f32 {
        let wide = match f32::from(self.scroll.bounds().size.width) {
            // Not laid out yet.
            wide if wide <= 0. => 600.,
            wide => wide,
        };
        let count = self.bars.len().max(1) as f32;
        match self.bars.len() > MANY {
            true => (wide / count).max(LEAST),
            false => wide / count,
        }
    }

    /// The bars drawn: all, or those in sight and as many on each side.
    fn drawn(&self) -> Range<usize> {
        let count = self.bars.len();
        if count <= MANY {
            return 0..count;
        }
        let cell = self.cell();
        let view = f32::from(self.scroll.bounds().size.width).max(600.);
        let most = (cell * count as f32 - view).max(0.);
        let left = match self.to_end {
            true => most,
            false => (-f32::from(self.scroll.offset().x)).clamp(0., most),
        };
        let first = ((left - view) / cell).max(0.) as usize;
        let last = ((left + 2. * view) / cell).ceil() as usize;
        first..last.min(count)
    }

    fn moved(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let bounds = self.scroll.bounds();
        let left = f32::from(event.position.x - bounds.left() - self.scroll.offset().x);
        let below = f32::from(event.position.y - bounds.top()) > HEIGHT;
        let at = (left / self.cell()).max(0.) as usize;
        let on = self.bars.get(at).filter(|bar| bar.weighted > 0. && !below);
        self.point(on.is_some().then_some(at), cx);
    }

    fn point(&mut self, at: Option<usize>, cx: &mut Context<Self>) {
        if self.pointed != at {
            self.pointed = at;
            cx.notify();
        }
    }

    fn pressed(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.modifiers.modified() {
            return;
        }
        let has = |bar: &Bar| bar.weighted > 0.;
        let bars = &self.bars;
        let to = match event.keystroke.key.as_str() {
            "left" => bars[..self.at.min(bars.len())].iter().rposition(has),
            "right" => (bars.iter().skip(self.at + 1).position(has)).map(|by| self.at + 1 + by),
            "home" => bars.iter().position(has),
            "end" => bars.iter().rposition(has),
            "enter" | "space" => {
                cx.stop_propagation();
                if let Some(bar) = bars.get(self.at).filter(|bar| has(bar)) {
                    let (spot, on_go) = (bar.spot, self.on_go.clone());
                    cx.defer_in(window, move |_, window, cx| on_go(spot, window, cx));
                }
                return;
            }
            _ => return,
        };
        cx.stop_propagation();
        let Some(at) = to else { return };
        self.at = at;
        self.pointed = None;
        self.bring(at);
        cx.notify();
    }

    /// Brings the bar `at` in sight.
    fn bring(&self, at: usize) {
        if self.bars.len() <= MANY {
            return;
        }
        let (cell, offset) = (self.cell(), self.scroll.offset());
        let view = f32::from(self.scroll.bounds().size.width);
        let (from, to) = (at as f32 * cell, (at + 1) as f32 * cell);
        let left = -f32::from(offset.x);
        let left = left.min(from).max(to - view);
        self.scroll.set_offset(point(px(-left), offset.y));
    }

    /// Where a bar is across what holds them all.
    fn across(&self, at: usize) -> f32 {
        at as f32 / self.bars.len().max(1) as f32
    }

    fn bar(&self, at: usize, lit: bool, dim: f32, window: &mut Window, cx: &mut App) -> AnyElement {
        let p = palette(cx);
        let bar = &self.bars[at];
        let id = format!("used-bar-{}", bar.key);
        let many = self.bars.len() > MANY;
        let part = |name: &str| SharedString::from(format!("{id}-{name}"));
        let lit = fade(part("lit"), lit, HOVER, window, cx);
        let chosen = self.chosen == Some(bar.spot);
        let kept = fade(
            part("kept"),
            chosen || self.chosen.is_none(),
            PANEL,
            window,
            cx,
        );
        let seen = (1. - 0.65 * (1. - kept)).max(lit) * (1. - 0.55 * dim * (1. - lit));
        // The last ones grow a little after the first.
        let now = cx.background_executor().now();
        let grown = (self.grown.value(now) * (1. + STAGGER) - STAGGER * self.across(at)).min(1.);
        let share = (bar.weighted / self.top) as f32 * grown.max(0.);
        let tall = match bar.weighted > 0. {
            true => (HEIGHT * share).max(1.),
            false => 0.,
        };
        let column = div()
            .id(SharedString::from(id.clone()))
            .absolute()
            .top_0()
            .left(relative(self.across(at)))
            .w(relative(1. / self.bars.len() as f32))
            .h(px(HEIGHT))
            .flex()
            .items_end()
            .justify_center()
            .when(!many, |d| d.px(step::HAIR))
            .when(many && bar.opens_day, |d| {
                d.border_l_1().border_color(p.line)
            })
            .child(
                div()
                    .w_full()
                    .max_w(px(WIDEST))
                    .h(px(tall))
                    .rounded_t(match many {
                        true => step::HAIR,
                        false => radius::SMALL,
                    })
                    .when(many, |d| d.w(relative(0.75)))
                    .bg(p.acc)
                    .opacity(seen),
            );
        if bar.weighted <= 0. {
            return column.into_any_element();
        }
        let said = say!(
            "settings.subjects.usage.chart.bar",
            name = bar.name,
            tokens = tokens(bar.weighted)
        );
        let (spot, on_go) = (bar.spot, self.on_go.clone());
        column
            .cursor_pointer()
            .presses(move |_, window, cx| on_go(spot, window, cx))
            .aria_label(said)
            .aria_selected(chosen)
            .when(at == self.at && self.focus.is_focused(window), |d| {
                d.aria_active_descendant()
            })
            .test_support()
            .into_any_element()
    }

    /// The lines behind the bars, and what each stands for at their right.
    fn lines(&self, cx: &App) -> Vec<AnyElement> {
        let p = palette(cx);
        let count = (self.top / self.step).round().max(1.) as usize;
        (0..=count)
            .map(|n| {
                let bottom = HEIGHT * n as f32 / count as f32;
                let figure = tokens(self.step * n as f64);
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(HEIGHT - bottom))
                    .border_t_1()
                    .border_color(p.line)
                    .child(
                        div()
                            .absolute()
                            .right(px(-SCALE))
                            .w(px(SCALE))
                            .top(px(-9.))
                            .pl(space::SM)
                            .text_small()
                            .text_color(p.faint)
                            .child(figure),
                    )
                    .into_any_element()
            })
            .collect()
    }

    /// The words under the bars.
    fn words(&self, drawn: Range<usize>, cx: &App) -> Vec<AnyElement> {
        let p = palette(cx);
        let last = self.bars.len().saturating_sub(1);
        let hours = self.grain == Grain::Hour;
        drawn
            .filter(|at| is_said(*at, &self.bars))
            .map(|at| {
                let from_left = hours && self.bars.len() > 25;
                div()
                    .absolute()
                    .top(px(HEIGHT))
                    .left(relative(self.across(at)))
                    .w(relative(1. / self.bars.len() as f32))
                    .pt(step::TIGHT)
                    .flex()
                    .map(|d| match (from_left, at == last && last > 9 && !hours) {
                        (true, _) => d.justify_start(),
                        (_, true) => d.justify_end(),
                        _ => d.justify_center(),
                    })
                    .child(
                        div()
                            .flex_none()
                            .whitespace_nowrap()
                            .text_small()
                            .text_color(p.faint)
                            .child(self.bars[at].short.clone()),
                    )
                    .into_any_element()
            })
            .collect()
    }

    /// What the bar under the pointer, or the one the keys are on, is: over it, inside the chart.
    fn tip(&self, shown: f32, cx: &App) -> Option<AnyElement> {
        let bar = self.bars.get(self.told).filter(|_| shown > 0.)?;
        let p = palette(cx);
        let view = f32::from(self.scroll.bounds().size.width).max(1.);
        let middle = (self.told as f32 + 0.5) * self.cell() + f32::from(self.scroll.offset().x);
        let along = (middle / view).clamp(0., 1.);
        let grow = |by: f32| {
            let mut space = div();
            space.style().flex_grow = Some(by);
            space
        };
        let name = match bar.so_far {
            true => say!("settings.subjects.usage.chart.so_far", name = bar.name),
            false => bar.name.clone(),
        };
        let figure = say!(
            "settings.subjects.usage.count",
            tokens = tokens(bar.weighted)
        );
        let words = div()
            .id("used-tip")
            .noted(name.clone())
            .flex_none()
            .px(space::MD)
            .py(step::TIGHT)
            .rounded(radius::CONTROL)
            .bg(p.card2)
            .shadow(design::shadow(Afloat::Tooltip, &p))
            .whitespace_nowrap()
            .text_detail()
            .child(div().semibold().child(figure))
            .child(div().text_color(p.mute).child(name))
            .test_support();
        let bottom = HEIGHT * (bar.weighted / self.top) as f32 + WORDS;
        Some(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom(px(bottom))
                .pb(space::SM)
                .flex()
                .opacity(shown)
                .child(grow(along))
                .child(words)
                .child(grow(1. - along))
                .into_any_element(),
        )
    }
}

impl Render for Chart {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self._focused.is_empty() {
            let focus = self.focus.clone();
            self._focused = vec![
                cx.on_focus(&focus, window, |_, _, cx| cx.notify()),
                cx.on_blur(&focus, window, |_, _, cx| cx.notify()),
            ];
        }
        let now = cx.background_executor().now();
        if self.grown.is_running(now) {
            window.request_animation_frame();
        }
        let drawn = self.drawn();
        if self.to_end {
            self.to_end = false;
            // Past the end: it is held there as it is laid out.
            let far = match self.bars.len() > MANY {
                true => self.bars.len() as f32 * self.cell(),
                false => 0.,
            };
            self.scroll.set_offset(point(px(-far), px(0.)));
        }
        let by_keys = self.focus.is_focused(window) && window.last_input_was_keyboard();
        let on = self.pointed.or(by_keys.then_some(self.at));
        if let Some(on) = on {
            self.told = on;
        }
        let dim = fade("used-chart-dim", on.is_some(), HOVER, window, cx);
        let bars: Vec<_> = drawn
            .clone()
            .map(|at| self.bar(at, on == Some(at), dim, window, cx))
            .collect();
        let long = match self.bars.len() > MANY {
            true => self.bars.len() as f32 * LEAST,
            false => 0.,
        };
        let inside = div()
            .relative()
            .flex_none()
            .w_full()
            .min_w(px(long))
            .h(px(HEIGHT + WORDS))
            .children(bars)
            .children(self.words(drawn, cx));
        let scroller = div()
            .id("used-chart-scroll")
            .absolute()
            .inset_0()
            .flex()
            .overflow_x_scroll()
            // The page's own scroll is not taken by it.
            .restrict_scroll_to_axis()
            .track_scroll(&self.scroll)
            .child(inside);
        div()
            .id("used-chart")
            .role(Role::Group)
            .aria_label(self.name.clone())
            .relative()
            .mr(px(SCALE))
            .h(px(HEIGHT + WORDS))
            .on_key_down(cx.listener(Self::pressed))
            .on_mouse_move(cx.listener(|this, event, _, cx| this.moved(event, cx)))
            .on_hover(cx.listener(|this, over: &bool, _, cx| {
                if !over {
                    this.point(None, cx);
                }
            }))
            .children(self.lines(cx))
            .child(scroller)
            .children(self.tip(dim, cx))
            .test_support()
            // After `test_support`, which tells a test only of a focus given from there on.
            .track_focus(&self.focus)
    }
}

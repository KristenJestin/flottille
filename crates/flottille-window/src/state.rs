//! The state vocabulary, drawn the same way wherever it appears.
//!
//! An agent's or a session's state is held once, in a [`Status`] entity, and every component that
//! shows it ([`StateIcon`], [`Pill`]) reads that entity: one change redraws all of them, and
//! nothing else. Each is its own small view, so the spinner turning or the waiting ring pulsing
//! redraws only that mark. The shape carries the state as well as the colour.

use std::f32::consts::TAU;
use std::time::{Duration, Instant};

use gpui_kit::{
    App, AppContext, Bounds, Context, Entity, Hsla, InteractiveElement, IntoElement, ParentElement,
    PathBuilder, Pixels, Render, SharedString, StatefulInteractiveElement, Styled, Subscription,
    Task, TestSupportExt, Window, canvas, div, point, px, relative,
};

use crate::a11y::Told as _;
use gpui_design_system::motion::{Motion, PANEL, SWAP_FROM};
use gpui_design_system::theme::{Palette, palette, radius};
use gpui_design_system::{Icon, Type};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AgentState {
    Running,
    /// Waits for the user. Only a root agent, its session and what holds them can be here.
    NeedsYou,
    /// A sub-agent waiting on its parent.
    Waiting,
    /// A session at rest that waits on a person: a review asked of them, a ticket assigned to
    /// them.
    Blocked,
    Completed,
    Idle,
    Denied,
    Stopped,
    Failed,
}

/// The shape a state is drawn with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// A ring open on one side, turning.
    Spinner,
    /// A dot whose ring pulses.
    Pulse,
    /// A quiet ring: idle, denied, stopped.
    Hollow,
    /// A clock: waits for something outside, nothing for the user to do.
    Clock,
    /// A person's silhouette: waits on someone else.
    Person,
    /// A check in a round.
    Check,
    /// A cross in a round.
    Cross,
}

impl AgentState {
    pub const ALL: [Self; 9] = [
        Self::Running,
        Self::NeedsYou,
        Self::Waiting,
        Self::Blocked,
        Self::Completed,
        Self::Idle,
        Self::Denied,
        Self::Stopped,
        Self::Failed,
    ];

    /// The pill's text.
    pub fn label(self) -> &'static str {
        match self {
            Self::Running => "RUNNING",
            Self::NeedsYou => "NEEDS YOU",
            Self::Waiting => "WAITING",
            Self::Blocked => "BLOCKED",
            Self::Completed => "COMPLETED",
            Self::Idle => "IDLE",
            Self::Denied => "DENIED",
            Self::Stopped => "STOPPED",
            Self::Failed => "FAILED",
        }
    }

    pub fn mark(self) -> Mark {
        match self {
            Self::Running => Mark::Spinner,
            Self::NeedsYou => Mark::Pulse,
            Self::Waiting => Mark::Clock,
            Self::Blocked => Mark::Person,
            Self::Idle | Self::Denied | Self::Stopped => Mark::Hollow,
            Self::Completed => Mark::Check,
            Self::Failed => Mark::Cross,
        }
    }

    /// Whether its mark moves: only running and waiting for the user move at rest.
    pub fn moves(self) -> bool {
        matches!(self, Self::Running | Self::NeedsYou)
    }

    /// The ink and background of its pill.
    pub fn colors(self, p: &Palette) -> (Hsla, Hsla) {
        match self {
            Self::Running => (p.run, p.run_bg),
            Self::NeedsYou => (p.wait, p.wait_bg),
            Self::Completed => (p.ok, p.ok_bg),
            Self::Failed => (p.fail, p.fail_bg),
            Self::Waiting => (p.pend, p.pend_bg),
            Self::Blocked => (p.away, p.away_bg),
            Self::Idle | Self::Denied | Self::Stopped => (p.faint, p.card2),
        }
    }

    /// The mark a folded project shows for what it holds: needs you, then a failure, running,
    /// waiting, and last a session blocked by someone else (the person). A blocked session never
    /// needs the user, so it never shows as that.
    pub fn strongest_held(states: impl IntoIterator<Item = Self>) -> Option<Self> {
        let rank = |state: &Self| match state {
            Self::NeedsYou => Some(5),
            Self::Failed => Some(4),
            Self::Running => Some(3),
            Self::Waiting => Some(2),
            Self::Blocked => Some(1),
            _ => None,
        };
        states
            .into_iter()
            .filter_map(|state| rank(&state).map(|rank| (rank, state)))
            .max_by_key(|(rank, _)| *rank)
            .map(|(_, state)| state)
    }

    /// The mark a folded level shows for what it holds: waiting for the user beats running, and
    /// nothing else is shown.
    pub fn strongest(states: impl IntoIterator<Item = Self>) -> Option<Self> {
        let mut found = None;
        for state in states {
            match state {
                Self::NeedsYou => return Some(Self::NeedsYou),
                Self::Running => found = Some(Self::Running),
                _ => {}
            }
        }
        found
    }
}

/// The one place a state is held.
pub struct Status {
    state: AgentState,
}

impl Status {
    pub fn new(state: AgentState) -> Self {
        Self { state }
    }

    pub fn state(&self) -> AgentState {
        self.state
    }

    pub fn set(&mut self, state: AgentState, cx: &mut Context<Self>) {
        if self.state != state {
            self.state = state;
            cx.notify();
        }
    }
}

/// One turn of the spinner.
pub const SPIN_TURN: Duration = Duration::from_millis(800);
/// One pulse of the waiting ring.
pub const PULSE_PERIOD: Duration = Duration::from_millis(1800);
/// How long a wait for the user pulses before the dot rests, still: it says "look here" while
/// the wait is new, then a page with a request left open draws no frame (#1036). A cycle ends
/// with its halo gone, so the dot stops without a jump.
pub const PULSE_SPAN: Duration = Duration::from_millis(5400);
/// The spinner turns at a low frame rate: the cost of an animation is the frames it asks for.
const SPIN_FRAME: Duration = Duration::from_millis(40);
const PULSE_FRAME: Duration = Duration::from_millis(66);

/// What a state view shares: the state it shows, the swap in when it changes, the ticker while
/// its mark moves.
struct Shown {
    status: Entity<Status>,
    state: AgentState,
    swap: Motion,
    since: Instant,
    ticker: Option<Task<()>>,
    _observe: Subscription,
}

impl Shown {
    fn new<V: 'static>(status: Entity<Status>, ticks: bool, cx: &mut Context<V>) -> Self {
        let state = status.read(cx).state();
        let _observe = cx.observe(&status, |_, _, cx| cx.notify());
        let mut shown = Self {
            status,
            state,
            swap: Motion::settled(1.0),
            since: cx.background_executor().now(),
            ticker: None,
            _observe,
        };
        if ticks {
            shown.tick(cx);
        }
        shown
    }

    /// Catches up with the model, and asks for a frame only while the swap runs.
    fn sync<V: 'static>(&mut self, ticks: bool, window: &mut Window, cx: &mut Context<V>) -> f32 {
        let now = cx.background_executor().now();
        let state = self.status.read(cx).state();
        if state != self.state {
            self.state = state;
            self.since = now;
            self.swap.play(
                SWAP_FROM,
                1.0,
                Duration::ZERO,
                PANEL,
                now,
                cx.reduce_motion(),
            );
            if ticks {
                self.tick(cx);
            }
        }
        if self.swap.is_running(now) {
            window.request_animation_frame();
        } else {
            self.swap.settle(now);
        }
        self.swap.value(now)
    }

    /// Starts the ticker if the mark moves (and motion is allowed), stops it otherwise.
    fn tick<V: 'static>(&mut self, cx: &mut Context<V>) {
        let frame = match self.state {
            AgentState::Running => SPIN_FRAME,
            AgentState::NeedsYou => PULSE_FRAME,
            _ => {
                self.ticker = None;
                return;
            }
        };
        if cx.reduce_motion() {
            self.ticker = None;
            return;
        }
        let ends = (self.state == AgentState::NeedsYou).then(|| self.since + PULSE_SPAN);
        self.ticker = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(frame).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
                // The tick that finds the pulse over drew its last frame: a ticker never runs
                // for a mark that no longer moves.
                if ends.is_some_and(|ends| cx.background_executor().now() >= ends) {
                    break;
                }
            }
        }));
    }

    /// How far into its pulse the dot of a wait for the user is, 0 to 1: 1 once it rested.
    fn pulse(&self, cx: &App) -> f32 {
        let elapsed = cx
            .background_executor()
            .now()
            .saturating_duration_since(self.since);
        pulse_at(elapsed)
    }

    /// How far into its cycle a moving mark is, 0 to 1.
    fn phase(&self, period: Duration, cx: &App) -> f32 {
        let elapsed = cx
            .background_executor()
            .now()
            .saturating_duration_since(self.since);
        (elapsed.as_secs_f32() / period.as_secs_f32()).fract()
    }
}

/// The phase of the dot's halo `elapsed` after the wait began: its cycle for `PULSE_SPAN`, then 1,
/// where the halo is gone.
fn pulse_at(elapsed: Duration) -> f32 {
    match elapsed >= PULSE_SPAN {
        true => 1.0,
        false => (elapsed.as_secs_f32() / PULSE_PERIOD.as_secs_f32()).fract(),
    }
}

/// A state's icon, in a 16 px box.
pub struct StateIcon {
    shown: Shown,
}

impl StateIcon {
    pub fn new(status: Entity<Status>, cx: &mut Context<Self>) -> Self {
        Self {
            shown: Shown::new(status, true, cx),
        }
    }

    pub fn status(&self) -> &Entity<Status> {
        &self.shown.status
    }

    /// The side its shape is drawn at in the frame being built: its mark's [`glyph`] times how
    /// far the swap from the last state has come, a state not yet taken in starting its swap
    /// from [`SWAP_FROM`]. A line that ties the icon to another meets it there while it swaps
    /// (#1641).
    pub fn drawn(&self, cx: &App) -> f32 {
        let state = self.shown.status.read(cx).state();
        let scale = match state == self.shown.state {
            true => self.shown.swap.value(cx.background_executor().now()),
            false if cx.reduce_motion() => 1.0,
            false => SWAP_FROM,
        };
        glyph(state.mark()) * scale
    }
}

/// The element id of a state's icon, the same everywhere (`state-icon-running`, …).
pub fn icon_id(state: AgentState) -> SharedString {
    format!("state-icon-{}", slug(state)).into()
}

/// The element id of a state's pill (`pill-needs-you`, …).
pub fn pill_id(state: AgentState) -> SharedString {
    format!("pill-{}", slug(state)).into()
}

/// The element id of a mark's shape, the same everywhere (`state-mark-clock`, …).
pub fn mark_id(mark: Mark) -> SharedString {
    let shape = match mark {
        Mark::Spinner => "spinner",
        Mark::Pulse => "pulse",
        Mark::Hollow => "hollow",
        Mark::Clock => "clock",
        Mark::Person => "person",
        Mark::Check => "check",
        Mark::Cross => "cross",
    };
    format!("state-mark-{shape}").into()
}

/// The side of the shape a mark is drawn with, in its 16 px box at rest: what a line that ties
/// it to another meets (#1641).
pub fn glyph(mark: Mark) -> f32 {
    match mark {
        Mark::Spinner => 12.,
        Mark::Pulse | Mark::Hollow => 8.,
        Mark::Clock | Mark::Person => 13.,
        Mark::Check | Mark::Cross => 15.,
    }
}

fn slug(state: AgentState) -> String {
    state.label().to_lowercase().replace(' ', "-")
}

impl Render for StateIcon {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = self.shown.sync(true, window, cx);
        let state = self.shown.state;
        let p = palette(cx);
        let size = |base: f32| px(base * scale);
        let opacity = ((scale - SWAP_FROM) / (1.0 - SWAP_FROM)).clamp(0.0, 1.0);
        let still = cx.reduce_motion();
        let mark = match state.mark() {
            Mark::Spinner => {
                let turn = if still {
                    0.0
                } else {
                    self.shown.phase(SPIN_TURN, cx)
                };
                spinner(p.run, turn)
                    .size(size(glyph(Mark::Spinner)))
                    .into_any_element()
            }
            Mark::Pulse => {
                let t = if still { 0.0 } else { self.shown.pulse(cx) };
                let ease = 1.0 - (1.0 - t).powi(2);
                let halo = 8.0 + 14.0 * ease;
                div()
                    .size(size(glyph(Mark::Pulse)))
                    .relative()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .absolute()
                            .size(px(halo * scale))
                            .rounded_full()
                            .bg(p.wait.opacity(0.55 * (1.0 - ease))),
                    )
                    .child(div().absolute().size_full().rounded_full().bg(p.wait))
                    .into_any_element()
            }
            Mark::Hollow => div()
                .size(size(glyph(Mark::Hollow)))
                .rounded_full()
                .border(px(1.4))
                .border_color(p.faint)
                .into_any_element(),
            Mark::Clock => gpui_design_system::icon(Icon::Clock)
                .size(size(glyph(Mark::Clock)))
                .text_color(p.pend)
                .into_any_element(),
            Mark::Person => gpui_design_system::icon(crate::glyphs::PERSON)
                .size(size(glyph(Mark::Person)))
                .text_color(p.away)
                .into_any_element(),
            Mark::Check => round(p.ok_bg)
                .size(size(glyph(Mark::Check)))
                .child(check(p.ok).size(relative(0.6)))
                .into_any_element(),
            Mark::Cross => round(p.fail_bg)
                .size(size(glyph(Mark::Cross)))
                .child(cross(p.fail).size(relative(0.5)))
                .into_any_element(),
        };
        div()
            .id(icon_id(state))
            .test_support()
            .reads(state.label().to_lowercase())
            .size(px(16.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .opacity(opacity)
            .child(
                div()
                    .id(mark_id(state.mark()))
                    .test_support()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(mark),
            )
    }
}

fn round(bg: Hsla) -> gpui_kit::Div {
    div()
        .rounded_full()
        .bg(bg)
        .flex()
        .items_center()
        .justify_center()
}

/// A ring open on one quarter, `turn` (0 to 1) of the way round.
fn spinner(color: Hsla, turn: f32) -> gpui_kit::Canvas<()> {
    canvas(
        |_, _, _| {},
        move |bounds: Bounds<Pixels>, _, window, _| {
            let stroke = 1.6;
            let r = f32::from(bounds.size.width) / 2.0 - stroke / 2.0;
            let c = bounds.center();
            let at = |a: f32| point(c.x + px(r * a.cos()), c.y + px(r * a.sin()));
            let start = turn * TAU;
            let mut path = PathBuilder::stroke(px(stroke));
            path.move_to(at(start));
            path.arc_to(
                point(px(r), px(r)),
                px(0.),
                true,
                true,
                at(start + TAU * 0.75),
            );
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        },
    )
}

/// Draws `points` (in a 12-unit box) as one stroked line, scaled to the bounds.
fn strokes(color: Hsla, lines: &'static [&'static [(f32, f32)]]) -> gpui_kit::Canvas<()> {
    canvas(
        |_, _, _| {},
        move |bounds: Bounds<Pixels>, _, window, _| {
            let unit = f32::from(bounds.size.width) / 12.0;
            let at = |(x, y): (f32, f32)| {
                point(
                    bounds.origin.x + px(x * unit),
                    bounds.origin.y + px(y * unit),
                )
            };
            let mut path = PathBuilder::stroke(px(2.0 * unit.max(0.75)));
            for line in lines {
                path.move_to(at(line[0]));
                for &p in &line[1..] {
                    path.line_to(at(p));
                }
            }
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        },
    )
}

fn check(color: Hsla) -> gpui_kit::Canvas<()> {
    strokes(color, &[&[(2.5, 6.3), (4.8, 8.5), (9.5, 3.5)]])
}

fn cross(color: Hsla) -> gpui_kit::Canvas<()> {
    strokes(
        color,
        &[&[(2.5, 2.5), (9.5, 9.5)], &[(9.5, 2.5), (2.5, 9.5)]],
    )
}

/// A state's pill: mono 10 px, weight 500, uppercase, 4×6 px padding, radius 5.
pub struct Pill {
    shown: Shown,
    /// The pill says nothing while the state is `Running`: the icon beside it already does.
    quiet_running: bool,
    /// Nor while it is `NeedsYou`, on a page whose "Waiting for you" says it once.
    quiet_needs_you: bool,
}

impl Pill {
    pub fn new(status: Entity<Status>, cx: &mut Context<Self>) -> Self {
        Self {
            shown: Shown::new(status, false, cx),
            quiet_running: false,
            quiet_needs_you: false,
        }
    }

    /// A pill that draws nothing while the state is `Running`.
    pub fn quiet_running(mut self) -> Self {
        self.quiet_running = true;
        self
    }

    /// A pill that draws nothing while the state is `NeedsYou`: a view says it once, elsewhere.
    pub fn quiet_needs_you(mut self) -> Self {
        self.quiet_needs_you = true;
        self
    }
}

impl Render for Pill {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = self.shown.sync(false, window, cx);
        let state = self.shown.state;
        if (self.quiet_running && state == AgentState::Running)
            || (self.quiet_needs_you && state == AgentState::NeedsYou)
        {
            return div().into_any_element();
        }
        let (ink, bg) = state.colors(&palette(cx));
        let opacity = ((scale - SWAP_FROM) / (1.0 - SWAP_FROM)).clamp(0.0, 1.0);
        div()
            .id(pill_id(state))
            .test_support()
            .aria_label(state.label().to_lowercase())
            .flex_none()
            .px(px(6. * scale))
            .py(px(4. * scale))
            .rounded(radius::PILL)
            .bg(bg)
            .text_color(ink)
            .mono(10. * scale)
            .line_height(px(10. * scale))
            .medium()
            .whitespace_nowrap()
            .opacity(opacity)
            .child(state.label())
            .into_any_element()
    }
}

/// A state's icon and pill reading one model, made in one call.
pub fn views(status: &Entity<Status>, cx: &mut App) -> (Entity<StateIcon>, Entity<Pill>) {
    let icon = cx.new(|cx| StateIcon::new(status.clone(), cx));
    let pill = cx.new(|cx| Pill::new(status.clone(), cx));
    (icon, pill)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wait_pulses_for_a_few_cycles_then_rests_without_a_jump() {
        assert!(pulse_at(Duration::from_millis(900)) > 0.4);
        let last = pulse_at(PULSE_SPAN - Duration::from_millis(1));
        assert!(
            last > 0.99,
            "the last cycle ends with its halo gone: {last}"
        );
        assert_eq!(pulse_at(PULSE_SPAN), 1.0);
        assert_eq!(pulse_at(PULSE_SPAN * 100), 1.0);
    }

    #[test]
    fn waiting_for_the_user_beats_running() {
        use AgentState::*;
        assert_eq!(
            AgentState::strongest([Completed, Running, NeedsYou, Idle]),
            Some(NeedsYou)
        );
        assert_eq!(
            AgentState::strongest([Completed, Running, Waiting]),
            Some(Running)
        );
        assert_eq!(AgentState::strongest([Completed, Waiting, Failed]), None);
    }

    #[test]
    fn the_shape_carries_the_state() {
        use AgentState::*;
        assert_eq!(Running.mark(), Mark::Spinner);
        assert_eq!(NeedsYou.mark(), Mark::Pulse);
        assert_eq!(Waiting.mark(), Mark::Clock);
        assert_eq!(Blocked.mark(), Mark::Person);
        for quiet in [Idle, Denied, Stopped] {
            assert_eq!(quiet.mark(), Mark::Hollow);
        }
        assert_eq!(Completed.mark(), Mark::Check);
        assert_eq!(Failed.mark(), Mark::Cross);
        assert!(
            AgentState::ALL
                .iter()
                .filter(|s| s.moves())
                .eq([Running, NeedsYou].iter())
        );
    }

    #[test]
    fn a_folded_project_shows_its_strongest_mark() {
        use AgentState::*;
        // Needs you, then a failure, running, waiting, and last the person.
        let ranked = [NeedsYou, Failed, Running, Waiting, Blocked];
        for (at, strongest) in ranked.iter().enumerate() {
            let held = ranked[at..].iter().rev().copied();
            assert_eq!(AgentState::strongest_held(held), Some(*strongest));
        }
        // What is at rest shows nothing, and a blocked session never makes the project need you.
        assert_eq!(AgentState::strongest_held([Idle, Completed, Stopped]), None);
        assert_eq!(AgentState::strongest_held([Blocked, Idle]), Some(Blocked));
    }

    #[test]
    fn waiting_on_a_parent_is_never_amber() {
        let p = Palette::base();
        assert_ne!(AgentState::Waiting.colors(&p).0, p.wait);
        assert_eq!(AgentState::NeedsYou.colors(&p).0, p.wait);
    }

    #[test]
    fn blocked_by_someone_else_has_the_away_ink_in_both_shades() {
        use gpui_design_system::theme::Shade;
        for shade in [Shade::Dark, Shade::Light] {
            let p = Palette::own(shade);
            assert_eq!(AgentState::Blocked.colors(&p), (p.away, p.away_bg));
            assert_ne!(p.away, p.pend, "{shade:?}: not what comes by itself");
        }
    }

    #[test]
    fn waiting_has_a_colour_of_its_own_in_both_shades() {
        use gpui_design_system::theme::Shade;
        for shade in [Shade::Dark, Shade::Light] {
            let p = Palette::own(shade);
            let (ink, bg) = AgentState::Waiting.colors(&p);
            assert_eq!((ink, bg), (p.pend, p.pend_bg), "{shade:?}");
            for rest in [AgentState::Idle, AgentState::Denied, AgentState::Stopped] {
                assert_ne!(
                    ink,
                    rest.colors(&p).0,
                    "{shade:?}: not the grey of {rest:?}"
                );
            }
            assert_ne!(ink, p.faint, "{shade:?}");
            assert_ne!(ink, p.wait, "{shade:?}");
        }
    }
}

//! The clock of what moves for long: one per window, shared by the bots' faces, the marks of a
//! state and the time of a running thought.
//!
//! A frame costs about the same whatever moved in it (GPUI goes over the whole window's records),
//! so what counts is how many are drawn. What moves asks to be drawn again at a tick, each time it
//! is drawn: all that wait for a tick are drawn in its one frame, at most thirty a second whatever
//! the screen shows, fifteen while the window has not the focus. Nothing that moves, no timer; a
//! view that is no longer drawn asks for nothing more. A short motion (a hover, a fold) is not
//! this clock's: it ends, and goes at the screen's own rate.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_design_system::motion;
use gpui_kit::{AnyWeakEntity, App, EntityId, Global, Task, Window, WindowId};

/// The time between two ticks, in ns: the kit's, on which its skeletons and labels pulse too.
const TICK: u64 = motion::TICK.as_nanos() as u64;
/// A tick this close is the one being drawn: a timer may fire a little early.
const SLACK: Duration = Duration::from_millis(1);

/// What turns by itself, without a view drawn again (`state.rs`' spinner), is shown as often.
pub(crate) const A_SECOND: f32 = 30.;

/// How often what moves is drawn: at each tick, at every other one, at every third.
pub(crate) const EACH: u64 = 1;
pub(crate) const EVERY_OTHER: u64 = 2;
pub(crate) const EVERY_THIRD: u64 = 3;
/// Once a second, all that ask it together.
pub(crate) const EVERY_SECOND: u64 = 30;

/// The clocks of the app's windows. The global itself is never written once set: it is asked while
/// a view is drawn.
struct Clocks(Rc<RefCell<Kept>>);

impl Global for Clocks {}

struct Kept {
    /// The instant every window counts its ticks from.
    epoch: Instant,
    windows: HashMap<WindowId, Clock>,
}

#[derive(Default)]
struct Clock {
    /// What waits for a tick, by the entity that asked.
    asks: HashMap<EntityId, Ask>,
    /// The timer of the next tick somebody waits for, and that tick.
    timer: Option<(u64, Task<()>)>,
}

struct Ask {
    /// What asks, in a word: the timings say who the frames are drawn for.
    who: &'static str,
    by: AnyWeakEntity,
    /// The view drawn again at the tick.
    view: EntityId,
    tick: u64,
}

pub(crate) fn init(cx: &mut App) {
    cx.set_global(Clocks(Rc::new(RefCell::new(Kept {
        epoch: motion::epoch(cx.background_executor().now()),
        windows: HashMap::new(),
    }))));
}

/// The first tick at or after `due`, never the one of `now`, that is a multiple of `pace`.
fn tick_at(epoch: Instant, now: Instant, due: Instant, pace: u64) -> u64 {
    let from = due.max(now + SLACK).saturating_duration_since(epoch);
    (from.as_nanos() as u64)
        .div_ceil(TICK)
        .next_multiple_of(pace)
}

/// How long until the next tick: what comes many times a second (the pieces of a reply) waits for
/// it, to be drawn in its one frame.
pub(crate) fn until_tick(cx: &App) -> Duration {
    let pace = match cx.active_window() {
        Some(_) => EACH,
        None => EVERY_OTHER,
    };
    motion::until_tick(cx.background_executor().now(), pace as u32)
}

/// Draws `view` again at the first tick at or after `due`, in place of what `by` asked before.
/// `who` is what asks, in a word (`face`), for the timings; `pace` is one of [`EACH`], [`EVERY_OTHER`], [`EVERY_THIRD`] and [`EVERY_SECOND`].
pub(crate) fn draw_at(
    who: &'static str,
    by: impl Into<AnyWeakEntity>,
    view: EntityId,
    due: Instant,
    pace: u64,
    window: &mut Window,
    cx: &mut App,
) {
    let by = by.into();
    let now = cx.background_executor().now();
    // Without the focus, only the even ticks: those that move at any pace still meet.
    let pace = match window.is_window_active() {
        true => pace,
        false => pace.next_multiple_of(2),
    };
    let clocks = cx.global::<Clocks>().0.clone();
    {
        let mut kept = clocks.borrow_mut();
        let tick = tick_at(kept.epoch, now, due, pace);
        let clock = kept
            .windows
            .entry(window.window_handle().window_id())
            .or_default();
        clock.asks.insert(
            by.entity_id(),
            Ask {
                who,
                by,
                view,
                tick,
            },
        );
    }
    arm(&clocks, window, cx);
}

/// Forgets what `by` asked: it no longer moves, or is out of sight.
pub(crate) fn forget(by: EntityId, window: &Window, cx: &App) {
    let clocks = cx.global::<Clocks>().0.clone();
    let mut kept = clocks.borrow_mut();
    if let Some(clock) = kept.windows.get_mut(&window.window_handle().window_id()) {
        clock.asks.remove(&by);
    }
}

/// Sets the timer of the next tick somebody waits for, unless one fires by then.
fn arm(clocks: &RefCell<Kept>, window: &Window, cx: &App) {
    let mut kept = clocks.borrow_mut();
    let epoch = kept.epoch;
    let Some(clock) = kept.windows.get_mut(&window.window_handle().window_id()) else {
        return;
    };
    let Some(tick) = clock.asks.values().map(|ask| ask.tick).min() else {
        return;
    };
    if clock.timer.as_ref().is_some_and(|(at, _)| *at <= tick) {
        return;
    }
    let wait = (epoch + Duration::from_nanos(tick * TICK))
        .saturating_duration_since(cx.background_executor().now());
    let task = window.spawn(cx, async move |cx| {
        cx.background_executor().timer(wait).await;
        cx.update(strike).ok();
    });
    clock.timer = Some((tick, task));
}

/// The tick: every view that waited for it is drawn again, in one frame.
fn strike(window: &mut Window, cx: &mut App) {
    let now = cx.background_executor().now();
    let clocks = cx.global::<Clocks>().0.clone();
    let (mut views, mut askers) = (Vec::new(), HashSet::new());
    {
        let mut kept = clocks.borrow_mut();
        let since = (now + SLACK).saturating_duration_since(kept.epoch);
        let tick = since.as_nanos() as u64 / TICK;
        let Some(clock) = kept.windows.get_mut(&window.window_handle().window_id()) else {
            return;
        };
        // This very task: detached, not dropped, which would cancel it as it runs.
        if let Some((_, task)) = clock.timer.take() {
            task.detach();
        }
        clock.asks.retain(|_, ask| {
            let due = ask.tick <= tick;
            if due && ask.by.is_upgradable() {
                views.push(ask.view);
                askers.insert(ask.who);
            }
            !due
        });
    }
    arm(&clocks, window, cx);
    crate::timings::ticked(askers, cx);
    for view in views {
        cx.notify(view);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tick_is_never_the_one_being_drawn_and_every_pace_meets() {
        let epoch = Instant::now();
        let at = |ns: u64| epoch + Duration::from_nanos(ns);
        let next = |now: u64, due: u64, pace| tick_at(epoch, at(now), at(due), pace);
        assert_eq!(next(0, 0, EACH), 1);
        assert_eq!(next(TICK, TICK, EACH), 2, "drawn on its tick");
        assert_eq!(next(TICK - 500_000, 0, EACH), 2, "a timer a little early");
        assert_eq!(next(TICK + 9_000_000, 0, EACH), 2, "drawn a little late");
        assert_eq!(next(0, 10 * TICK - 1, EACH), 10, "an event to come");
        assert_eq!(next(0, 10 * TICK, EACH), 10);
        assert_eq!(next(TICK, 0, EVERY_OTHER), 2);
        assert_eq!(next(2 * TICK, 0, EVERY_OTHER), 4);
        assert_eq!(next(2 * TICK, 0, EVERY_THIRD), 3);
    }
}

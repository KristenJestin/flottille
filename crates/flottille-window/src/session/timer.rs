//! The time a thought takes, counted while it lasts.

use gpui_kit::{Context, IntoElement, ParentElement, Render, SharedString, Window, div};

use super::words::seconds;
use crate::clock;
use crate::design::Scale as _;
use crate::shell::now_ms;

/// What an agent writes, as the timings name what asked for a frame of the clock.
pub(super) const WRITING: &str = "writing";

/// The time a thought took, or has taken so far: it ticks only while the thought runs.
pub struct ThinkingTimer {
    since: u64,
    until: Option<u64>,
}

/// A thought shorter than this has no measure worth showing (`0.0s`): it says no time.
const SHORTEST_THOUGHT: u64 = 100;

/// Whether a thought that ran from `since` to `until` (still running when `None`) says its time.
pub(super) fn timed(since: u64, until: Option<u64>) -> bool {
    until.is_none_or(|until| until.saturating_sub(since) >= SHORTEST_THOUGHT)
}

impl ThinkingTimer {
    pub(super) fn new(since: u64, until: Option<u64>) -> Self {
        Self { since, until }
    }

    pub(super) fn end(&mut self, until: Option<u64>, cx: &mut Context<Self>) {
        self.until = until;
        cx.notify();
    }

    pub fn is_ticking(&self) -> bool {
        self.until.is_none()
    }

    /// The time the thought took, or has taken so far.
    pub fn time(&self) -> String {
        let until = self.until.unwrap_or_else(now_ms);
        seconds(until.saturating_sub(self.since))
    }
}

impl Render for ThinkingTimer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.is_ticking() {
            // Ten times a second, on the window's clock.
            let now = cx.background_executor().now();
            clock::draw_at(
                "thought",
                cx.weak_entity(),
                cx.entity_id(),
                now,
                clock::EVERY_THIRD,
                window,
                cx,
            );
        }
        div().mono_code().child(SharedString::from(self.time()))
    }
}

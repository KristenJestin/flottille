//! The times of a bot's page ([`flottille_protocol::message_times`]), on this machine's clock and in
//! its hour format.

use std::sync::OnceLock;

use flottille_protocol::message_times::{self, Moment};

use crate::session::local_offset;

pub(crate) fn moment(ms: u64) -> Moment {
    Moment {
        ms,
        offset: local_offset(ms),
    }
}

/// When a message said at `at` was, read at `now`: what stands over each message a bot told.
pub fn said(at: u64, now: u64) -> String {
    message_times::said(moment(at), moment(now), twelve_hours())
}

/// When something was said, read at `now`, in the few letters a line of a list has room for.
pub fn brief(at: u64, now: u64) -> String {
    message_times::brief(moment(at), moment(now), twelve_hours())
}

/// When something is due, read at `now`, on a line of a list.
pub fn due(at: u64, now: u64) -> String {
    message_times::due(moment(at), moment(now), twelve_hours())
}

/// A date in full: `Monday 11 January, 08:30`.
pub fn in_full(at: u64) -> String {
    message_times::in_full(moment(at), twelve_hours())
}

/// The time of day at `at`.
pub fn clock(at: u64) -> String {
    message_times::clock(moment(at), twelve_hours())
}

/// The day it is at `ms`, counted since 1970: what a time says changes with it alone.
pub fn day(ms: u64) -> i64 {
    moment(ms).day()
}

/// What stands between a message said at `before` and the user's next one, said at `at`, read at
/// `now`: `None` when they are close.
pub fn between(before: u64, at: u64, now: u64) -> Option<String> {
    message_times::between(moment(before), moment(at), moment(now), twelve_hours())
}

/// Whether this machine reads its hours by twelve, as its system writes a time.
pub(crate) fn twelve_hours() -> bool {
    static TWELVE: OnceLock<bool> = OnceLock::new();
    *TWELVE.get_or_init(flottille_system::clock::twelve_hours)
}

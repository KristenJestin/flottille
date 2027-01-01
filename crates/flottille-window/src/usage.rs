//! What the agents of a machine used (`docs/usage.md`): its page of the settings
//! (`settings/subjects/usage.rs`), made when it is first shown, and what the daemon answers it.

use gpui_design_system::{Progress, changing};
use gpui_kit::{AnyElement, AppContext as _, Context, ElementId, Entity, IntoElement};
use serde_json::Value;

use crate::commands::ShellOf;
use crate::settings::subjects::usage::UsagePage;

/// What to do with the daemon's answer to `usage.stats`.
#[derive(Clone, Debug, PartialEq)]
pub enum Then {
    /// For the page, its reading `reading`.
    Page { reading: u64 },
}

/// The id of the row of a week's reason: the same for the same tool and reason from one reading
/// to the next, so that a row that moves slides rather than leaving and coming back.
pub fn reason_id(week: &str, tool: &str, reason: Option<&str>) -> String {
    format!("usage-calls-{week}-reason-{}", reason_key(tool, reason))
}

/// A reason's key: a hash of its tool and its text (FNV-1a, stable across runs).
fn reason_key(tool: &str, reason: Option<&str>) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let text = format!("{tool}\u{1f}{}", reason.unwrap_or("\u{0}"));
    for byte in text.bytes() {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}

pub struct UsageSection {
    shell: ShellOf,
    page: Option<Entity<UsagePage>>,
}

impl UsageSection {
    pub fn new(shell: ShellOf) -> Self {
        Self { shell, page: None }
    }

    pub fn page(&mut self, cx: &mut Context<Self>) -> Entity<UsagePage> {
        let shell = self.shell.clone();
        self.page
            .get_or_insert_with(|| cx.new(|cx| UsagePage::new(shell, cx)))
            .clone()
    }

    pub fn answered(&mut self, then: Then, answer: Result<Value, String>, cx: &mut Context<Self>) {
        let Then::Page { reading } = then;
        if let Some(page) = &self.page {
            page.update(cx, |page, cx| page.answered(reading, answer, cx));
        }
    }
}

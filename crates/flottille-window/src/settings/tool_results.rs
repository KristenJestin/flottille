//! Agents, the long tool results: from how long they are kept aside, what is filtered.

use gpui_design_system::{Toast, toast};
use gpui_kit::Context;

use super::SettingsPage;
use crate::actions::Command;
use crate::sentences::say;

/// The limits the Tool results select offers, in characters; Off comes after them. The daemon
/// takes any number from 4,000 to 40,000 (`docs/protocol.md`): a file edited by hand keeps its
/// own, shown as one more option.
pub const LIMITS: [usize; 4] = [4_000, 8_000, 16_000, 32_000];

impl SettingsPage {
    /// Whether the daemon said the limit of tool results.
    pub fn tool_results_known(&self) -> bool {
        self.tool_results.is_some()
    }

    /// The limit as the daemon last said it (`Some(None)` is Off), whatever was asked since.
    pub fn tool_results_said(&self) -> Option<Option<usize>> {
        self.tool_results
    }

    /// The limit the select shows, in characters (`None` is Off): what it was asked to become
    /// while the daemon has not answered.
    pub fn tool_results_limit(&self) -> Option<usize> {
        self.tool_results_pending
            .or(self.tool_results)
            .unwrap_or(Some(8_000))
    }

    /// Whether the daemon last said `fs_read` answers "unchanged" for a file the agent already
    /// read (`None` before it said), whatever was asked since.
    pub fn unchanged_said(&self) -> Option<bool> {
        self.unchanged
    }

    /// Whether the daemon last said `fs_read` gives the outline of a file when asked (`None`
    /// before it said), whatever was asked since.
    pub fn outline_said(&self) -> Option<bool> {
        self.outline
    }

    /// Whether the daemon last said the output of commands is filtered (`None` before it said),
    /// whatever was asked since.
    pub fn filters_said(&self) -> Option<bool> {
        self.filters
    }

    pub(super) fn asked_tool_results(&self) -> bool {
        self.tool_results_pending.is_some()
            || self.unchanged_pending.is_some()
            || self.outline_pending.is_some()
            || self.filters_pending.is_some()
    }

    pub(super) fn choose_filters(&mut self, cx: &mut Context<Self>) {
        let Some(filters) = self.filters else {
            return;
        };
        if self.asked_tool_results() {
            return;
        }
        self.filters_pending = Some(!filters);
        self.shell
            .update(cx, |shell, _| {
                shell.perform(Command::FiltersSet { filters: !filters })
            })
            .ok();
        cx.notify();
    }

    pub(super) fn choose_outline(&mut self, cx: &mut Context<Self>) {
        let Some(outline) = self.outline else {
            return;
        };
        if self.asked_tool_results() {
            return;
        }
        self.outline_pending = Some(!outline);
        self.shell
            .update(cx, |shell, _| {
                shell.perform(Command::OutlineSet { outline: !outline })
            })
            .ok();
        cx.notify();
    }

    pub(super) fn choose_unchanged(&mut self, cx: &mut Context<Self>) {
        let Some(unchanged) = self.unchanged else {
            return;
        };
        if self.asked_tool_results() {
            return;
        }
        self.unchanged_pending = Some(!unchanged);
        self.shell.perform(
            Command::UnchangedSet {
                unchanged: !unchanged,
            },
            cx,
        );
        cx.notify();
    }

    pub(super) fn choose_tool_results(&mut self, limit: Option<usize>, cx: &mut Context<Self>) {
        if self.asked_tool_results() || self.tool_results.is_none() {
            return;
        }
        self.tool_results_pending = Some(limit);
        self.shell.perform(Command::ToolResultsSet { limit }, cx);
        cx.notify();
    }

    /// The daemon's answer to a read or a choice: a choice refused goes back, and a toast says
    /// why.
    pub fn tool_results_answered(
        &mut self,
        shown: Result<(Option<usize>, bool, bool, bool), String>,
        written: bool,
        cx: &mut Context<Self>,
    ) {
        let asked_unchanged = self.unchanged_pending.is_some();
        let asked_outline = self.outline_pending.is_some();
        let asked_filters = self.filters_pending.is_some();
        if written {
            self.tool_results_pending = None;
            self.unchanged_pending = None;
            self.outline_pending = None;
            self.filters_pending = None;
        }
        match shown {
            Ok((limit, unchanged, outline, filters)) => {
                self.tool_results = Some(limit);
                self.unchanged = Some(unchanged);
                self.outline = Some(outline);
                self.filters = Some(filters);
            }
            Err(why) if written => toast(
                Toast::failure(if asked_unchanged {
                    say!("settings.tool_results.unchanged_not_kept")
                } else if asked_outline {
                    say!("settings.tool_results.outline_not_kept")
                } else if asked_filters {
                    say!("settings.tool_results.filters_not_kept")
                } else {
                    say!("settings.tool_results.limit_not_kept")
                })
                .detail(why),
                cx,
            ),
            Err(_) => {}
        }
        cx.notify();
    }
}

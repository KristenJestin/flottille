//! Agents, the long tool results: from how long they are kept aside, what is filtered.

use gpui_design_system::{
    Field, Section, Select, SelectOption, Switch, Toast, palette, space, toast,
};
use gpui_kit::{
    Context, InteractiveElement, IntoElement, ParentElement, SharedString, Styled,
    TestSupportExt as _, div, px,
};

use super::{SettingsPage, grouped};
use crate::actions::Command;

/// The limits the Tool results select offers, in characters; Off comes after them. The daemon
/// takes any number from 4,000 to 40,000 (`docs/protocol.md`): a file edited by hand keeps its
/// own, shown as one more option.
pub const LIMITS: [usize; 4] = [4_000, 8_000, 16_000, 32_000];

/// What the Long tool results section says under its title.
pub(super) const TOOL_RESULTS_SENTENCE: &str = "A longer result reaches the agent as its start and its end; \
     the agent reads the rest when it needs it.";

/// What the switch that says a file is unchanged does, under its label.
pub const UNCHANGED_HINT: &str = "A file the agent already read and that has not changed \
     since is answered in one line, unless the session was compacted.";

/// What the switch that offers the outline of a file does, under its label.
pub const OUTLINE_HINT: &str = "An agent can ask for the declarations of a Rust, TypeScript, \
     JavaScript, Python or Go file instead of reading it; it still reads a file before changing \
     it.";

/// What the switch that filters the output of commands does, under its label.
pub const FILTERS_HINT: &str = "The progress a command prints for a person (compiler lines, \
     downloads, passing tests) is left out of what the agent reads; every line that says an \
     error, a warning or a place stays, and the agent can read the whole output.";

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

    fn asked_tool_results(&self) -> bool {
        self.tool_results_pending.is_some()
            || self.unchanged_pending.is_some()
            || self.outline_pending.is_some()
            || self.filters_pending.is_some()
    }

    fn choose_filters(&mut self, cx: &mut Context<Self>) {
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

    fn choose_outline(&mut self, cx: &mut Context<Self>) {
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

    fn choose_unchanged(&mut self, cx: &mut Context<Self>) {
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

    fn choose_tool_results(&mut self, limit: Option<usize>, cx: &mut Context<Self>) {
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
                    "The switch for unchanged files was not kept"
                } else if asked_outline {
                    "The switch for outlines was not kept"
                } else if asked_filters {
                    "The switch for filtering command output was not kept"
                } else {
                    "The limit of tool results was not kept"
                })
                .detail(why),
                cx,
            ),
            Err(_) => {}
        }
        cx.notify();
    }

    pub(super) fn tool_results_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let shown = self.tool_results_limit();
        let mut limits: Vec<Option<usize>> = LIMITS.iter().map(|l| Some(*l)).collect();
        if let Some(own) = shown
            && !LIMITS.contains(&own)
        {
            limits.push(Some(own));
            limits.sort();
        }
        limits.push(None);
        let options = limits.iter().map(|limit| match limit {
            Some(limit) => SelectOption::new(
                SharedString::from(limit.to_string()),
                SharedString::from(format!("{} characters", grouped(*limit))),
            ),
            None => SelectOption::new("off", "Off").line("Every result goes to the agent whole."),
        });
        let chosen = limits.iter().position(|l| *l == shown).unwrap_or(0);
        let this = cx.entity().downgrade();
        let picked = limits.clone();
        let select = Select::new("tool-results-limit", options, chosen)
            .disabled(self.tool_results.is_none() || self.asked_tool_results())
            .on_choose(move |index, _, cx| {
                let limit = picked[index];
                this.update(cx, |this, cx| this.choose_tool_results(limit, cx))
                    .ok();
            });
        let p = palette(cx);
        let unchanged = Switch::new(
            "tool-results-unchanged-switch",
            self.unchanged_pending.or(self.unchanged).unwrap_or(false),
            "Say when a file is unchanged",
        )
        .hint(UNCHANGED_HINT)
        .disabled(self.unchanged.is_none() || self.asked_tool_results())
        .on_click(cx.listener(|this, _, _, cx| this.choose_unchanged(cx)));
        let unchanged_card = div()
            .id("tool-results-unchanged")
            .p(space::LG)
            .rounded(px(12.))
            .bg(p.card)
            .border_1()
            .border_color(p.line)
            .child(unchanged)
            .test_support();
        let filters = Switch::new(
            "tool-results-filters-switch",
            self.filters_pending.or(self.filters).unwrap_or(true),
            "Filter command output",
        )
        .hint(FILTERS_HINT)
        .disabled(self.filters.is_none() || self.asked_tool_results())
        .on_click(cx.listener(|this, _, _, cx| this.choose_filters(cx)));
        let filters_card = div()
            .id("tool-results-filters")
            .p(space::LG)
            .rounded(px(12.))
            .bg(p.card)
            .border_1()
            .border_color(p.line)
            .child(filters)
            .test_support();
        let outline = Switch::new(
            "tool-results-outline-switch",
            self.outline_pending.or(self.outline).unwrap_or(true),
            "Offer the outline of a file",
        )
        .hint(OUTLINE_HINT)
        .disabled(self.outline.is_none() || self.asked_tool_results())
        .on_click(cx.listener(|this, _, _, cx| this.choose_outline(cx)));
        let outline_card = div()
            .id("tool-results-outline")
            .p(space::LG)
            .rounded(px(12.))
            .bg(p.card)
            .border_1()
            .border_color(p.line)
            .child(outline)
            .test_support();
        self.scoped(
            Section::new("tool-results", "Long tool results"),
            "tool-results",
            cx,
        )
        .sentence(TOOL_RESULTS_SENTENCE)
        .child(
            div()
                .flex()
                .flex_col()
                .gap(space::MD)
                .child(Field::new("tool-results-field", "Cut above", select))
                .child(unchanged_card)
                .child(outline_card)
                .child(filters_card),
        )
    }
}

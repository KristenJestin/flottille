//! **Run** on a shell block of an agent's message (#2140, `docs/design.md` §10): the dialog that
//! asks before the command runs, with the command whole and where it runs, and what tells which
//! blocks have the button. The command runs through the daemon's `run.start`, as a run of the
//! conversation's agent.

use gpui_design_system::{Button, Palette, Type as _, palette, space};
use gpui_kit::{
    AnyElement, Context, FocusHandle, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt as _, div, px,
};

use crate::actions::{Actions, Command};
use crate::session::SessionPage;

/// The languages of a fence whose block is a command to run.
const SHELLS: [&str; 6] = ["sh", "bash", "zsh", "fish", "shell", "ksh"];

/// The dialog's id: its Run is `run-line-action`, its Cancel `run-line-cancel`.
const DIALOG: &str = "run-line";

/// Whether a fence's info string (`bash`, `sh title=x`) names a shell.
pub fn is_shell(lang: &str) -> bool {
    let name = lang.split_whitespace().next().unwrap_or_default();
    SHELLS.iter().any(|shell| name.eq_ignore_ascii_case(shell))
}

/// Whether a Markdown text opens a fence of a shell.
pub fn has_shell_block(text: &str) -> bool {
    text.lines().any(|line| {
        let line = line.trim_start_matches([' ', '>', '\t']);
        ["```", "~~~"].iter().any(|fence| {
            line.strip_prefix(fence)
                .is_some_and(|rest| is_shell(rest.trim_start_matches(['`', '~'])))
        })
    })
}

/// The command the dialog asks about; kept once it closed, drawn while the dialog fades.
pub(crate) struct RunLine {
    line: SharedString,
    /// Where it runs, in a sentence.
    place: SharedString,
    /// Why it cannot run.
    refused: Option<SharedString>,
    pub(crate) open: bool,
    /// The conversation it was clicked in: its agent, and the actions that reach its machine. Kept
    /// from the click: the page may show another one before the user answers.
    agent: String,
    asks: Actions,
    /// Run's focus: Enter runs, Escape reaches the dialog around it.
    focus: FocusHandle,
}

impl RunLine {
    pub(crate) fn new(
        line: String,
        place: String,
        refused: Option<String>,
        (asks, agent): (Actions, String),
        focus: FocusHandle,
    ) -> Self {
        Self {
            line: line.into(),
            place: place.into(),
            refused: refused.map(Into::into),
            open: true,
            agent,
            asks,
            focus,
        }
    }

    /// Closes the dialog and runs the command, of the page of `session`; nothing once closed or
    /// refused.
    pub(crate) fn run(&mut self, session: String) {
        if !std::mem::take(&mut self.open) || self.refused.is_some() {
            return;
        }
        self.asks.send(Command::RunLine {
            session,
            agent: self.agent.clone(),
            line: self.line.to_string(),
        });
    }

    /// Why a command cannot run, known before it is asked: it has shell syntax. The daemon has the
    /// last word.
    pub(crate) fn refusal(line: &str) -> Option<String> {
        flottille_core::command::split_line_of_user(line.trim()).err()
    }
}

/// The confirmation: the kit's modal, its one action Run, which has the focus. Drawn on every
/// frame: it fades and rises as it opens, and the other way as it closes.
pub(crate) fn dialog(asked: Option<&RunLine>, cx: &mut Context<SessionPage>) -> AnyElement {
    let p = palette(cx);
    let open = asked.is_some_and(|asked| asked.open);
    let this = cx.entity().downgrade();
    let modal =
        crate::dialogs::modal(DIALOG, "Run this command?", open, cx).on_close(move |_, cx| {
            this.update(cx, |page, cx| page.cancel_run_line(cx)).ok();
        });
    let Some(asked) = asked else {
        return modal.into_any_element();
    };
    let action = Button::primary("run-line-action", "Run")
        .disabled(asked.refused.is_some())
        .track_focus(&asked.focus)
        .on_click(cx.listener(|page, _, _, cx| page.confirm_run_line(cx)));
    let modal = modal
        .sentence(asked.place.clone())
        .child(command(&asked.line, p))
        .children(asked.refused.clone().map(|why| {
            div()
                .id("run-line-refused")
                .aria_label(why.clone())
                .text_size(px(13.))
                .line_height(px(20.))
                .text_color(p.fail)
                .child(why)
                .test_support()
        }))
        .action(action);
    // With nothing to run, the dialog itself takes the focus: a disabled button has none.
    match asked.refused.is_some() {
        true => modal.takes_focus().into_any_element(),
        false => modal.into_any_element(),
    }
}

/// The command whole, in monospace, wrapped, scrolling once it is long.
fn command(line: &SharedString, p: Palette) -> impl IntoElement {
    div()
        .id("run-line-command")
        .aria_label(line.clone())
        .max_h(px(240.))
        .overflow_y_scroll()
        .p(space::MD)
        .rounded(px(8.))
        .bg(p.card2)
        .mono(12.)
        .text_color(p.text)
        .child(line.clone())
        .test_support()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_whose_language_is_a_shell_is_a_command() {
        for lang in ["sh", "bash", "zsh", "fish", "Shell", "bash title=x"] {
            assert!(is_shell(lang), "{lang}");
        }
        for lang in ["", "rust", "console", "powershell", "shellcheck"] {
            assert!(!is_shell(lang), "{lang}");
        }
    }

    #[test]
    fn a_text_has_a_shell_block_only_where_a_fence_names_a_shell() {
        assert!(has_shell_block("Run:\n\n```sh\nls\n```"));
        assert!(has_shell_block("- so\n  ~~~ bash\n  ls\n  ~~~"));
        assert!(!has_shell_block("```rust\nlet sh = 1;\n```"));
        assert!(!has_shell_block("use sh, or bash"));
    }
}

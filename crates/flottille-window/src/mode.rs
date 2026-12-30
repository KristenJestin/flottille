//! The session's mode in the composer's bar: a small Ask, Auto or Full select, which only the
//! user changes (`agent.mode`). In Auto without a judge chosen, calls to judge come to the user as
//! in Ask: a warning icon beside the control says so in a tooltip and leads to Settings. Full, where
//! nothing is asked, is drawn in the alarm colour so that it is never on by mistake. The composer
//! that starts a session has the same control, local: it sends nothing, and the mode it holds is
//! what the session starts in.

use gpui_design_system::motion::PANEL;
use gpui_design_system::{Button, Icon, Select, SelectOption, Tone, enter, fade, palette, space};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, InteractiveElement, IntoElement, ParentElement, Render, SharedString, Styled,
    TestSupportExt as _, WeakEntity, Window, div,
};

use crate::actions::Command;
use crate::design::{self, Scale as _};
use crate::sentences::say;
use crate::settings::Reveal;
use crate::shell::Shell;

/// What the warning icon says: Auto has no judge to answer, so each call to judge comes to the
/// user as in Ask.
pub const NO_JUDGE: &str =
    "Auto has no judge, so every call to judge comes to you, as in Ask. Choose one in Settings.";

/// The modes, in the select's order: the daemon's word, the word said, the line under it (what
/// `docs/design.md` says of each) and how the pill is drawn while it is chosen. Full, where
/// nothing is asked, is in the alarm colour so that it is never on by mistake.
const MODES: [(&str, &str, &str, Tone); 3] = [
    (
        "ask",
        "Ask",
        "Every call to judge comes to you.",
        Tone::Outline,
    ),
    (
        "auto",
        "Auto",
        "The judge allows a call or asks you.",
        Tone::Quiet,
    ),
    (
        "full",
        "Full",
        "Nothing is held back: commands run as yours, with your keys, sign-ins and keyring, the vault included. They can also act as this machine: control Flottille, switch other sessions or machines.",
        Tone::Fail,
    ),
];
const AUTO: &str = "auto";

/// The line under `mode` in the select: `line`, unless its machine leaves the environments `open`.
fn line_of(mode: &str, line: &'static str, open: bool) -> &'static str {
    match (open, mode) {
        (true, "ask") => say!("mode.ask_open"),
        (true, "auto") => say!("mode.auto_open"),
        _ => line,
    }
}

pub struct ModeSwitch {
    shell: WeakEntity<Shell>,
    /// How it asks its session's machine, given when its session's page is made (#1271).
    asks: Option<crate::actions::Actions>,
    /// The ids of its elements, `reply-mode` or `start-mode`.
    prefix: &'static str,
    /// The root agent, whose mode its whole tree takes at its start; empty when the control is
    /// the composer's that starts a session, which has none yet.
    session: String,
    /// `ask`, `auto` or `full`, as the tree last said it; `None` until it is read.
    mode: Option<String>,
    /// A flip sent and not yet seen in the tree: what it asked for.
    pending: Option<String>,
    judge_chosen: bool,
    /// Whether its machine lets a confined command read the environment of the user's other
    /// programs, as the daemon says (macOS): Ask and Auto then say it.
    environments_open: bool,
    refused: Option<String>,
    /// For the composer that starts a session: the mode the machine gives a new session
    /// (`provider.set_new_session_mode`), Auto until it is read, and whether the user chose
    /// another for this session, which the default then no longer moves.
    default: String,
    chosen_here: bool,
}

impl ModeSwitch {
    /// Asks through `asks`, its session's machine's actions, whichever machine is shown.
    pub fn asking(mut self, asks: crate::actions::Actions) -> Self {
        self.asks = Some(asks);
        self
    }

    pub fn new(shell: WeakEntity<Shell>, session: String) -> Self {
        Self {
            shell,
            asks: None,
            prefix: "reply-mode",
            session,
            mode: None,
            pending: None,
            // Until the providers are read, no sentence about a judge that may well be chosen.
            judge_chosen: true,
            environments_open: false,
            refused: None,
            default: AUTO.to_owned(),
            chosen_here: false,
        }
    }

    /// The control of the composer that starts a session: on the machine's default mode (Auto
    /// until it is read), and the mode chosen is the one the session starts in.
    pub fn local(shell: WeakEntity<Shell>) -> Self {
        Self {
            prefix: "start-mode",
            mode: Some(AUTO.to_owned()),
            ..Self::new(shell, String::new())
        }
    }

    /// Back on the default: a choice never waits for a later session.
    pub fn reset(&mut self, cx: &mut Context<Self>) {
        self.chosen_here = false;
        self.set_mode(Some(self.default.clone()), cx);
    }

    /// The mode the machine gives a new session, as the daemon last said it: shown as long as the
    /// user chose none for this session.
    pub fn set_default(&mut self, default: &str, cx: &mut Context<Self>) {
        if self.default == default {
            return;
        }
        self.default = default.to_owned();
        if !self.chosen_here && self.session.is_empty() {
            self.set_mode(Some(self.default.clone()), cx);
        }
    }

    /// The mode shown: the one asked for while the daemon has not said it.
    pub fn mode(&self) -> Option<&str> {
        self.pending.as_deref().or(self.mode.as_deref())
    }

    /// The mode the user chose for the session this control starts: none until they choose, so
    /// that a start leaves the mode to the machine's default, whatever this control last read.
    pub fn chosen(&self) -> Option<&str> {
        self.chosen_here.then(|| self.mode()).flatten()
    }

    /// What the daemon said when it refused the last change, shown beside the control.
    pub fn said(&self) -> Option<String> {
        self.refused.clone()
    }

    /// Full is shown: the control is drawn in the alarm colour.
    pub fn alarm(&self) -> bool {
        self.mode() == Some("full")
    }

    /// Auto is shown and no judge is chosen: the warning icon is there.
    pub fn no_judge(&self) -> bool {
        self.mode() == Some("auto") && !self.judge_chosen
    }

    pub fn set_mode(&mut self, mode: Option<String>, cx: &mut Context<Self>) {
        if self.pending.is_some() && self.pending == mode {
            self.pending = None;
        }
        if self.mode != mode {
            self.mode = mode;
            cx.notify();
        }
    }

    pub fn set_judge_chosen(&mut self, chosen: bool, cx: &mut Context<Self>) {
        if self.judge_chosen != chosen {
            self.judge_chosen = chosen;
            cx.notify();
        }
    }

    pub fn set_environments_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if self.environments_open != open {
            self.environments_open = open;
            cx.notify();
        }
    }

    /// The daemon's answer to a flip: on a refusal the switch goes back and says why.
    pub fn answered(&mut self, refused: Option<String>, cx: &mut Context<Self>) {
        // Once the daemon took it, the mode is the one asked for, whatever the tree said meanwhile.
        let asked = self.pending.take();
        if refused.is_none() {
            self.mode = asked.or(self.mode.take());
        }
        self.refused = refused;
        cx.notify();
    }

    /// The user chose `wanted` (`ask`, `auto` or `full`) in the control.
    pub fn choose(&mut self, wanted: &str, cx: &mut Context<Self>) {
        // Nothing runs yet: the choice is the mode the session starts in, and goes nowhere.
        if self.session.is_empty() {
            self.chosen_here = true;
            return self.set_mode(Some(wanted.to_owned()), cx);
        }
        if self.pending.is_some() || self.mode.as_deref().is_none_or(|mode| mode == wanted) {
            return;
        }
        self.pending = Some(wanted.to_owned());
        self.refused = None;
        let command = Command::SetMode {
            session: self.session.clone(),
            mode: wanted.to_owned(),
        };
        crate::commands::ask(&self.shell, &self.asks, command, cx);
        cx.notify();
    }
}

impl Render for ModeSwitch {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let chosen = MODES
            .iter()
            .position(|(mode, ..)| self.mode() == Some(*mode))
            .unwrap_or(0);
        let prefix = self.prefix;
        let id = move |suffix: &str| SharedString::from(format!("{prefix}{suffix}"));
        let options = MODES.map(|(mode, title, line, tone)| {
            SelectOption::new(mode, title)
                .line(line_of(mode, line, self.environments_open))
                .tone(tone)
        });
        let control = Select::new(id(""), options, chosen)
            .compact()
            .disabled(self.mode.is_none() || self.pending.is_some())
            .on_choose({
                let this = cx.entity().downgrade();
                move |index, _, cx| {
                    let wanted = MODES[index].0;
                    this.update(cx, |this, cx| this.choose(wanted, cx)).ok();
                }
            });
        // The warning comes and goes beside the control: its room opens and its icon fades in.
        let warn = fade(id("-warning-shown"), self.no_judge(), PANEL, window, cx);
        let shell = self.shell.clone();
        div()
            .id(id("-bar"))
            .h(design::BUTTON)
            .px(space::SM)
            .flex()
            .items_center()
            .text_detail()
            // A compact select sits at the start of its flex line: a column centres it in the bar.
            .child(
                div()
                    .h_full()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .child(control),
            )
            .when(warn > 0.0, |d| {
                d.child(
                    div()
                        .flex_none()
                        .w(design::BUTTON * warn)
                        .opacity(warn)
                        .overflow_hidden()
                        .child(
                            Button::icon(id("-warning"), Icon::Warning, NO_JUDGE).on_click(
                                move |_, window, cx| {
                                    shell
                                        .update(cx, |shell, cx| {
                                            shell.open_settings_at(Reveal::Judge, window, cx)
                                        })
                                        .ok();
                                },
                            ),
                        ),
                )
            })
            // A refusal is a word beside the control, not a block: it fades in and does not fold.
            .when_some(self.said(), |d, said| {
                d.child(enter(
                    id("-said-enter"),
                    0,
                    div()
                        .id(id("-said"))
                        .ml(space::SM)
                        .text_color(p.fail)
                        .child(SharedString::from(said))
                        .test_support(),
                ))
            })
            .test_support()
    }
}

#[cfg(test)]
mod tests {
    use super::{MODES, line_of};

    #[test]
    fn the_mode_picker_says_what_full_lends() {
        let (_, said, line, _) = MODES.iter().find(|(word, ..)| *word == "full").unwrap();
        assert_eq!(*said, "Full");
        assert!(line.starts_with("Nothing is held back"), "{line}");
        assert!(line.contains("commands run as yours"), "{line}");
        assert!(line.contains("keyring, the vault included"), "{line}");
        assert!(line.contains("act as this machine"), "{line}");
    }

    #[test]
    fn ask_and_auto_say_what_a_command_can_still_read_where_the_machine_leaves_it_open() {
        for (mode, _, line, _) in MODES {
            assert_eq!(line_of(mode, line, false), line);
            let said = line_of(mode, line, true);
            assert_eq!(said.contains("can still read"), mode != "full", "{said}");
        }
    }
}

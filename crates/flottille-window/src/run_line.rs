//! **Run** on a shell block of an agent's message (#2140, `docs/design.md` §10): the dialog that
//! asks before the command runs, with the program, each argument and where it runs, as the machine
//! it runs on reads them (`run.check`), and what tells which blocks have the button. The command runs through the daemon's `run.start`, as a run of the
//! conversation's agent.

use flottille_client::Answer;
use flottille_protocol::{ErrorBody, code};
use gpui_design_system::{
    Button, Palette, ScrollArea, Skeleton, Type as _, awaiting, palette, presence, space,
};
use gpui_kit::{
    AnyElement, Context, ElementId, FocusHandle, InteractiveElement, IntoElement, ParentElement,
    ScrollHandle, SharedString, StatefulInteractiveElement, Styled, TestSupportExt as _, div, px,
};
use serde_json::{Value, json};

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

/// What a command would run, as the machine it runs on reads it (`run.check`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LineRead {
    /// The program, then each argument as it is given; empty for one that is not read.
    pub words: Vec<String>,
    /// Its folder, from the home (`~/…`).
    pub folder: String,
    pub project: Option<String>,
    pub workspace: Option<String>,
    /// The machine's own name, when the user has several.
    pub machine: Option<String>,
    /// Why it does not run.
    pub refused: Option<String>,
}

impl LineRead {
    pub fn of(value: &Value) -> LineRead {
        let text = |key: &str| value[key].as_str().map(str::to_owned);
        LineRead {
            words: value["words"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|word| word.as_str().map(str::to_owned))
                .collect(),
            folder: text("folder").unwrap_or_default(),
            project: text("project"),
            workspace: text("workspace"),
            machine: text("machine"),
            refused: text("refused"),
        }
    }

    /// What the user confirms by Run, which the machine compares with its own reading.
    pub(crate) fn confirmed(&self) -> Value {
        json!({"words": self.words, "folder": self.folder, "machine": self.machine})
    }

    /// Where it runs, in a sentence; `machine` is what the page calls the machine asked.
    fn place(&self, machine: Option<&str>) -> String {
        let machine = (machine.or(self.machine.as_deref())).unwrap_or("this machine");
        let folder = &self.folder;
        let place = match (&self.project, &self.workspace) {
            (None, _) => format!("in your home folder ({folder})"),
            (Some(project), Some(workspace)) => {
                format!("in the workspace {workspace} of {project} ({folder})")
            }
            (Some(project), None) => format!("in the folder of {project} ({folder})"),
        };
        match self.refused.is_some() {
            true => format!("On {machine}, {place}."),
            false => format!("On {machine}, {place}. It runs as you. The agent sees its output."),
        }
    }
}

/// What the machine asked answered to `run.check`; one whose Flottille does not know the method
/// is older.
pub(crate) fn checked(answer: Answer) -> Result<LineRead, String> {
    match answer {
        Ok(read) => Ok(LineRead::of(&read)),
        Err(refused) => Err(why(refused)),
    }
}

/// Why a command did not start.
#[derive(Clone, Debug, PartialEq)]
pub enum NotStarted {
    /// It would no longer run what the dialog showed, where it showed it.
    Changed,
    Refused(String),
}

/// What the machine asked answered to `run.start`: the run's id, or why there is none.
pub(crate) fn started(answer: Result<Answer, String>) -> Result<String, NotStarted> {
    match answer {
        Ok(Ok(answer)) => Ok(answer["run"]["run"].as_str().unwrap_or_default().to_owned()),
        Ok(Err(refused)) if refused.code == "changed" => Err(NotStarted::Changed),
        Ok(Err(refused)) => Err(NotStarted::Refused(why(refused))),
        Err(why) => Err(NotStarted::Refused(why)),
    }
}

fn why(refused: ErrorBody) -> String {
    match refused.code.as_str() {
        code::UNKNOWN_METHOD => {
            "The Flottille of that machine is older: update that machine to run commands there."
                .into()
        }
        _ => refused.message,
    }
}

/// What the dialog says when it asks again.
pub(crate) const CHANGED: &str =
    "The place changed since you read it, and nothing ran. Read it again:";

/// The command the dialog asks about; kept once it closed, drawn while the dialog fades.
pub(crate) struct RunLine {
    line: SharedString,
    /// What its machine answered: nothing yet, what it would run, or why no answer came.
    read: Option<LineRead>,
    /// Which question the answer is waited for: one of a dialog closed since is not this one's.
    ask: u64,
    /// It asks again: its place changed between its answer and Run.
    changed: bool,
    pub(crate) open: bool,
    /// The conversation it was clicked in: its agent, its machine and the actions that reach it.
    /// Kept from the click: the page may show another one before the user answers.
    agent: String,
    /// The session its answers name: the page's, or the launch of another machine it shows.
    session: String,
    machine: Option<String>,
    asks: Actions,
    /// Run's focus: Enter runs, Escape reaches the dialog around it.
    focus: FocusHandle,
    scroll: ScrollHandle,
}

impl RunLine {
    /// The dialog on `line`, which asks its machine at once what it would run.
    pub(crate) fn ask(
        (line, ask): (String, u64),
        session: String,
        (asks, agent, machine): (Actions, String, Option<String>),
        focus: FocusHandle,
    ) -> Self {
        asks.send(Command::CheckLine {
            session: session.clone(),
            agent: agent.clone(),
            line: line.clone(),
            ask,
        });
        Self {
            line: line.into(),
            read: None,
            ask,
            changed: false,
            open: true,
            agent,
            session,
            machine,
            asks,
            focus,
            scroll: ScrollHandle::new(),
        }
    }

    /// The answer to the question `ask`: whether it was this dialog's.
    pub(crate) fn answered(&mut self, ask: u64, read: Result<LineRead, String>) -> bool {
        if ask != self.ask {
            return false;
        }
        self.read = Some(read.unwrap_or_else(|why| LineRead {
            refused: Some(why),
            ..LineRead::default()
        }));
        true
    }

    fn runs(&self) -> bool {
        self.open
            && self
                .read
                .as_ref()
                .is_some_and(|read| read.refused.is_none() && !read.words.is_empty())
    }

    /// Closes the dialog and runs the command; nothing once closed, refused, or before what it
    /// runs is shown.
    pub(crate) fn run(&mut self) {
        let Some(read) = self.read.clone().filter(|_| self.runs()) else {
            return;
        };
        self.open = false;
        self.asks.send(Command::RunLine {
            session: self.session.clone(),
            agent: self.agent.clone(),
            line: self.line.to_string(),
            ask: self.ask,
            read: Box::new(read),
        });
    }

    /// Opens the dialog of the question `ask` again, which asks its machine anew as the question
    /// `again`, and the focus Run takes back; none when another dialog took its place.
    pub(crate) fn again(&mut self, ask: u64, again: u64) -> Option<FocusHandle> {
        if ask != self.ask || self.open {
            return None;
        }
        self.ask = again;
        self.read = None;
        self.changed = true;
        self.open = true;
        self.asks.send(Command::CheckLine {
            session: self.session.clone(),
            agent: self.agent.clone(),
            line: self.line.to_string(),
            ask: again,
        });
        Some(self.focus.clone())
    }

    /// Whether lines of the command are below what the dialog shows of it.
    fn more_below(&self) -> bool {
        self.scroll.max_offset().y + self.scroll.offset().y > px(1.)
    }
}

/// The confirmation: the kit's modal, its one action Run, which has the focus. Drawn on every
/// frame: it fades and rises as it opens, and the other way as it closes. It shows what will run,
/// the program and each argument apart, never only the text of the message.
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
        .disabled(!asked.runs())
        .track_focus(&asked.focus)
        .on_click(cx.listener(|page, _, _, cx| page.confirm_run_line(cx)));
    let skeleton = div()
        .flex()
        .flex_col()
        .gap(space::SM)
        .child(Skeleton::new("run-line-reading").h(px(14.)))
        .child(Skeleton::new("run-line-reading-2").w(px(240.)).h(px(14.)));
    let read = asked.read.clone().unwrap_or_default();
    let content = div()
        .flex()
        .flex_col()
        .children(asked.changed.then(|| {
            div()
                .id("run-line-changed")
                .aria_label(CHANGED)
                .pb(space::SM)
                .text_size(px(13.))
                .line_height(px(20.))
                .text_color(p.wait)
                .child(CHANGED)
                .test_support()
        }))
        .children((!read.folder.is_empty()).then(|| {
            let place = SharedString::from(read.place(asked.machine.as_deref()));
            div()
                .id("run-line-place")
                .aria_label(place.clone())
                .pb(space::MD)
                .text_size(px(13.))
                .line_height(px(20.))
                .text_color(p.mute)
                .child(place)
                .test_support()
        }))
        .child(
            ScrollArea::new("run-line-words", &asked.scroll, px(240.)).children(
                match read.words.is_empty() {
                    // Not read: the text of the message, which does not run.
                    true => vec![
                        div()
                            .flex()
                            .flex_none()
                            .child(value("run-line-text".into(), &asked.line, &p))
                            .into_any_element(),
                    ],
                    false => (read.words.iter().enumerate())
                        .map(|(at, word)| word_row(at, word, &p))
                        .collect(),
                },
            ),
        )
        .child(
            presence(
                "run-line-more-block",
                asked.more_below(),
                div()
                    .id("run-line-more")
                    .text_size(px(12.))
                    .text_color(p.wait)
                    .aria_label(MORE)
                    .child(MORE)
                    .test_support(),
            )
            .space(space::SM),
        )
        .children(read.refused.map(|why| {
            let why = SharedString::from(why);
            div()
                .id("run-line-refused")
                .aria_label(why.clone())
                .pt(space::MD)
                .text_size(px(13.))
                .line_height(px(20.))
                .text_color(p.fail)
                .child(why)
                .test_support()
        }));
    modal
        .child(awaiting(
            "run-line-read",
            asked.read.is_none(),
            skeleton,
            content,
        ))
        .action(action)
        .into_any_element()
}

/// What the dialog says while a part of the command is under what it shows.
const MORE: &str = "The command goes on below: scroll to read it all.";

/// The program (`at` 0) or an argument, on a row of its own.
fn word_row(at: usize, word: &str, p: &Palette) -> AnyElement {
    let label = match at {
        0 => "Program".to_owned(),
        at => format!("Argument {at}"),
    };
    div()
        .flex()
        .flex_none()
        .items_start()
        .gap(space::SM)
        .pb(space::XS)
        .child(
            div()
                .flex_none()
                .w(px(84.))
                .pt(space::XS)
                .text_size(px(12.))
                .text_color(p.faint)
                .child(SharedString::from(label)),
        )
        .child(value(
            ElementId::Name(format!("run-line-word-{at}").into()),
            &SharedString::from(word.to_owned()),
            p,
        ))
        .into_any_element()
}

/// A text as it is, in monospace on a fill of its own, which shows where it starts and ends; it
/// wraps.
fn value(id: ElementId, text: &SharedString, p: &Palette) -> AnyElement {
    let empty = text.is_empty();
    let shown = match empty {
        true => SharedString::from("(empty)"),
        false => text.clone(),
    };
    div()
        .flex()
        .flex_1()
        .min_w_0()
        .child(
            div()
                .id(id)
                .aria_label(shown.clone())
                .min_w_0()
                .px(space::SM)
                .py(space::XS)
                .rounded(px(6.))
                .bg(p.card2)
                .mono(12.)
                .text_color(if empty { p.faint } else { p.text })
                .child(shown)
                .test_support(),
        )
        .into_any_element()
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
    fn an_older_machine_is_said_to_update_not_an_unknown_method() {
        let unknown = || {
            Err(ErrorBody {
                code: code::UNKNOWN_METHOD.into(),
                message: "unknown method `run.check`".into(),
                data: None,
            })
        };
        let why = checked(unknown()).unwrap_err();
        assert!(
            why.contains("update that machine to run commands there"),
            "{why}"
        );
        assert!(!why.contains("method"), "{why}");
        assert_eq!(started(Ok(unknown())), Err(NotStarted::Refused(why)));
    }

    #[test]
    fn the_machine_and_the_folder_are_always_named() {
        let read = LineRead {
            folder: "~/work/app".into(),
            project: Some("app".into()),
            ..LineRead::default()
        };
        assert!(
            read.place(None)
                .starts_with("On this machine, in the folder of app (~/work/app).")
        );
        let read = LineRead {
            workspace: Some("w".into()),
            machine: Some("server".into()),
            ..read
        };
        assert!(
            read.place(None)
                .starts_with("On server, in the workspace w of app (~/work/app).")
        );
        assert!(read.place(None).ends_with("The agent sees its output."));
        let refused = LineRead {
            refused: Some("no".into()),
            ..read
        };
        assert!(
            refused.place(None).ends_with("(~/work/app)."),
            "nothing runs"
        );
        let home = LineRead {
            folder: "~".into(),
            ..LineRead::default()
        };
        assert!(
            home.place(Some("server"))
                .starts_with("On server, in your home folder (~).")
        );
    }

    #[test]
    fn a_text_has_a_shell_block_only_where_a_fence_names_a_shell() {
        assert!(has_shell_block("Run:\n\n```sh\nls\n```"));
        assert!(has_shell_block("- so\n  ~~~ bash\n  ls\n  ~~~"));
        assert!(!has_shell_block("```rust\nlet sh = 1;\n```"));
        assert!(!has_shell_block("use sh, or bash"));
    }
}

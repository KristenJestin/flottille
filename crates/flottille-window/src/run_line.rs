//! What a shell block of an agent's message would run (#2140, #2445, `docs/design.md` §10), as the
//! machine it runs on reads it (`run.check`), and what tells which blocks have **Run**. A click runs
//! it through the daemon's `run.start`, as one run of the conversation's agent; the block draws it
//! (`run_block.rs`).

use flottille_client::Answer;
use flottille_core::user_line::{self, Block, Step};
use flottille_protocol::{ErrorBody, code};
use serde_json::{Value, json};

use crate::runs::CommandRow;

/// The languages of a fence whose block is a command to run.
const SHELLS: [&str; 6] = ["sh", "bash", "zsh", "fish", "shell", "ksh"];

/// Whether a fence's info string (`bash`, `sh title=x`) names a shell.
pub fn is_shell(lang: &str) -> bool {
    let name = lang.split_whitespace().next().unwrap_or_default();
    SHELLS.iter().any(|shell| name.eq_ignore_ascii_case(shell))
}

/// A command of a block.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CommandRead {
    /// The program, then each argument as it is given.
    pub words: Vec<String>,
    /// Where it runs, from the home (`~/…`).
    pub folder: String,
}

/// What a block would run, as the machine it runs on reads it (`run.check`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LineRead {
    /// Its commands, in order; none for one that is not read.
    pub commands: Vec<CommandRead>,
    /// The text given to a shell, for a block that needs one.
    pub shell: Option<String>,
    /// The machine's Flottille knows blocks of one command only.
    pub older: bool,
    /// The folder of the first command, from the home (`~/…`).
    pub folder: String,
    /// The machine's own name, when the user has several.
    pub machine: Option<String>,
    /// Why it does not run.
    pub refused: Option<String>,
    /// The last run of the block.
    pub last: Option<CommandRow>,
}

impl LineRead {
    pub fn of(value: &Value) -> LineRead {
        let text = |key: &str| value[key].as_str().map(str::to_owned);
        let command = |value: &Value| CommandRead {
            words: (value["words"].as_array().into_iter().flatten())
                .filter_map(|word| word.as_str().map(str::to_owned))
                .collect(),
            folder: value["folder"].as_str().unwrap_or_default().to_owned(),
        };
        let commands = value["commands"].as_array();
        LineRead {
            commands: match commands {
                Some(commands) => commands.iter().map(command).collect(),
                None => Some(command(value))
                    .filter(|one| !one.words.is_empty())
                    .into_iter()
                    .collect(),
            },
            older: commands.is_none(),
            folder: text("folder").unwrap_or_default(),
            machine: text("machine"),
            refused: text("refused"),
            shell: text("shell"),
            last: Some(&value["last"])
                .filter(|last| last.is_object())
                .map(CommandRow::of),
        }
    }

    /// What the user's click confirms, which the machine compares with its own reading. The
    /// commands go only when there are several, and the text of a shell when it needs one: an
    /// older machine refuses a key it does not know.
    pub(crate) fn confirmed(&self) -> Value {
        if let Some(shell) = &self.shell {
            return json!({"words": [], "folder": self.folder, "machine": self.machine,
                "shell": shell});
        }
        match &self.commands[..] {
            [one] => json!({"words": one.words, "folder": self.folder, "machine": self.machine}),
            several => {
                let commands: Vec<Value> = several
                    .iter()
                    .map(|command| json!({"words": command.words, "folder": command.folder}))
                    .collect();
                json!({"words": [], "folder": self.folder, "machine": self.machine,
                    "commands": commands})
            }
        }
    }

    /// The same, said as it is to the user of a machine that reads less of `line` than this
    /// window: its Flottille is to be updated, whatever it refused it for.
    pub(crate) fn or_update(mut self, line: &str) -> LineRead {
        let more = || match user_line::read(line, "/") {
            Ok(Block::Steps(steps)) => !matches!(steps[..], [(_, Step::Command(_))]),
            Ok(Block::Shell { .. }) => true,
            Err(_) => false,
        };
        if self.older && self.refused.is_some() && more() {
            self.refused = Some(OLDER.into());
        }
        self
    }

    pub(crate) fn runs(&self) -> bool {
        self.refused.is_none() && (self.shell.is_some() || !self.commands.is_empty())
    }

    /// What Run says it does, `again` once it ran: where, on `machine` when the page calls the one
    /// asked by a name, which is another than this one.
    pub(crate) fn run_said(&self, machine: Option<&str>, again: bool) -> String {
        let run = match again {
            true => "Run again",
            false => "Run",
        };
        match machine {
            Some(machine) => format!("{run} on {machine}, in {}", self.folder),
            None => format!("{run} in {}", self.folder),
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

/// What Run says of a block a machine is too old to run.
const OLDER: &str = "The Flottille of that machine is older: update that machine to run several \
    commands at once there, or one that needs a cd or a shell.";

/// What the block says when its place changed between what Run said and the click.
pub(crate) const CHANGED: &str = "where it runs has changed, Run says where now";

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
    fn run_says_the_folder_and_another_machine() {
        let read = LineRead {
            folder: "~/work/app".into(),
            machine: Some("laptop".into()),
            ..LineRead::default()
        };
        assert_eq!(read.run_said(None, false), "Run in ~/work/app");
        assert_eq!(
            read.run_said(Some("server"), true),
            "Run again on server, in ~/work/app"
        );
    }

    #[test]
    fn an_older_machine_is_said_to_update_for_what_it_does_not_read() {
        // What 0.7 answers: no `commands`, and its own reason.
        let of_old = |words: Value, refused: Value| {
            LineRead::of(
                &json!({"words": words, "folder": "~/work/app", "project": "app",
                "workspace": null, "machine": "server", "refused": refused}),
            )
        };
        let refused = |line: &str| {
            let read = of_old(json!([]), json!("“x” is shell syntax")).or_update(line);
            assert!(read.commands.is_empty(), "{line:?}: nothing of it can run");
            read.refused.unwrap()
        };
        for line in [
            "cd api\nmake",
            "make\nmake install",
            "make && make install",
            "make | cat",
            "echo $HOME",
        ] {
            assert_eq!(refused(line), OLDER, "{line:?}");
        }
        for line in ["make 'a", "make &&"] {
            assert_eq!(refused(line), "“x” is shell syntax", "{line:?}");
        }
        // One command runs there as before, confirmed with the keys it knows.
        let read = of_old(json!(["make"]), Value::Null).or_update("make");
        assert_eq!(read.refused, None);
        assert_eq!(
            read.confirmed(),
            json!({"words": ["make"], "folder": "~/work/app", "machine": "server"})
        );
    }

    #[test]
    fn several_commands_are_confirmed_each_with_its_folder() {
        let commands = json!([{"words": ["make"], "folder": "~/app/api"},
            {"words": ["ls"], "folder": "~/app"}]);
        let read = LineRead::of(&json!({"words": [], "commands": commands,
            "folder": "~/app/api", "project": null, "workspace": null, "machine": null,
            "refused": null}));
        assert_eq!(read.confirmed()["commands"], commands);
        assert!(read.runs());
    }

    #[test]
    fn a_block_for_a_shell_is_confirmed_by_its_text() {
        let read = LineRead::of(&json!({"words": [], "commands": [], "shell": "ls | wc",
            "folder": "~/app", "machine": null, "refused": null}));
        assert!(read.runs());
        assert_eq!(
            read.confirmed(),
            json!({"words": [], "folder": "~/app", "machine": null, "shell": "ls | wc"})
        );
    }
}

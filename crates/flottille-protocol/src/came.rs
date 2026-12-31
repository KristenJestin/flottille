//! One thing Flottille told an agent by itself (`docs/bots.md`, "What came to it"): where it comes
//! from, and a short line of what it says. Kept with the delivery that told it, and sent with it to
//! the agent's machine.

use serde::{Deserialize, Serialize};

/// The longest line kept of it, in characters.
const LINE_CHARS: usize = 200;

/// Two agents told the same thing hold the same value: it is how one knows it was told to both.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Came {
    pub source: Source,
    pub line: String,
    /// When its source said it, in milliseconds: the round that read it, the hour a date was set
    /// for. It tells it from the same words said another time.
    pub at: u64,
}

/// `kind` says how to read the others: `pull`, `ticket`, `run` (a run of a forge's CI), `date`,
/// `program` and `routine`, and the kind of a followed address: `calendar`, its name and the event it is
/// about.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Source {
    pub kind: String,
    /// The project it is of, for one that has one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub project: String,
    /// What says it: the repository of a pull request, a ticket or a run, as their item has it (none
    /// for Jira), a program, a routine by its name.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// What it is about there: a number or a key, an event's name, the id of a date or a routine.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub what: String,
}

impl Came {
    /// This, as it is kept: masked whole first, so that no cut leaves a part of a secret, then its
    /// first line alone.
    pub fn kept(&self, mask: impl Fn(&str) -> String) -> Came {
        Came {
            source: Source {
                kind: self.source.kind.clone(),
                project: self.source.project.clone(),
                name: mask(&self.source.name),
                what: mask(&self.source.what),
            },
            line: first_line(&mask(&self.line)),
            at: self.at,
        }
    }
}

/// The first line of `text` that says something, cut.
pub fn first_line(text: &str) -> String {
    let line = text.lines().map(str::trim).find(|line| !line.is_empty());
    let line = line.unwrap_or_default();
    match line.char_indices().nth(LINE_CHARS) {
        Some((end, _)) => format!("{}…", line[..end].trim_end()),
        None => line.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_is_masked_before_the_line_is_cut() {
        let said = format!("{} the key is s3cr3t-value", "word ".repeat(37));
        let came = Came {
            line: format!("\n {said}\nmore"),
            ..Came::default()
        };

        let kept = came.kept(|text| text.replace("s3cr3t-value", "[masked]"));

        assert!(!kept.line.contains("s3c"), "{}", kept.line);
        assert!(kept.line.chars().count() <= LINE_CHARS + 1);
        assert_eq!(first_line("\n  Two words \nmore"), "Two words");
    }
}

//! The one rule for a write to a forge or a tracker that is cut off (#2354, `docs/forges.md`, "A
//! write cut off"). A program that did not answer in time, or was killed, says nothing of what it
//! did: the write is an **unknown outcome, never a failure**. It is read back, and the answer is the
//! thing made when it is found; else that it is not known whether it was done, with what to look
//! for. A refusal of the program stays one, said at once. Nothing here writes: what was cut is
//! never sent again, that is the caller's to ask.

use std::time::Duration;

use flottille_core::store::now_ms;

use crate::forge::{self, masked};

/// How an unknown outcome is said, wherever it comes from: what tells it from a failure once it is
/// a sentence.
const UNKNOWN: &str = "it is not known whether";

/// How much earlier than the call a thing it made may be dated: a forge's times are cut to the
/// second, and its clock is not the daemon's.
const SKEW_MS: u64 = 5_000;

/// Why a write has no answer of its own.
pub(crate) enum Unwritten {
    /// The program refused it, or could not be run: why, as it is said.
    Refused(String),
    /// It was cut off: the call and how (`gh pr create: no answer in 30 s`).
    Cut(String),
}

impl Unwritten {
    /// The sentence of a write that nothing reads back: a refusal as it is; a cut one as unknown,
    /// `what` being what may be (`the run was started`) and `look` what to look at.
    pub(crate) fn unread(self, what: &str, look: &str) -> String {
        match self {
            Unwritten::Refused(why) => why,
            Unwritten::Cut(cut) => unknown(what, &cut, look),
        }
    }

    /// The sentence of a read, which nothing hangs on.
    pub(crate) fn of_a_read(self) -> String {
        match self {
            Unwritten::Refused(why) | Unwritten::Cut(why) => why,
        }
    }

    /// The same write, a refusal said by `say`.
    pub(crate) fn refused_as(self, say: impl FnOnce(String) -> String) -> Unwritten {
        match self {
            Unwritten::Refused(why) => Unwritten::Refused(say(why)),
            cut => cut,
        }
    }
}

/// What failed before anything was asked to be written.
impl From<String> for Unwritten {
    fn from(why: String) -> Unwritten {
        Unwritten::Refused(why)
    }
}

/// `it is not known whether <what>: <why>; <look> before asking for it again`.
pub(crate) fn unknown(what: &str, why: &str, look: &str) -> String {
    format!("{UNKNOWN} {what}: {why}; {look} before asking for it again")
}

/// Whether `why`, a write that is not known to be done, is an unknown outcome: whoever says it adds
/// neither that it failed nor that nothing was done.
pub(crate) fn is_unknown(why: &str) -> bool {
    why.contains(UNKNOWN)
}

/// What reading a cut write back says.
pub(crate) enum Back<T> {
    /// It was done: the thing made.
    Made(T),
    /// What was read does not say so: what it says instead.
    Unseen(String),
    /// What was read says that it was not done: the whole sentence.
    Not(String),
}

impl<T> Back<T> {
    pub(crate) fn map<U>(self, of: impl FnOnce(T) -> U) -> Back<U> {
        match self {
            Back::Made(made) => Back::Made(of(made)),
            Back::Unseen(seen) => Back::Unseen(seen),
            Back::Not(said) => Back::Not(said),
        }
    }

    /// The one thing of `found` (each with its name), or `none` when there is none. Several are
    /// all named and none is chosen.
    pub(crate) fn only(mut found: Vec<(String, T)>, none: &str) -> Back<T> {
        match found.len() {
            0 => Back::Unseen(none.to_owned()),
            1 => Back::Made(found.remove(0).1),
            count => Back::Unseen(format!(
                "{count} may be the one it made: {}",
                found
                    .iter()
                    .map(|(name, _)| name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
        }
    }
}

impl Back<()> {
    /// A change of several parts, each as it reads now: as it was asked, not, or none when what was
    /// read does not tell. Done when every part is as asked.
    pub(crate) fn as_asked(parts: &[(&str, Option<bool>)]) -> Back<()> {
        if parts.iter().all(|(_, held)| *held == Some(true)) {
            return Back::Made(());
        }
        let said: Vec<String> = [
            ("as asked", Some(true)),
            ("not as asked", Some(false)),
            ("not known", None),
        ]
        .into_iter()
        .filter_map(|(word, state)| {
            let named: Vec<&str> = parts
                .iter()
                .filter(|(_, held)| *held == state)
                .map(|(part, _)| *part)
                .collect();
            (!named.is_empty()).then(|| format!("{word}: {}", named.join(", ")))
        })
        .collect();
        Back::Unseen(format!("read back, {}", said.join("; ")))
    }
}

/// How the write ended: what it made, and the words that come before its answer when it was cut and
/// read back (empty when the program answered). An error is the whole sentence. `what` is what may
/// have been done (`the ticket was created`), `look` what to look at when it is not known; `read`
/// is asked only of a write that was cut, and given two thirds of the time of a call, so that the
/// whole is answered within a minute.
pub(crate) async fn settled<T>(
    written: Result<T, Unwritten>,
    (what, look): (&str, &str),
    read: impl Future<Output = Result<Back<T>, String>>,
) -> Result<(T, String), String> {
    let cut = match written {
        Ok(made) => return Ok((made, String::new())),
        Err(Unwritten::Refused(why)) => return Err(why),
        Err(Unwritten::Cut(cut)) => cut,
    };
    let seen = match within(read).await {
        Ok(Back::Made(made)) => return Ok((made, format!("{cut}, but, read back, it is done. "))),
        Ok(Back::Not(said)) => return Err(format!("{said} ({cut})")),
        Ok(Back::Unseen(seen)) => seen,
        Err(why) => format!("it could not be read back ({why})"),
    };
    Err(unknown(what, &format!("{cut}; {seen}"), look))
}

/// `read`, cut after two thirds of the time a call of a forge is given.
pub(crate) async fn within<T>(read: impl Future<Output = Result<T, String>>) -> Result<T, String> {
    let time: Duration = forge::gh_time() * 2 / 3;
    tokio::time::timeout(time, read)
        .await
        .unwrap_or_else(|_| Err(forge::no_answer(time)))
}

/// The earliest time, in milliseconds, of a thing the write that starts now makes.
pub(crate) fn since() -> u64 {
    now_ms().saturating_sub(SKEW_MS)
}

/// Whether a text read back is the one sent: masked as a read is, its line ends and the blanks
/// around its lines not counting.
pub(crate) fn same_text(read: &str, sent: &str) -> bool {
    let (read, sent) = (masked(read), masked(sent));
    let lines = |text: &str| -> Vec<String> {
        text.trim()
            .lines()
            .map(|line| line.trim_end().to_owned())
            .collect()
    };
    lines(&read) == lines(&sent)
}

/// Whether a list read back (labels, people) holds every one of `add` and none of `remove`,
/// whatever their case.
pub(crate) fn same_list(held: &[String], add: &[String], remove: &[String]) -> bool {
    let holds = |name: &String| held.iter().any(|held| held.eq_ignore_ascii_case(name));
    add.iter().all(holds) && !remove.iter().any(holds)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASK: (&str, &str) = ("the ticket was created", "look for it");

    async fn cut(read: Result<Back<u8>, String>) -> Result<(u8, String), String> {
        let written = Err(Unwritten::Cut("gh issue create: no answer in 30 s".into()));
        settled(written, ASK, async { read }).await
    }

    #[tokio::test]
    async fn a_cut_write_is_never_said_to_have_failed() {
        let (made, said) = cut(Ok(Back::Made(7))).await.unwrap();
        assert_eq!(made, 7);
        assert_eq!(
            said,
            "gh issue create: no answer in 30 s, but, read back, it is done. "
        );
        for read in [
            Ok(Back::Unseen("none was found".into())),
            Ok(Back::only(vec![("#1".into(), 1), ("#2".into(), 2)], "none")),
            Err("HTTP 502".to_owned()),
        ] {
            let said = cut(read).await.unwrap_err();
            assert!(is_unknown(&said), "{said}");
            assert!(
                said.ends_with("look for it before asking for it again"),
                "{said}"
            );
        }
    }

    #[tokio::test]
    async fn a_refusal_is_said_at_once_and_reads_nothing() {
        let refused = Err::<u8, _>(Unwritten::Refused("gh issue create failed: no".into()));
        let read = async { Err("nothing is read back".to_owned()) };
        let said = settled(refused, ASK, read).await.unwrap_err();
        assert_eq!(said, "gh issue create failed: no");
        assert!(!is_unknown(&said));
    }

    #[test]
    fn a_change_is_done_when_every_part_of_it_is_as_asked() {
        assert!(matches!(
            Back::as_asked(&[("its title", Some(true))]),
            Back::Made(())
        ));
        let Back::Unseen(said) = Back::as_asked(&[
            ("its title", Some(true)),
            ("its text", Some(false)),
            ("its assignee", None),
        ]) else {
            panic!("not every part is as asked");
        };
        assert_eq!(
            said,
            "read back, as asked: its title; not as asked: its text; not known: its assignee"
        );
    }
}

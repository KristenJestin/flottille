//! The one rule for a write to a forge or a tracker that is cut off (#2354, `docs/forges.md`, "A
//! write cut off"). A program that did not answer in time, or was killed, says nothing of what it
//! did: the write is an **unknown outcome, never a failure**. It is read back, and the answer is the
//! thing made when it is found; else that it is not known whether it was done, with what to look
//! for. A refusal of the program stays one, said at once. Nothing here writes: what was cut is
//! never sent again, that is the caller's to ask.

use std::time::Duration;

use flottille_core::store::now_ms;

use crate::forge::{self, Gh, budget, masked, masked_cut};
use crate::mcp::Outcome;
use crate::posts::Recorded;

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
    /// The answer of a write that nothing reads back: a refusal as it is; a cut one as unknown,
    /// `what` being what may be (`the run was started`) and `look` what to look at.
    pub(crate) fn unread(self, what: &str, look: &str) -> Undone {
        match self {
            Unwritten::Refused(why) => Undone::Failed(why),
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

/// How a write that is not done, or not known to be, is answered: its whole sentence.
#[derive(Debug)]
pub(crate) enum Undone {
    /// It was refused, or read back as not done.
    Failed(String),
    /// Nobody knows (`Outcome::Unknown`).
    Unknown(String),
}

impl Undone {
    pub(crate) fn text(self) -> String {
        match self {
            Undone::Failed(why) | Undone::Unknown(why) => why,
        }
    }

    pub(crate) fn is_unknown(&self) -> bool {
        matches!(self, Undone::Unknown(_))
    }

    /// The same, a failure said by `say`: an unknown outcome's sentence stands alone.
    pub(crate) fn failed_as(self, say: impl FnOnce(String) -> String) -> Undone {
        match self {
            Undone::Failed(why) => Undone::Failed(say(why)),
            unknown => unknown,
        }
    }
}

impl From<String> for Undone {
    fn from(why: String) -> Undone {
        Undone::Failed(why)
    }
}

impl From<Undone> for Outcome {
    fn from(undone: Undone) -> Outcome {
        match undone {
            Undone::Failed(why) => Outcome::Failed(why),
            Undone::Unknown(why) => Outcome::Unknown(why),
        }
    }
}

/// `it is not known whether <what>: <why>; <look> before asking for it again`.
pub(crate) fn unknown(what: &str, why: &str, look: &str) -> Undone {
    Undone::Unknown(format!(
        "it is not known whether {what}: {why}; {look} before asking for it again"
    ))
}

/// What a write through a command line printed, or why it has no answer: the one reading of `gh`,
/// `bkt` and `acli`. `shown` is the call as it is said (`gh pr create`), `missing` what is said when
/// the program is not there.
pub(crate) fn answered(
    shown: &str,
    ran: Result<(bool, String, String), Gh>,
    missing: &str,
) -> Result<String, Unwritten> {
    match ran {
        Ok((true, stdout, _)) => Ok(stdout),
        Ok((false, stdout, stderr)) => {
            let said = stderr
                .lines()
                .chain(stdout.lines())
                .find(|line| !line.trim().is_empty())
                .unwrap_or_default();
            let why = format!("{shown} failed: {}", masked_cut(said, 300));
            Err(match lost(&stderr) || lost(&stdout) {
                true => Unwritten::Cut(why),
                false => Unwritten::Refused(why),
            })
        }
        Err(Gh::Missing) => Err(Unwritten::Refused(missing.to_owned())),
        Err(Gh::Failed(why)) if budget::waits(&why) => Err(Unwritten::Refused(why)),
        Err(Gh::Failed(why)) => Err(Unwritten::Refused(format!("{shown}: {why}"))),
        Err(Gh::Cut(why)) => Err(Unwritten::Cut(format!("{shown}: {why}"))),
    }
}

/// The statuses that say nothing of what the service did with a request it was given: its own
/// failure, or a gateway's before it.
const LOST: [(u16, &str); 4] = [
    (500, "internal server error"),
    (502, "bad gateway"),
    (503, "service unavailable"),
    (504, "gateway time"),
];

pub(crate) fn lost_status(status: u16) -> bool {
    LOST.iter().any(|(lost, _)| *lost == status)
}

/// Whether a program's error says the request was sent and its answer lost: a gateway's error, a
/// connection that broke, a time-out of its own. One that never connected sent nothing.
pub(crate) fn lost(said: &str) -> bool {
    let said = said.to_ascii_lowercase();
    let holds = |words: &[&str]| words.iter().any(|word| said.contains(word));
    if holds(&[
        "dial tcp",
        "tls handshake",
        "no such host",
        "connection refused",
    ]) {
        return false;
    }
    LOST.iter().any(|(status, reason)| {
        said.contains(&format!("http {status}")) || said.contains(&format!("{status} {reason}"))
    }) || holds(&[
        "unexpected eof",
        ": eof",
        "connection reset",
        "broken pipe",
        "i/o timeout",
        "timeout awaiting",
        "timeout exceeded",
        "deadline exceeded",
        "timed out",
    ])
}

/// What was there when a write was asked, which is never taken for what it made.
pub(crate) struct Before<'a> {
    /// What Flottille recorded as posted on the item.
    pub(crate) recorded: &'a Recorded,
    /// The earliest time of a thing the write makes (`since`).
    pub(crate) since: u64,
    /// How many the same call had already posted, alike in every way.
    pub(crate) posted: usize,
}

/// A thing read back that may be the one a cut write made.
pub(crate) struct Candidate<T> {
    /// How it is named when it is not chosen.
    pub(crate) name: String,
    /// When it was made, in milliseconds, when what was read says it.
    pub(crate) at: Option<u64>,
    pub(crate) made: T,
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

    /// The one of `found` made at `since` or later, or `none` when there is none. The oldest
    /// `known` of them were there before the write. Several left are all named and none is chosen;
    /// one with no date is never taken, and is named.
    pub(crate) fn since(
        found: Vec<Candidate<T>>,
        (since, known): (u64, usize),
        none: &str,
    ) -> Back<T> {
        let (mut dated, undated): (Vec<_>, Vec<_>) =
            found.into_iter().partition(|one| one.at.is_some());
        dated.retain(|one| one.at.is_some_and(|at| at >= since));
        dated.sort_by_key(|one| one.at);
        dated.drain(..known.min(dated.len()));
        let named = |all: &[Candidate<T>]| {
            all.iter()
                .map(|one| one.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        };
        match (dated.len(), undated.is_empty()) {
            (0, true) => Back::Unseen(none.to_owned()),
            (0, false) => Back::Unseen(format!(
                "{none}; when these were made could not be read: {}",
                named(&undated)
            )),
            (1, _) => Back::Made(dated.remove(0).made),
            (count, _) => {
                Back::Unseen(format!("{count} may be the one it made: {}", named(&dated)))
            }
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
) -> Result<(T, String), Undone> {
    let cut = match written {
        Ok(made) => return Ok((made, String::new())),
        Err(Unwritten::Refused(why)) => return Err(Undone::Failed(why)),
        Err(Unwritten::Cut(cut)) => cut,
    };
    let seen = match within(read).await {
        Ok(Back::Made(made)) => return Ok((made, format!("{cut}, but, read back, it is done. "))),
        Ok(Back::Not(said)) => return Err(Undone::Failed(format!("{said} ({cut})"))),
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

    async fn cut(read: Result<Back<u8>, String>) -> Result<(u8, String), Undone> {
        let written = Err(Unwritten::Cut("gh issue create: no answer in 30 s".into()));
        settled(written, ASK, async { read }).await
    }

    fn one(number: u8, at: Option<u64>) -> Candidate<u8> {
        Candidate {
            name: format!("#{number}"),
            at,
            made: number,
        }
    }

    #[test]
    fn what_was_there_before_the_call_is_never_taken_for_what_it_made() {
        // Older than the call, then one the same call had posted, then the one it made.
        let found = || vec![one(3, Some(9)), one(1, Some(2)), one(2, Some(7))];
        assert!(matches!(
            Back::since(found(), (5, 1), "none"),
            Back::Made(3)
        ));
        assert!(matches!(
            Back::since(found(), (5, 2), "none"),
            Back::Unseen(_)
        ));
        let Back::Unseen(said) = Back::since(vec![one(4, None)], (5, 0), "none") else {
            panic!("one with no date is not taken");
        };
        assert!(said.contains("#4"), "{said}");
    }

    #[test]
    fn an_answer_lost_on_its_way_is_told_from_a_refusal() {
        for said in [
            "HTTP 502: Bad Gateway (https://api.github.com/graphql)",
            "Error: 503 Service Unavailable",
            "Post \"https://api.github.com/graphql\": unexpected EOF",
            "read tcp 192.0.2.1:5->192.0.2.2:443: read: connection reset by peer",
            "net/http: request canceled (Client.Timeout exceeded while awaiting headers)",
        ] {
            assert!(lost(said), "{said}");
        }
        for said in [
            "HTTP 422: Validation Failed",
            "Error: 400 Bad Request: the title says 502 words",
            "Post \"https://api.github.com/graphql\": dial tcp: i/o timeout",
        ] {
            assert!(!lost(said), "{said}");
        }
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
            Ok(Back::since(
                vec![one(1, Some(9)), one(2, Some(9))],
                (5, 0),
                "none",
            )),
            Ok(Back::since(vec![one(1, None)], (5, 0), "none")),
            Err("HTTP 502".to_owned()),
        ] {
            let undone = cut(read).await.unwrap_err();
            assert!(undone.is_unknown(), "{undone:?}");
            let said = undone.text();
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
        let undone = settled(refused, ASK, read).await.unwrap_err();
        assert!(!undone.is_unknown());
        assert_eq!(undone.text(), "gh issue create failed: no");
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

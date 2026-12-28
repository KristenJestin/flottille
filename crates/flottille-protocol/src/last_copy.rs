//! The words of a document read from its last copy, its machine not answering (`docs/documents.md`,
//! "Machines are one"): the same for the window and the phone.

use std::time::Duration;

/// How long a link just lost is waited for before a copy is shown in its document's place: a
/// moment without it is no machine that is off.
pub const JUST_LOST: Duration = Duration::from_secs(3);

/// What is known of a machine that does not answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Known<'a> {
    /// It is off since then, on the reader's clock: `14:05`.
    OffSince(&'a str),
    /// It runs a version that is not understood here.
    NeedsUpdate,
    /// Nothing: the reader is the one cut from the others.
    Nothing,
}

/// `laptop is offline since 14:05`.
pub fn unreachable(machine: &str, known: Known) -> String {
    match known {
        Known::OffSince(time) => format!("{machine} is offline since {time}"),
        Known::NeedsUpdate => format!("{machine} needs an update"),
        Known::Nothing => format!("{machine} is not reachable"),
    }
}

/// The line over the text: `from`, when what it says was written.
pub fn line(unreachable: &str, from: &str) -> String {
    format!("{unreachable}: this is its last copy, from {from}.")
}

/// In place of its versions.
pub fn versions(unreachable: &str) -> String {
    format!("{unreachable}, and the versions of this document are there alone.")
}

/// What the header says of what the user wrote meanwhile.
pub fn kept(machine: &str) -> String {
    format!("Kept here until {machine} is back")
}

/// What is said of a version put back meanwhile.
pub fn goes_back(version: u64, machine: &str) -> String {
    format!("Version {version} goes back once {machine} has it")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_last_copy_says_what_is_known_of_its_machine_and_when_it_is_from() {
        let off = unreachable("laptop", Known::OffSince("14:05"));
        assert_eq!(
            line(&off, "14:02"),
            "laptop is offline since 14:05: this is its last copy, from 14:02."
        );
        assert_eq!(
            versions(&off),
            "laptop is offline since 14:05, and the versions of this document are there alone."
        );
        let cut = unreachable("laptop", Known::Nothing);
        assert_eq!(
            line(&cut, "Yesterday 18:40"),
            "laptop is not reachable: this is its last copy, from Yesterday 18:40."
        );
        let old = unreachable("laptop", Known::NeedsUpdate);
        assert_eq!(old, "laptop needs an update");
    }
}

//! The words of a document sent to a ticket or a pull request (`docs/documents.md`, "Out of its
//! page"): the same for the window and the phone.

/// What it is about: the title of what asks where.
pub const WHERE: &str = "Send to a ticket or a pull request";
/// What the field that finds one takes.
pub const TYPED: &str = "A number or a few words";
/// The headings of what is found.
pub const PROJECTS: &str = "Projects";
pub const TICKETS: &str = "Tickets";
pub const PULLS: &str = "Pull requests";
/// The most found under a heading, with nothing typed and with something.
pub const LISTED: usize = 8;
pub const FOUND: usize = 20;
/// What sends it, and what that says meanwhile.
pub const SEND: &str = "Send the comment";
pub const SENDING: &str = "Sending…";
/// Why a machine of before sends none.
pub const OLDER: &str = "that machine runs an older Flottille: update it to send from it";

/// What asks where, of `project` once it is known; `several` were there to choose from.
pub fn asked(project: Option<&str>, several: bool) -> String {
    match project {
        Some(project) if several => format!("{WHERE} of {project}"),
        None if several => format!("{WHERE}: which project?"),
        _ => WHERE.to_owned(),
    }
}

/// What is said when nothing is found, with something `typed` or not.
pub fn nothing(project: Option<&str>, typed: bool) -> String {
    match project {
        _ if typed => "Nothing matches what is typed.".to_owned(),
        None => "No project has a ticket or a pull request to send it to.".to_owned(),
        Some(project) => format!("No ticket nor pull request of {project} was read yet."),
    }
}

/// The question over the exact text: `kind` is `pull` or `ticket`, `label` `#12` or `ABC-1`.
pub fn question(kind: &str, label: &str) -> String {
    match kind {
        "pull" => format!("Comment on the pull request {label}?"),
        _ => format!("Comment on the ticket {label}?"),
    }
}

/// What goes, and who sees it.
pub fn sentence(title: &str, version: u64, label: &str) -> String {
    format!(
        "{}. Everyone who reads {label} will see it.",
        of(title, version)
    )
}

/// `The week, version 2`.
pub fn of(title: &str, version: u64) -> String {
    format!("{title}, version {version}")
}

/// Why a text is too long, `why`, with what is left to do: `first`, a sentence with no end.
pub fn too_long(why: &str, first: &str) -> String {
    format!("{why} {first}, or copy the part that matters.")
}

/// What opens the item it was sent to, or may have been.
pub fn open(label: &str) -> String {
    format!("Open {label}")
}

/// It is there.
pub fn sent(label: &str) -> String {
    format!("Sent to {label}")
}

/// It is not.
pub fn not_sent(label: &str) -> String {
    format!("Not sent to {label}")
}

/// Nobody knows.
pub fn lost(label: &str) -> String {
    format!("It may have been sent: its answer was lost. Look at {label} before you send it again.")
}

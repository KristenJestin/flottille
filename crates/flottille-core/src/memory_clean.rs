//! The clean check of a global entry (`docs/memory.md`, "Global or project", D9): a global entry
//! is read in every project on every machine, so it names nothing proper to any project the
//! machine knows. It catches the plain cases; it is not a proof.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;

/// What is proper to one project, as the clean check looks for it.
#[derive(Clone, Debug, Default)]
pub struct Proper {
    pub project: String,
    /// Looked for whole, whatever their case: its name, its repositories' names, its private
    /// words.
    pub words: Vec<String>,
    /// Folders a path inside of is the project's: its folder, its workspaces'.
    pub folders: Vec<PathBuf>,
    /// The hosts of its forges, tracker and remotes, but the public forges every project shares.
    pub hosts: Vec<String>,
    /// The keys of its tracker's tickets (`WEB` of `WEB-41`).
    pub keys: Vec<String>,
    /// Its workspaces' branches.
    pub branches: Vec<String>,
}

/// Everything the clean check knows of this machine.
#[derive(Clone, Debug, Default)]
pub struct Known {
    pub projects: Vec<Proper>,
    /// The names of the vault's entries.
    pub vault: Vec<String>,
    pub home: Option<PathBuf>,
}

/// One thing found that a global entry may not hold, as the text writes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub text: String,
    /// The project it belongs to, when it is one's.
    pub project: Option<String>,
    /// What it is, when it is no project's: `a ticket or pull request`, `a commit`…
    pub what: &'static str,
}

/// The hosts of forges every project may be on: they say nothing of one project alone.
pub const PUBLIC_HOSTS: [&str; 5] = [
    "github.com",
    "bitbucket.org",
    "gitlab.com",
    "atlassian.net",
    "codeberg.org",
];

static TICKET: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:^|[^&#])(#\d+)\b").expect("a valid expression"));
static COMMIT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b([0-9a-f]{7,40})\b").expect("a valid expression"));
static URL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b[a-z][a-z0-9+.-]*://[^\s`'\x22<>)]+").expect("a valid expression")
});

/// Whether `word` stands whole in `text` at `at`, `len` bytes long: no letter, digit nor `_`
/// either side.
fn whole(text: &str, at: usize, len: usize) -> bool {
    let word_char = |c: char| c.is_alphanumeric() || c == '_';
    !text[..at].chars().next_back().is_some_and(word_char)
        && !text[at + len..].chars().next().is_some_and(word_char)
}

/// Each place `needle` stands whole in `text`, whatever its case: its start and its length in
/// `text`.
fn occurrences(text: &str, needle: &str) -> Vec<(usize, usize)> {
    let needle = needle.trim();
    if needle.is_empty() {
        return Vec::new();
    }
    // Lower-casing keeps the byte offsets of the ASCII and of most scripts; where it does not,
    // the text is searched as it is.
    let lower = text.to_lowercase();
    let wanted = needle.to_lowercase();
    let (haystack, same) = match lower.len() == text.len() {
        true => (lower.as_str(), true),
        false => (text, false),
    };
    let wanted = if same { wanted.as_str() } else { needle };
    haystack
        .match_indices(wanted)
        .map(|(at, _)| (at, wanted.len()))
        .filter(|(at, len)| text.is_char_boundary(*at) && whole(text, *at, *len))
        .collect()
}

/// The paths of `text`: its words that hold a `/`, the punctuation around them left out.
fn paths(text: &str) -> Vec<(usize, &str)> {
    let mut found = Vec::new();
    let mut at = 0;
    for word in text.split_inclusive(char::is_whitespace) {
        let start = at;
        at += word.len();
        let trimmed = word.trim_end();
        let head = trimmed
            .find(|c: char| !matches!(c, '`' | '\'' | '"' | '(' | '[' | '<' | '*'))
            .unwrap_or(trimmed.len());
        let inner = trimmed[head..].trim_end_matches(|c: char| {
            matches!(
                c,
                '`' | '\'' | '"' | ')' | ']' | '>' | ',' | ';' | ':' | '.' | '!' | '?' | '*'
            )
        });
        let inner = inner.strip_suffix("'s").unwrap_or(inner);
        if inner.contains('/') && !inner.contains("://") && inner.len() > 1 {
            found.push((start + head, inner));
        }
    }
    found
}

/// Whether `path`, as an entry writes it, is inside `folder`.
fn inside(path: &str, folder: &Path, home: Option<&Path>) -> bool {
    let path = match (path.strip_prefix("~/"), home) {
        (Some(rest), Some(home)) => home.join(rest),
        _ => PathBuf::from(path),
    };
    if path.is_absolute() {
        return path.starts_with(folder);
    }
    // A relative path is the project's when it leads to something there.
    !path
        .components()
        .any(|part| matches!(part, std::path::Component::ParentDir))
        && folder.join(&path).exists()
}

/// Whether the byte `at` is outside every span of `taken`.
fn free(taken: &[(usize, usize)], at: usize) -> bool {
    !taken.iter().any(|(start, end)| at >= *start && at < *end)
}

/// What of `texts` a global entry may not hold, each once, in the order found.
pub fn found(known: &Known, texts: &[&str]) -> Vec<Found> {
    let mut found: Vec<Found> = Vec::new();
    let mut add = |text: &str, project: Option<&str>, what: &'static str| {
        if !found
            .iter()
            .any(|known| known.text.eq_ignore_ascii_case(text))
        {
            found.push(Found {
                text: text.to_owned(),
                project: project.map(str::to_owned),
                what,
            });
        }
    };
    for text in texts {
        // What an address, a path or a ticket already holds is said once, by it.
        let mut taken: Vec<(usize, usize)> = Vec::new();
        for url in URL.find_iter(text) {
            let address = url
                .as_str()
                .trim_end_matches(['.', ',', ';', ':', '!', '?']);
            let rest = address.split_once("://").map_or("", |(_, rest)| rest);
            let host = rest.split('/').next().unwrap_or("");
            let host = host
                .rsplit_once('@')
                .map_or(host, |(_, host)| host)
                .to_lowercase();
            let public = PUBLIC_HOSTS
                .iter()
                .any(|public| host == *public || host.ends_with(&format!(".{public}")));
            let owner = known.projects.iter().find(|proper| {
                proper
                    .hosts
                    .iter()
                    .any(|known| host == known.to_lowercase())
                    || proper
                        .words
                        .iter()
                        .any(|word| rest.split('/').any(|part| part.eq_ignore_ascii_case(word)))
            });
            match owner {
                Some(proper) => add(address, Some(&proper.project), ""),
                None if !public => add(address, None, "an address"),
                None => continue,
            }
            taken.push((url.start(), url.end()));
        }
        for (at, path) in paths(text) {
            if !free(&taken, at) {
                continue;
            }
            let first = path
                .trim_start_matches("./")
                .split('/')
                .next()
                .unwrap_or("");
            let owner = known.projects.iter().find(|proper| {
                proper
                    .words
                    .iter()
                    .any(|word| word.eq_ignore_ascii_case(first))
                    || proper
                        .folders
                        .iter()
                        .any(|folder| inside(path, folder, known.home.as_deref()))
                    || proper.branches.iter().any(|branch| branch == path)
            });
            let in_home = known
                .home
                .as_deref()
                .is_some_and(|home| path.starts_with("~/") || Path::new(path).starts_with(home));
            match owner {
                Some(proper) => add(path, Some(&proper.project), ""),
                None if in_home => add(path, None, "a path in the home"),
                None => continue,
            }
            taken.push((at, at + path.len()));
        }
        for proper in &known.projects {
            for key in &proper.keys {
                let ticket = Regex::new(&format!(r"\b{}-\d+\b", regex::escape(key)))
                    .expect("an escaped key");
                for ticket in ticket.find_iter(text) {
                    if free(&taken, ticket.start()) {
                        add(ticket.as_str(), Some(&proper.project), "");
                        taken.push((ticket.start(), ticket.end()));
                    }
                }
            }
        }
        // The longest first: `orbit-web` is said, not the `orbit` it holds.
        let mut needles: Vec<(&str, Option<&str>)> = Vec::new();
        for proper in &known.projects {
            let project = Some(proper.project.as_str());
            for needle in proper
                .words
                .iter()
                .chain(&proper.hosts)
                .chain(&proper.branches)
            {
                needles.push((needle, project));
            }
        }
        needles.extend(known.vault.iter().map(|name| (name.as_str(), None)));
        needles.sort_by_key(|(needle, _)| std::cmp::Reverse(needle.len()));
        for (needle, project) in needles {
            for (at, len) in occurrences(text, needle) {
                if free(&taken, at) {
                    add(&text[at..at + len], project, "a vault entry");
                    taken.push((at, at + len));
                }
            }
        }
        for ticket in TICKET.captures_iter(text) {
            let ticket = ticket.get(1).expect("a group");
            if free(&taken, ticket.start()) {
                add(ticket.as_str(), None, "a ticket or pull request");
            }
        }
        for commit in COMMIT.captures_iter(text) {
            let commit = commit.get(1).expect("a group");
            let hex = commit.as_str();
            // A commit holds letters and digits; a word of the letters a to f alone is a word.
            if free(&taken, commit.start())
                && hex.chars().any(|c| c.is_ascii_digit())
                && hex.chars().any(|c| c.is_ascii_alphabetic())
            {
                add(hex, None, "a commit");
            }
        }
    }
    found
}

/// Why a global write that holds `found` is refused, saying what it found and why; `None` when
/// it found nothing.
pub fn refusal(found: &[Found]) -> Option<String> {
    if found.is_empty() {
        return None;
    }
    let mut projects: Vec<&str> = Vec::new();
    let mut said = Vec::new();
    for one in found {
        match &one.project {
            Some(project) => {
                if !projects.contains(&project.as_str()) {
                    projects.push(project);
                }
                said.push(format!("`{}`", one.text));
            }
            None => said.push(format!("`{}` ({})", one.text, one.what)),
        }
    }
    let names = match said.len() {
        1 => said[0].clone(),
        n => format!("{} and {}", said[..n - 1].join(", "), said[n - 1]),
    };
    let belong = match projects.len() {
        0 => String::new(),
        1 => format!(", proper to project {}", projects[0]),
        _ => format!(", proper to projects {}", projects.join(", ")),
    };
    Some(format!(
        "refused: names {names}{belong}: a global entry is read in every project. Write it in \
         the project (scope project), or in general words."
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known(folder: &Path) -> Known {
        Known {
            projects: vec![
                Proper {
                    project: "web".into(),
                    words: vec!["web".into(), "storefront".into(), "Globex".into()],
                    folders: vec![folder.to_path_buf()],
                    hosts: vec!["git.example.org".into()],
                    keys: vec!["WEB".into()],
                    branches: vec!["fix/upload-retry".into()],
                },
                Proper {
                    project: "orbit".into(),
                    words: vec!["orbit".into()],
                    ..Proper::default()
                },
            ],
            vault: vec!["deploy-key".into()],
            home: Some(PathBuf::from("/home/someone")),
        }
    }

    fn texts(known: &Known, text: &str) -> Vec<String> {
        found(known, &[text])
            .into_iter()
            .map(|found| found.text)
            .collect()
    }

    #[test]
    fn a_projects_names_and_words_are_found_whole_whatever_their_case() {
        let folder = tempfile::tempdir().unwrap();
        let known = known(folder.path());
        assert_eq!(
            texts(&known, "Orbit's logs and the WEB build"),
            ["Orbit", "WEB"]
        );
        assert_eq!(texts(&known, "sent to globex weekly"), ["globex"]);
        // A word inside another is not the name.
        assert!(texts(&known, "webhooks of the application").is_empty());
        assert_eq!(
            found(&known, &["orbit"])[0].project.as_deref(),
            Some("orbit")
        );
    }

    #[test]
    fn paths_of_a_project_or_the_home_are_found() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(folder.path().join("src/upload")).unwrap();
        let known = known(folder.path());
        assert_eq!(texts(&known, "see `web/src/upload`."), ["web/src/upload"]);
        assert_eq!(texts(&known, "in src/upload, retry"), ["src/upload"]);
        let inside = format!("{}/src/upload", folder.path().display());
        assert_eq!(texts(&known, &format!("at {inside}")), [inside.as_str()]);
        assert_eq!(
            texts(&known, "edit ~/.config/tool.toml"),
            ["~/.config/tool.toml"]
        );
        assert_eq!(
            found(&known, &["/home/someone/notes.md"])[0].what,
            "a path in the home"
        );
        // A path that leads nowhere known is general.
        assert!(texts(&known, "a lib/ folder holds src/lib.rs and/or tests").is_empty());
        assert_eq!(texts(&known, "on fix/upload-retry"), ["fix/upload-retry"]);
    }

    #[test]
    fn tickets_commits_hosts_and_vault_entries_are_found() {
        let folder = tempfile::tempdir().unwrap();
        let known = known(folder.path());
        assert_eq!(
            texts(&known, "as #212 said, and acme/app#9"),
            ["#212", "#9"]
        );
        assert_eq!(texts(&known, "WEB-41 again"), ["WEB-41"]);
        // A key that is no tracker's is a word: UTF-8, SHA-256.
        assert!(texts(&known, "UTF-8 and SHA-256 and ISO-8601").is_empty());
        assert_eq!(texts(&known, "fixed in 3f9a2c1d"), ["3f9a2c1d"]);
        assert!(texts(&known, "a decade, 2024125 times, deadbeef").is_empty());
        assert_eq!(
            texts(&known, "pushed to https://git.example.org/team/app.git"),
            ["https://git.example.org/team/app.git"]
        );
        assert_eq!(texts(&known, "on git.example.org"), ["git.example.org"]);
        assert_eq!(
            texts(&known, "ask https://internal.test/x."),
            ["https://internal.test/x"]
        );
        // A public forge is every project's.
        assert!(texts(&known, "https://github.com/ rate-limits GraphQL").is_empty());
        assert_eq!(
            texts(&known, "rotate the deploy-key monthly"),
            ["deploy-key"]
        );
    }

    #[test]
    fn a_refusal_says_what_it_found_and_why() {
        let folder = tempfile::tempdir().unwrap();
        let known = known(folder.path());
        let found = found(
            &known,
            &["retry in web/src/upload", "after #212 and 3f9a2c1d"],
        );
        let why = refusal(&found).unwrap();
        assert_eq!(
            why,
            "refused: names `web/src/upload`, `#212` (a ticket or pull request) and `3f9a2c1d` \
             (a commit), proper to project web: a global entry is read in every project. Write \
             it in the project (scope project), or in general words."
        );
        assert_eq!(refusal(&[]), None);
    }
}

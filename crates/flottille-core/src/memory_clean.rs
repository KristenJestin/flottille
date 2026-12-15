//! The clean check of a global entry (`docs/memory.md`, "Global or project", D9): a global entry
//! is read in every project on every machine, so it names nothing proper to any project the
//! machine knows. It catches the plain cases; it is not a proof.
//!
//! The text is read folded: invisible characters left out, full-width letters as their plain
//! ones, each folded character keeping where it stands in the text, so that what is found is
//! said as the text writes it. Words are compared a character at a time, whatever their case.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;

/// What is proper to one project, as the clean check looks for it.
#[derive(Clone, Debug, Default)]
pub struct Proper {
    /// Its name, and its folder's.
    pub names: Vec<String>,
    /// Its repositories' names, and their `owner/name` on their forges.
    pub repositories: Vec<String>,
    /// Its private words (`[memory] private`).
    pub private: Vec<String>,
    /// Folders a path inside of is the project's: its folder, its workspaces'.
    pub folders: Vec<PathBuf>,
    /// The hosts of its forges, tracker and remotes, but the public forges every project shares.
    pub hosts: Vec<String>,
    /// The keys of its tracker's tickets (`WEB` of `WEB-41`).
    pub keys: Vec<String>,
    /// Its workspaces' branches.
    pub branches: Vec<String>,
    /// Its repositories' base branches: words of every project, never looked for.
    pub bases: Vec<String>,
}

/// Everything the clean check knows of this machine.
#[derive(Clone, Debug, Default)]
pub struct Known {
    pub projects: Vec<Proper>,
    /// The names of the vault's entries.
    pub vault: Vec<String>,
    pub home: Option<PathBuf>,
}

/// One thing found that a global entry may not hold: as the text writes it, and what it is
/// (`a private word`), never whose.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub text: String,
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

/// Branch names every project has: never a word of one.
const COMMON_BRANCHES: [&str; 6] = ["main", "master", "dev", "develop", "trunk", "HEAD"];

/// The shortest name also found as a plural (`Globexes`).
const PLURAL: usize = 5;

/// The longest name looked for as a whole word only: a longer one is also found joined to
/// another (`OrbitWeb`, `orbit_web`) or as a plural (`Globexes`).
const SHORT: usize = 3;

static TICKET: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:^|[^&#])(#\d+)\b").expect("a valid expression"));
static COMMIT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:^|[^#\w])([0-9a-fA-F]{7,40})\b").expect("a valid expression"));
static URL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b[a-z][a-z0-9+.-]*://[^\s`'\x22<>)]+").expect("a valid expression")
});
/// An address of a private network, with its port if any: 10/8, 172.16/12, 192.168/16, 127/8,
/// fc00::/7.
static PRIVATE_ADDRESS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?ix)
        \b(?:
            (?:10|127)\.\d{1,3}\.\d{1,3}\.\d{1,3}
          | 192\.168\.\d{1,3}\.\d{1,3}
          | 172\.(?:1[6-9]|2\d|3[01])\.\d{1,3}\.\d{1,3}
          | f[cd][0-9a-f]{2}:[0-9a-f:]*[0-9a-f]
        )(?::\d{1,5})?\b",
    )
    .expect("a valid expression")
});
/// A host named under a private suffix (`.local`, `.lan`, `.internal`, `.corp`, `.home`), with
/// its port if any.
static PRIVATE_NAME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b([a-z0-9-]+)(?:\.[a-z0-9-]+)*\.(?:local|lan|internal|corp|home)(?::\d{1,5})?\b",
    )
    .expect("a valid expression")
});
/// What code writes before `.home` or `.local` that is no host: `user.home`, `this.local`.
const CODE_WORDS: [&str; 12] = [
    "user", "this", "self", "os", "sys", "system", "java", "process", "env", "window", "document",
    "super",
];
/// A path of a Windows home: `C:\Users\…`.
static WINDOWS_HOME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)\b[a-z]:\\users\\[^\s`'"<>|]+"#).expect("a valid expression")
});

/// Characters that show nothing: left out of the folded text.
fn invisible(c: char) -> bool {
    matches!(c, '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
        | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
}

/// A full-width form as its plain character (`Ｇ` as `G`).
fn plain(c: char) -> char {
    match c {
        '\u{ff01}'..='\u{ff5e}' => char::from_u32(c as u32 - 0xfee0).unwrap_or(c),
        '\u{3000}' => ' ',
        other => other,
    }
}

/// A text folded, each character of it with where it stands in the original.
struct Folded<'a> {
    original: &'a str,
    text: String,
    /// For each character of `text`: its byte in `text`, and its bytes in `original`.
    spans: Vec<(usize, usize, usize)>,
}

impl<'a> Folded<'a> {
    fn of(original: &'a str) -> Folded<'a> {
        let mut text = String::with_capacity(original.len());
        let mut spans = Vec::new();
        for (at, c) in original.char_indices() {
            if invisible(c) {
                continue;
            }
            spans.push((text.len(), at, at + c.len_utf8()));
            text.push(plain(c));
        }
        Folded {
            original,
            text,
            spans,
        }
    }

    /// The original text of the folded bytes `start..end`.
    fn original(&self, start: usize, end: usize) -> &'a str {
        let first = self.spans.partition_point(|span| span.0 < start);
        let last = self.spans.partition_point(|span| span.0 < end);
        match (
            self.spans.get(first),
            last.checked_sub(1).and_then(|l| self.spans.get(l)),
        ) {
            (Some(first), Some(last)) if first.1 <= last.2 => &self.original[first.1..last.2],
            _ => "",
        }
    }
}

/// Two characters the same whatever their case.
fn same(a: char, b: char) -> bool {
    a == b || a.to_lowercase().eq(b.to_lowercase())
}

fn word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Each place `needle` stands as a whole word in `chars`, whatever its case: its folded bytes.
fn whole(chars: &[(usize, char)], end: usize, needle: &str) -> Vec<(usize, usize)> {
    let needle: Vec<char> = needle
        .trim()
        .chars()
        .filter(|c| !invisible(*c))
        .map(plain)
        .collect();
    if needle.is_empty() || needle.len() > chars.len() {
        return Vec::new();
    }
    let mut found = Vec::new();
    for start in 0..=chars.len() - needle.len() {
        let after = start + needle.len();
        if !(0..needle.len()).all(|n| same(chars[start + n].1, needle[n])) {
            continue;
        }
        let before_ok = start == 0 || !word_char(chars[start - 1].1);
        let after_ok = after == chars.len() || !word_char(chars[after].1);
        if before_ok && after_ok {
            let to = chars.get(after).map_or(end, |c| c.0);
            found.push((chars[start].0, to));
        }
    }
    found
}

/// The words of `chars` a name may be joined of: runs of letters and digits, cut where a small
/// letter meets a capital (`OrbitWeb`); each with its folded bytes, lower-cased.
fn segments(chars: &[(usize, char)], end: usize) -> Vec<(usize, usize, String)> {
    let mut segments = Vec::new();
    let mut current: Option<(usize, String)> = None;
    let mut previous: Option<char> = None;
    for (at, c) in chars {
        if c.is_alphanumeric() {
            let cut = previous.is_some_and(char::is_lowercase) && c.is_uppercase();
            if cut && let Some((start, word)) = current.take() {
                segments.push((start, *at, word));
            }
            current
                .get_or_insert_with(|| (*at, String::new()))
                .1
                .extend(c.to_lowercase());
        } else if let Some((start, word)) = current.take() {
            segments.push((start, *at, word));
        }
        previous = Some(*c);
    }
    if let Some((start, word)) = current {
        segments.push((start, end, word));
    }
    segments
}

/// Each place `needle` (longer than `SHORT`) stands in `segments`, whatever its case, its words
/// joined (`orbit_web`, `OrbitWeb`, `orbitweb`) or, from `PLURAL` characters, as a plural: its
/// folded bytes.
fn loose(text: &str, segments: &[(usize, usize, String)], needle: &str) -> Vec<(usize, usize)> {
    let wanted: String = needle
        .chars()
        .filter(|c| !invisible(*c))
        .map(plain)
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    if wanted.is_empty() {
        return Vec::new();
    }
    let mut found = Vec::new();
    for start in 0..segments.len() {
        let mut joined = String::new();
        for (n, segment) in segments[start..].iter().enumerate().take(4) {
            // Words apart (a space, a dash) are two words, not one name: only nothing between
            // them (`OrbitWeb`) or a `_` joins them.
            if n > 0 {
                let previous = segments[start + n - 1].1;
                let between = &text[previous..segment.0];
                if !between.is_empty() && between != "_" {
                    break;
                }
            }
            joined.push_str(&segment.2);
            let plural = wanted.chars().count() >= PLURAL
                && (joined.strip_suffix("es").filter(|s| *s == wanted).is_some()
                    || joined.strip_suffix('s').filter(|s| *s == wanted).is_some());
            if joined == wanted || plural {
                found.push((segments[start].0, segment.1));
                break;
            }
            if joined.len() >= wanted.len() + 2 {
                break;
            }
        }
    }
    found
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
        let inner = trimmed[head..].trim_end_matches([
            '`', '\'', '"', ')', ']', '>', ',', ';', ':', '.', '!', '?', '*',
        ]);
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

/// Whether the folded byte `at` is outside every span of `taken`.
fn free(taken: &[(usize, usize)], at: usize) -> bool {
    !taken.iter().any(|(start, end)| at >= *start && at < *end)
}

/// What of `texts` a global entry may not hold, each once, in the order found.
pub fn found(known: &Known, texts: &[&str]) -> Vec<Found> {
    let mut found: Vec<Found> = Vec::new();
    let mut add = |text: &str, what: &'static str| {
        if !text.is_empty()
            && !found
                .iter()
                .any(|known| known.text.to_lowercase() == text.to_lowercase())
        {
            found.push(Found {
                text: text.to_owned(),
                what,
            });
        }
    };
    let common = |word: &str, proper: &Proper| {
        COMMON_BRANCHES
            .iter()
            .any(|common| common.eq_ignore_ascii_case(word))
            || proper
                .bases
                .iter()
                .any(|base| base.eq_ignore_ascii_case(word))
    };
    for original in texts {
        let folded = Folded::of(original);
        let text = folded.text.as_str();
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
            let host = host.split(':').next().unwrap_or("").to_owned();
            let public = PUBLIC_HOSTS
                .iter()
                .any(|public| host == *public || host.ends_with(&format!(".{public}")));
            let owned = known.projects.iter().any(|proper| {
                proper
                    .hosts
                    .iter()
                    .any(|known| host == known.to_lowercase())
                    || proper
                        .names
                        .iter()
                        .chain(&proper.repositories)
                        .any(|word| rest.split('/').any(|part| part.eq_ignore_ascii_case(word)))
            });
            let end = url.start() + address.len();
            match (owned, public) {
                (true, _) => add(folded.original(url.start(), end), "an address of a project"),
                (false, false) => add(folded.original(url.start(), end), "an address"),
                (false, true) => continue,
            }
            taken.push((url.start(), url.end()));
        }
        for home in WINDOWS_HOME.find_iter(text) {
            if free(&taken, home.start()) {
                add(
                    folded.original(home.start(), home.end()),
                    "a path in the home",
                );
                taken.push((home.start(), home.end()));
            }
        }
        for (at, path) in paths(text) {
            if !free(&taken, at) {
                continue;
            }
            let shown = folded.original(at, at + path.len());
            let first = path
                .trim_start_matches("./")
                .split('/')
                .next()
                .unwrap_or("");
            let branch = known
                .projects
                .iter()
                .any(|proper| proper.branches.iter().any(|branch| branch == path));
            let owned = known.projects.iter().any(|proper| {
                proper
                    .names
                    .iter()
                    .chain(&proper.repositories)
                    .any(|word| word.eq_ignore_ascii_case(first) && !common(word, proper))
                    || proper
                        .folders
                        .iter()
                        .any(|folder| inside(shown, folder, known.home.as_deref()))
            });
            let in_home = known
                .home
                .as_deref()
                .is_some_and(|home| path.starts_with("~/") || Path::new(shown).starts_with(home));
            match (branch, owned, in_home) {
                (true, _, _) => add(shown, "a branch"),
                (false, true, _) => add(shown, "a path of a project"),
                (false, false, true) => add(shown, "a path in the home"),
                (false, false, false) => continue,
            }
            taken.push((at, at + path.len()));
        }
        let names = PRIVATE_NAME.captures_iter(text).filter_map(|name| {
            let host = name.get(0).expect("the match");
            let first = name.get(1).expect("a group").as_str();
            // A host stands alone: not the end of a dotted chain, nor a call, nor a code word.
            let chained = text[..host.start()].ends_with('.');
            let called = text[host.end()..].starts_with('(');
            let code = CODE_WORDS
                .iter()
                .any(|word| word.eq_ignore_ascii_case(first));
            (!chained && !called && !code).then_some(host)
        });
        for host in PRIVATE_ADDRESS.find_iter(text).chain(names) {
            if free(&taken, host.start()) {
                add(
                    folded.original(host.start(), host.end()),
                    "a host of a private network",
                );
                taken.push((host.start(), host.end()));
            }
        }
        for proper in &known.projects {
            for key in proper.keys.iter().filter(|key| !key.trim().is_empty()) {
                let ticket = Regex::new(&format!(r"(?i)\b{}-\d+\b", regex::escape(key.trim())))
                    .expect("an escaped key");
                for ticket in ticket.find_iter(text) {
                    if free(&taken, ticket.start()) {
                        add(folded.original(ticket.start(), ticket.end()), "a ticket");
                        taken.push((ticket.start(), ticket.end()));
                    }
                }
            }
        }
        // The longest first: `orbit-web` is said, not the `orbit` it holds.
        let mut needles: Vec<(&str, &'static str, bool)> = Vec::new();
        for proper in &known.projects {
            let words = [
                (&proper.names, "a project's name", true),
                (&proper.repositories, "a repository's name", true),
                (&proper.private, "a private word", true),
                (&proper.branches, "a branch", false),
                (&proper.hosts, "a host of a project", false),
            ];
            for (list, what, words) in words {
                for needle in list {
                    if !needle.trim().is_empty() && !common(needle, proper) {
                        needles.push((needle, what, words));
                    }
                }
            }
        }
        needles.extend(
            known
                .vault
                .iter()
                .map(|name| (name.as_str(), "a vault entry", false)),
        );
        needles.sort_by_key(|(needle, _, _)| std::cmp::Reverse(needle.chars().count()));
        let chars: Vec<(usize, char)> = text.char_indices().collect();
        let segments = segments(&chars, text.len());
        for (needle, what, word) in needles {
            let letters = needle.chars().filter(|c| c.is_alphanumeric()).count();
            let mut places = whole(&chars, text.len(), needle);
            if word && letters > SHORT {
                places.extend(loose(text, &segments, needle));
            }
            for (start, end) in places {
                if free(&taken, start) {
                    add(folded.original(start, end), what);
                    taken.push((start, end));
                }
            }
        }
        for ticket in TICKET.captures_iter(text) {
            let ticket = ticket.get(1).expect("a group");
            if free(&taken, ticket.start()) {
                add(
                    folded.original(ticket.start(), ticket.end()),
                    "a ticket or pull request",
                );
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
                add(folded.original(commit.start(), commit.end()), "a commit");
            }
        }
    }
    found
}

/// Why a global write that holds `found` is refused, saying what it found, each by its kind and
/// never by whose it is; `None` when it found nothing.
pub fn refusal(found: &[Found]) -> Option<String> {
    if found.is_empty() {
        return None;
    }
    let said: Vec<String> = found
        .iter()
        .map(|one| format!("`{}` ({})", one.text, one.what))
        .collect();
    let names = match said.len() {
        1 => said[0].clone(),
        n => format!("{} and {}", said[..n - 1].join(", "), said[n - 1]),
    };
    Some(format!(
        "refused: names {names}: a global entry is read in every project. Write it in the \
         project (scope project), or in general words."
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known(folder: &Path) -> Known {
        Known {
            projects: vec![
                Proper {
                    names: vec!["web".into()],
                    repositories: vec!["storefront".into(), "orbit-web".into()],
                    private: vec!["Globex".into(), "Acme Corp".into()],
                    folders: vec![folder.to_path_buf()],
                    hosts: vec!["git.example.org".into()],
                    keys: vec!["PAY".into()],
                    branches: vec!["fix/upload-retry".into(), "main".into()],
                    bases: vec!["release".into()],
                },
                Proper {
                    names: vec!["orbit".into(), "dev".into()],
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

    fn whats(known: &Known, text: &str) -> Vec<&'static str> {
        found(known, &[text])
            .into_iter()
            .map(|found| found.what)
            .collect()
    }

    #[test]
    fn names_are_found_whole_whatever_their_case() {
        let folder = tempfile::tempdir().unwrap();
        let known = known(folder.path());
        assert_eq!(
            texts(&known, "Orbit's logs and the WEB build"),
            ["Orbit", "WEB"]
        );
        assert_eq!(whats(&known, "sent to globex weekly"), ["a private word"]);
        // A short name is a whole word only; a word inside another is not the name.
        assert!(texts(&known, "webhooks, webs and web_app of the application").is_empty());
    }

    #[test]
    fn a_character_whose_case_changes_its_length_neither_hides_a_name_nor_panics() {
        let folder = tempfile::tempdir().unwrap();
        let known = known(folder.path());
        // The Kelvin sign is three bytes and its small letter one; `Ⱥ` two and three; `İ` and
        // `ẞ` lower-case to more characters.
        assert_eq!(texts(&known, "\u{23a} GLOBEX \u{212a}\u{23a}"), ["GLOBEX"]);
        assert_eq!(texts(&known, "\u{212a}\u{23a}\u{23a} globex!"), ["globex"]);
        assert_eq!(
            texts(&known, "\u{130}\u{130} \u{1e9e} acme corp"),
            ["acme corp"]
        );
        assert!(texts(&known, "Stra\u{df}e, \u{130}stanbul, \u{212a}elvin").is_empty());
    }

    #[test]
    fn joins_plurals_invisible_and_full_width_letters_are_caught() {
        let folder = tempfile::tempdir().unwrap();
        let known = known(folder.path());
        assert_eq!(texts(&known, "notes on orbit_web"), ["orbit_web"]);
        assert_eq!(texts(&known, "notes on OrbitWeb"), ["OrbitWeb"]);
        assert_eq!(texts(&known, "two Globexes"), ["Globexes"]);
        assert_eq!(texts(&known, "the AcmeCorp team"), ["AcmeCorp"]);
        assert_eq!(texts(&known, "Glo\u{200b}bex reads it"), ["Glo\u{200b}bex"]);
        assert_eq!(
            texts(
                &known,
                "\u{ff27}\u{ff4c}\u{ff4f}\u{ff42}\u{ff45}\u{ff58} asked"
            ),
            ["\u{ff27}\u{ff4c}\u{ff4f}\u{ff42}\u{ff45}\u{ff58}"]
        );
        // Apart, the words are not the name `orbit-web`: `Orbit` and `Web` are names of their own.
        assert_eq!(texts(&known, "the Orbit Web build"), ["Orbit", "Web"]);
    }

    #[test]
    fn paths_of_a_project_or_the_home_are_found() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(folder.path().join("src/upload")).unwrap();
        let known = known(folder.path());
        assert_eq!(texts(&known, "see `web/src/upload`."), ["web/src/upload"]);
        assert_eq!(
            whats(&known, "in src/upload, retry"),
            ["a path of a project"]
        );
        let inside = format!("{}/src/upload", folder.path().display());
        assert_eq!(texts(&known, &format!("at {inside}")), [inside.as_str()]);
        assert_eq!(
            texts(&known, "edit ~/.config/tool.toml"),
            ["~/.config/tool.toml"]
        );
        assert_eq!(
            whats(&known, "/home/someone/notes.md"),
            ["a path in the home"]
        );
        assert_eq!(
            texts(&known, r"open C:\Users\someone\notes.txt now"),
            [r"C:\Users\someone\notes.txt"]
        );
        // A path that leads nowhere known is general.
        assert!(texts(&known, "a lib/ folder holds src/lib.rs and/or tests").is_empty());
        assert_eq!(whats(&known, "on fix/upload-retry"), ["a branch"]);
    }

    #[test]
    fn common_and_base_branches_are_no_project_words() {
        let folder = tempfile::tempdir().unwrap();
        let known = known(folder.path());
        assert!(texts(&known, "rebase on the main branch, never on dev or release").is_empty());
        assert!(texts(&known, "push to master and develop/x").is_empty());
    }

    #[test]
    fn tickets_commits_hosts_and_vault_entries_are_found() {
        let folder = tempfile::tempdir().unwrap();
        let known = known(folder.path());
        assert_eq!(
            texts(&known, "as #212 said, and acme/app#9"),
            ["#212", "#9"]
        );
        assert_eq!(
            texts(&known, "PAY-41 again, then pay-12"),
            ["PAY-41", "pay-12"]
        );
        // A key that is no tracker's is a word: UTF-8, SHA-256.
        assert!(texts(&known, "UTF-8 and SHA-256 and ISO-8601").is_empty());
        assert_eq!(
            texts(&known, "fixed in 3f9a2c1d, then 3F9A2C1E"),
            ["3f9a2c1d", "3F9A2C1E"]
        );
        assert!(texts(&known, "a decade, 2024125 times, deadbeef").is_empty());
        assert_eq!(
            texts(&known, "pushed to https://git.example.org/team/app.git"),
            ["https://git.example.org/team/app.git"]
        );
        assert_eq!(whats(&known, "on git.example.org"), ["a host of a project"]);
        assert_eq!(
            texts(&known, "ask https://internal.test/x."),
            ["https://internal.test/x"]
        );
        // A public forge is every project's.
        assert!(texts(&known, "https://github.com/ rate-limits GraphQL").is_empty());
        assert_eq!(
            whats(&known, "rotate the deploy-key monthly"),
            ["a vault entry"]
        );
    }

    #[test]
    fn hosts_of_a_private_network_are_found_without_a_scheme() {
        let folder = tempfile::tempdir().unwrap();
        let known = known(folder.path());
        for host in [
            "10.0.3.7",
            "192.168.1.20:8080",
            "172.20.0.1",
            "127.0.0.1:5432",
            "fd12:3456::1",
            "nas.local",
            "build.lan",
            "api.internal",
            "git.corp",
            "router.home",
            "devbox.lan:8443",
        ] {
            assert_eq!(
                texts(&known, &format!("it runs on {host} now")),
                [host],
                "{host}"
            );
        }
        assert!(texts(&known, "a 16:9 screen at 10:30, version 1.2.3, 172.32.0.1").is_empty());
    }

    #[test]
    fn a_refusal_says_the_kind_found_never_whose() {
        let folder = tempfile::tempdir().unwrap();
        let known = known(folder.path());
        let found = found(
            &known,
            &[
                "retry in web/src/upload for Globex",
                "after #212 and 3f9a2c1d",
            ],
        );
        let why = refusal(&found).unwrap();
        assert_eq!(
            why,
            "refused: names `web/src/upload` (a path of a project), `Globex` (a private word), \
             `#212` (a ticket or pull request) and `3f9a2c1d` (a commit): a global entry is read \
             in every project. Write it in the project (scope project), or in general words."
        );
        assert!(!why.contains("project web"));
        assert_eq!(refusal(&[]), None);
    }

    fn of(projects: &[&str], private: &[&str]) -> Known {
        Known {
            projects: vec![Proper {
                names: projects.iter().map(|name| (*name).to_owned()).collect(),
                private: private.iter().map(|word| (*word).to_owned()).collect(),
                ..Proper::default()
            }],
            ..Known::default()
        }
    }

    #[test]
    fn a_file_and_its_line_is_no_host() {
        let known = of(&["app"], &[]);
        assert!(
            texts(
                &known,
                "see file.rs:42, lib.rs:120, Cargo.toml:12, line:42 and port:8080"
            )
            .is_empty()
        );
        assert_eq!(texts(&known, "on nas.lan:8080"), ["nas.lan:8080"]);
    }

    #[test]
    fn words_are_not_joined_across_a_space_or_a_dash() {
        let known = of(&["frontend", "backend", "homepage", "webapp"], &["Acme"]);
        assert!(
            texts(
                &known,
                "the front end, the back-end, a home page and a web app; acmes"
            )
            .is_empty()
        );
        assert_eq!(
            texts(&known, "the front_end and HomePage"),
            ["front_end", "HomePage"]
        );
    }

    #[test]
    fn code_words_are_no_private_hosts() {
        let known = of(&["app"], &[]);
        assert!(
            texts(
                &known,
                "read user.home, then this.local, System.getProperty(\"user.home\")"
            )
            .is_empty()
        );
        assert_eq!(texts(&known, "backups on nas.local"), ["nas.local"]);
    }

    #[test]
    fn a_colour_is_no_commit() {
        let known = of(&["app"], &[]);
        assert!(texts(&known, "the theme is #1e1e2e80 on #a1b2c3d").is_empty());
        assert_eq!(texts(&known, "fixed in 1e1e2e80"), ["1e1e2e80"]);
    }
}

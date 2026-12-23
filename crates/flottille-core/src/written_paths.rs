//! The paths of files an agent writes in its message (`docs/tools.md`, "A path in the message"):
//! a `file://` address or an absolute path (`/…`, `~/…`), with an optional `:line`, in its text or
//! in a code span. The daemon checks each one when the message ends; the window makes those it
//! said a link, found by the same reading of the same text. Nothing here touches a file.

use std::ops::Range;

/// A path written in a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    /// What of the text is the path: a code span whole, backticks included, or the path alone in
    /// a line of text.
    pub range: Range<usize>,
    /// It was written as a code span.
    pub code: bool,
    /// The path as it was written (`file:///w/a.html:12`): what names it in the message.
    pub source: String,
    /// The path it names, absolute or from the home (`~/…`), an address decoded.
    pub path: String,
    /// The line it points at, when it says one (`:12`).
    pub line: Option<u32>,
    /// The anchor a Markdown link names after its path (`/w/mock.html#screen-2`): no part of the
    /// file's name, kept for opening an HTML file at it.
    pub fragment: Option<String>,
    /// For a Markdown link to a path (`[the mock-up](/w/a.html)`), what of the text is its label,
    /// as written; `None` for a path written alone. Its `range` is then the link whole.
    pub label: Option<Range<usize>>,
}

/// What the kit's Markdown view parses a reply with: the paths found are in the nodes it draws.
fn parse_options() -> markdown::ParseOptions {
    let mut options = markdown::ParseOptions::gfm();
    options.constructs.math_text = true;
    options.constructs.math_flow = true;
    options
}

/// The paths `text` writes, in their order: in its lines of text, its code spans and as the
/// destination of its Markdown links, never in a block of code, a picture or a link's label.
pub fn written(text: &str) -> Vec<Written> {
    use markdown::mdast::Node;
    fn walk(node: &Node, text: &str, found: &mut Vec<Written>) {
        let span = node
            .position()
            .map(|position| position.start.offset..position.end.offset);
        match node {
            Node::Link(link) => {
                if let Some(range) = span
                    && let Some((path, line, fragment)) = destination(link.url.trim())
                {
                    let label = match (link.children.first(), link.children.last()) {
                        (Some(first), Some(last)) => first
                            .position()
                            .zip(last.position())
                            .map(|(first, last)| first.start.offset..last.end.offset),
                        _ => Some(range.start + 1..range.start + 1),
                    };
                    found.push(Written {
                        range,
                        code: false,
                        source: link.url.trim().to_owned(),
                        path,
                        line,
                        fragment,
                        label,
                    });
                }
            }
            Node::LinkReference(_)
            | Node::Image(_)
            | Node::ImageReference(_)
            | Node::Code(_)
            | Node::Html(_)
            | Node::Definition(_)
            | Node::Math(_)
            | Node::InlineMath(_) => {}
            Node::InlineCode(code) => {
                if let (Some(range), Some((path, line))) = (span, named(code.value.trim())) {
                    found.push(Written {
                        range,
                        code: true,
                        source: code.value.trim().to_owned(),
                        path,
                        line,
                        fragment: None,
                        label: None,
                    });
                }
            }
            Node::Text(_) => {
                if let Some(range) = span
                    && let Some(source) = text.get(range.clone())
                {
                    in_line(source, range.start, found);
                }
            }
            _ => {
                for child in node.children().into_iter().flatten() {
                    walk(child, text, found);
                }
            }
        }
    }
    let mut found = Vec::new();
    if let Ok(root) = markdown::to_mdast(text, &parse_options()) {
        walk(&root, text, &mut found);
    }
    found
}

/// What may open a path in a line of text, and close it, without being of it.
const OPENS: &[char] = &['(', '<', '"', '\'', '[', '*', '_'];
const CLOSES: &[char] = &[
    '.', ',', ';', ':', '!', '?', ')', '>', '"', '\'', ']', '*', '_',
];

/// The paths of a line of text, `at` the start of `source` in the message.
fn in_line(source: &str, at: usize, found: &mut Vec<Written>) {
    for (offset, word) in words(source) {
        let opened = word.trim_start_matches(OPENS);
        let mut token = opened.trim_end_matches(CLOSES);
        // A `:12` at its end is the line, and stays with it once the punctuation is cut.
        if let Some(rest) = opened.get(token.len()..)
            && let Some(digits) = rest.strip_prefix(':')
        {
            let line: String = digits.chars().take_while(char::is_ascii_digit).collect();
            if !line.is_empty() {
                token = &opened[..token.len() + 1 + line.len()];
            }
        }
        let Some((path, line)) = named(token) else {
            continue;
        };
        let from = at + offset + (word.len() - opened.len());
        found.push(Written {
            range: from..from + token.len(),
            code: false,
            source: token.to_owned(),
            path,
            line,
            fragment: None,
            label: None,
        });
    }
}

/// The words of `source` and where each starts, in bytes: a space of several bytes (a
/// non-breaking one, `U+00A0`, as French writes before a colon) ends a word as any other does.
fn words(source: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut start = None;
    source
        .char_indices()
        .chain(std::iter::once((source.len(), ' ')))
        .filter_map(move |(at, c)| match (c.is_whitespace(), start) {
            (true, Some(from)) => {
                start = None;
                Some((from, &source[from..at]))
            }
            (false, None) => {
                start = Some(at);
                None
            }
            _ => None,
        })
}

/// The path `token` names and its line, when it is one: a `file://` address of this machine, an
/// absolute path or one from the home.
fn named(token: &str) -> Option<(String, Option<u32>)> {
    if token.contains(['\n', '\r', '\t']) {
        return None;
    }
    let (token, line) = with_line(token);
    let path = match token.starts_with("file://") {
        true => of_address(token)?,
        false => token.to_owned(),
    };
    let named = match path.strip_prefix("~/") {
        Some(rest) => !rest.is_empty(),
        None => path.starts_with('/') && !path.starts_with("//") && path.len() > 1,
    };
    named.then_some((path, line))
}

/// The path a `file://` address of this machine names, its `%xx` decoded.
pub fn of_address(address: &str) -> Option<String> {
    let address = address.strip_prefix("file://")?;
    let address = address.strip_prefix("localhost").unwrap_or(address);
    address.starts_with('/').then(|| decoded(address))?
}

/// The path a Markdown link's destination names, its line and its anchor: an address's `%xx`
/// decoded, as a link's destination is written (`/w/my%20notes.md`); a `#L12` (or `#L12-L20`,
/// `#L12C3`) after it taken as its line, and any other `#anchor` (no `.` nor `/` in it) as its
/// anchor, neither part of the name.
fn destination(url: &str) -> Option<(String, Option<u32>, Option<String>)> {
    let (url, fragment_line, fragment) = match url.rsplit_once('#') {
        Some((before, fragment))
            if fragment.starts_with('L')
                && fragment[1..].starts_with(|c: char| c.is_ascii_digit())
                && fragment
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-') =>
        {
            let digits: String = fragment[1..]
                .chars()
                .take_while(char::is_ascii_digit)
                .collect();
            (before, digits.parse().ok(), None)
        }
        Some((before, fragment)) if !fragment.is_empty() && !fragment.contains(['.', '/']) => {
            (before, None, Some(fragment.to_owned()))
        }
        _ => (url, None, None),
    };
    let decoded = match url.starts_with("file://") {
        // An address is decoded by `named`.
        true => url.to_owned(),
        false => decoded(url).unwrap_or_else(|| url.to_owned()),
    };
    let (path, line) = named(&decoded)?;
    Some((path, line.or(fragment_line), fragment))
}

/// A path and the line it ends with (`:12`, or `:12:3` with its column), when it says one.
fn with_line(token: &str) -> (&str, Option<u32>) {
    let number = |text: &str| {
        (!text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()))
            .then(|| text.parse::<u32>().ok())
            .flatten()
    };
    let Some((before, last)) = token.rsplit_once(':') else {
        return (token, None);
    };
    let Some(last) = number(last) else {
        return (token, None);
    };
    match before.rsplit_once(':') {
        Some((path, line)) if let Some(line) = number(line) => (path, Some(line)),
        _ => (before, Some(last)),
    }
}

/// An address's path with its `%xx` decoded; none when what it decodes to is not text.
fn decoded(address: &str) -> Option<String> {
    let bytes = address.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' {
            let hex = address.get(at + 1..at + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(text: &str) -> Vec<(String, Option<u32>, bool)> {
        written(text)
            .into_iter()
            .filter(|w| w.label.is_none())
            .map(|w| {
                assert_eq!(
                    if w.code {
                        format!("`{}`", w.source)
                    } else {
                        w.source.clone()
                    },
                    text[w.range.clone()],
                    "the range is what is written"
                );
                (w.path, w.line, w.code)
            })
            .collect()
    }

    #[test]
    fn a_file_address_is_a_path_decoded() {
        assert_eq!(
            paths("Open file:///w/out/my%20report.html to see it."),
            [("/w/out/my report.html".into(), None, false)]
        );
        assert_eq!(
            paths("file://localhost/w/a.html"),
            [("/w/a.html".into(), None, false)]
        );
        // An address of another host is no file of this machine.
        assert!(paths("file://server/w/a.html").is_empty());
    }

    #[test]
    fn an_absolute_path_and_one_from_the_home_are_paths() {
        assert_eq!(
            paths("Wrote /w/out/report.html and ~/notes/today.md."),
            [
                ("/w/out/report.html".into(), None, false),
                ("~/notes/today.md".into(), None, false),
            ]
        );
    }

    #[test]
    fn a_line_suffix_is_the_line() {
        assert_eq!(
            paths("See /w/src/main.rs:12, and `/w/src/lib.rs:40:7`."),
            [
                ("/w/src/main.rs".into(), Some(12), false),
                ("/w/src/lib.rs".into(), Some(40), true),
            ]
        );
    }

    #[test]
    fn a_code_span_and_a_plain_line_are_both_read() {
        assert_eq!(
            paths("The prototype: `file:///w/out/badge.html`\n\n/w/out/badge.png"),
            [
                ("/w/out/badge.html".into(), None, true),
                ("/w/out/badge.png".into(), None, false),
            ]
        );
    }

    #[test]
    fn punctuation_around_a_path_is_not_of_it() {
        assert_eq!(
            paths("(see /w/a.html), or \"/w/b.html\"; *~/c.md*"),
            [
                ("/w/a.html".into(), None, false),
                ("/w/b.html".into(), None, false),
                ("~/c.md".into(), None, false),
            ]
        );
    }

    #[test]
    fn a_non_breaking_space_before_a_path_keeps_its_place() {
        // French puts one before a colon: the path after it is where it is written.
        assert_eq!(
            paths("Le fichier\u{a0}: /w/out/a.html et /w/out/b.html"),
            [
                ("/w/out/a.html".into(), None, false),
                ("/w/out/b.html".into(), None, false),
            ]
        );
    }

    #[test]
    fn a_narrow_and_a_wide_space_before_a_path_keep_its_place() {
        assert_eq!(
            paths("Voir\u{202f}/w/a.html\u{3000}puis `/w/b.html` et /w/c.md"),
            [
                ("/w/a.html".into(), None, false),
                ("/w/b.html".into(), None, true),
                ("/w/c.md".into(), None, false),
            ]
        );
    }

    #[test]
    fn what_is_no_path_stays_text() {
        assert!(
            paths("a / b, //host/x, ~, ~user/x, relative/path.md and https://example.org/a")
                .is_empty()
        );
        assert!(paths("```\n/w/in/a/block.md\n```").is_empty());
        assert!(paths("![shot](/w/shot.png) [a page](https://example.org)").is_empty());
        assert!(
            written("[the site](relative/a.md) [/w/in/label.md](https://example.org)").is_empty()
        );
    }

    #[test]
    fn a_markdown_link_to_a_path_is_a_path_with_its_label() {
        let text = "See [the *mock-up*](/w/out/mock-up.html), [notes](<file:///w/my%20notes.md:4>) \
                    and [](~/logos).";
        let found = written(text);
        let said: Vec<_> = found
            .iter()
            .map(|w| {
                (
                    w.source.as_str(),
                    w.path.as_str(),
                    w.line,
                    &text[w.label.clone().unwrap()],
                )
            })
            .collect();
        assert_eq!(
            said,
            [
                (
                    "/w/out/mock-up.html",
                    "/w/out/mock-up.html",
                    None,
                    "the *mock-up*"
                ),
                (
                    "file:///w/my%20notes.md:4",
                    "/w/my notes.md",
                    Some(4),
                    "notes"
                ),
                ("~/logos", "~/logos", None, ""),
            ]
        );
        assert_eq!(
            &text[found[0].range.clone()],
            "[the *mock-up*](/w/out/mock-up.html)"
        );
    }
}

//! A document as a window draws it: the words that changed in a passage, and one version against
//! another. Pure functions of its Markdown.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use markdown::ParseOptions;
use markdown::mdast::Node;

use super::merge::{self, Kind};

/// The longest line that says what a document is about, in characters.
const LINE_CHARS: usize = 140;
/// The most pairs of words compared one with the other: past it, the passage was written again.
const MAX_PAIRS: usize = 4_000_000;
/// Words that stayed between two that changed are part of the change when they are shorter: a
/// change reads as one, not as crumbs.
const CRUMB: usize = 9;

/// Whether the words of a link are a reference: `#12`, `site#31`, `ABC-12`.
pub fn is_reference(words: &str) -> bool {
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    if let Some((of, number)) = words.split_once('#') {
        let named = |c: char| c.is_alphanumeric() || "-_./".contains(c);
        return digits(number) && of.chars().all(named);
    }
    words.split_once('-').is_some_and(|(key, number)| {
        digits(number)
            && key.starts_with(|c: char| c.is_ascii_uppercase())
            && key
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
    })
}

/// The words of a Markdown text, without its marks.
pub fn plain(text: &str) -> String {
    plain_of(text.trim_start(), &ParseOptions::gfm())
}

/// The words of a table's cell: a line of text whatever it starts with (`-`, `1.`, `#`).
fn plain_cell(text: &str) -> String {
    let mut options = ParseOptions::gfm();
    options.constructs = markdown::Constructs {
        block_quote: false,
        code_fenced: false,
        code_indented: false,
        definition: false,
        gfm_footnote_definition: false,
        gfm_table: false,
        heading_atx: false,
        heading_setext: false,
        html_flow: false,
        list_item: false,
        thematic_break: false,
        ..options.constructs
    };
    plain_of(text.trim(), &options)
}

fn plain_of(text: &str, options: &ParseOptions) -> String {
    fn walk(node: &Node, said: &mut String) {
        match node {
            Node::Text(text) => said.push_str(&text.value.replace('\n', " ")),
            Node::InlineCode(code) => said.push_str(&code.value),
            Node::Code(code) => said.push_str(&code.value),
            Node::Image(image) => said.push_str(&image.alt),
            Node::Html(html) => said.push_str(&html.value),
            Node::Break(_) => said.push(' '),
            _ => {
                // Two blocks are not one word.
                if matches!(
                    node,
                    Node::Paragraph(_) | Node::Heading(_) | Node::ListItem(_)
                ) && !said.is_empty()
                    && !said.ends_with(' ')
                {
                    said.push(' ');
                }
                for child in node.children().into_iter().flatten() {
                    walk(child, said);
                }
            }
        }
    }
    let mut said = String::new();
    if let Ok(root) = markdown::to_mdast(text, options) {
        walk(&root, &mut said);
    }
    said.trim().to_owned()
}

/// Where the passages `quoted` are among `said`, all by their words: the first of them that holds
/// its words (a part of a passage may have been selected), with the most of the others after it.
pub fn quoted_at(said: &[&str], quoted: &[&str]) -> Option<Range<usize>> {
    let quoted: Vec<&str> = (quoted.iter().map(|words| words.trim()))
        .filter(|words| !words.is_empty())
        .collect();
    let first = quoted.first()?;
    let follows = |at: usize| {
        let there = said[at..].iter().zip(&quoted);
        there.take_while(|(words, quoted)| words.contains(*quoted))
    };
    let starts = (0..said.len()).filter(|at| said[*at].contains(first));
    let whole = |at: usize| said[at].trim() == *first;
    let best =
        starts.max_by_key(|at| (follows(*at).count(), whole(*at), std::cmp::Reverse(*at)))?;
    Some(best..best + follows(best).count())
}

/// What a document is about, in one line: its first paragraph; none for one that has none.
pub fn line(text: &str) -> Option<String> {
    let first = merge::passages(text)
        .into_iter()
        .filter(|passage| passage.kind == Kind::Paragraph)
        .map(|passage| plain(&passage.text))
        .find(|said| !said.is_empty())?;
    if first.chars().count() <= LINE_CHARS {
        return Some(first);
    }
    let cut: String = first.chars().take(LINE_CHARS).collect();
    let whole = cut.rfind(' ').map_or(cut.as_str(), |at| &cut[..at]);
    Some(format!("{}…", whole.trim_end_matches([',', ';', ':', '.'])))
}

/// Whether words are in both texts, in the former alone or in the new one alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Kept,
    Removed,
    Added,
}

/// Words of a comparison, all of one mark.
pub type Run = (Mark, String);

/// Adds words to a comparison, to the run before when it is of the same mark.
fn put(runs: &mut Vec<Run>, mark: Mark, words: &str) {
    match runs.last_mut() {
        _ if words.is_empty() => {}
        Some((last, said)) if *last == mark => said.push_str(words),
        _ => runs.push((mark, words.to_owned())),
    }
}

/// The words of `text` and the blanks between them, one after the other.
fn tokens(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut start = 0;
    let mut blank = None;
    for (at, c) in text.char_indices() {
        if blank.is_some_and(|blank| blank != c.is_whitespace()) {
            found.push(&text[start..at]);
            start = at;
        }
        blank = Some(c.is_whitespace());
    }
    if start < text.len() {
        found.push(&text[start..]);
    }
    found
}

/// What changed from `before` to `after`, word by word: the words taken out before those put in.
pub fn words(before: &str, after: &str) -> Vec<Run> {
    let (a, b) = (tokens(before), tokens(after));
    let mut runs = Vec::new();
    let Some(kept) = kept_in_both(&a, &b) else {
        put(&mut runs, Mark::Removed, before);
        put(&mut runs, Mark::Added, after);
        return runs;
    };
    let (mut i, mut j) = (0, 0);
    for (k, l) in kept.into_iter().chain([(a.len(), b.len())]) {
        put(&mut runs, Mark::Removed, &a[i..k].concat());
        put(&mut runs, Mark::Added, &b[j..l].concat());
        put(&mut runs, Mark::Kept, a.get(k).unwrap_or(&""));
        (i, j) = (k + 1, l + 1);
    }
    gathered(runs)
}

/// The changes that a few words alone separate, made one.
fn gathered(runs: Vec<Run>) -> Vec<Run> {
    let mut made = Vec::new();
    let (mut out, mut into) = (String::new(), String::new());
    let last = runs.len().saturating_sub(1);
    for (at, (mark, words)) in runs.iter().enumerate() {
        match mark {
            Mark::Removed => out.push_str(words),
            Mark::Added => into.push_str(words),
            Mark::Kept => {
                let changing = !out.is_empty() || !into.is_empty();
                if changing && at < last && words.trim().chars().count() < CRUMB {
                    out.push_str(words);
                    into.push_str(words);
                } else {
                    changed(&mut made, &mut out, &mut into);
                    put(&mut made, Mark::Kept, words);
                }
            }
        }
    }
    changed(&mut made, &mut out, &mut into);
    made
}

/// One change: the words out, then those in, the blanks around them left unmarked.
fn changed(made: &mut Vec<Run>, out: &mut String, into: &mut String) {
    let (out, into) = (std::mem::take(out), std::mem::take(into));
    let around = |text: &str| -> (String, String, String) {
        let words = text.trim();
        let start = text.len() - text.trim_start().len();
        let end = start + words.len();
        (text[..start].into(), words.into(), text[end..].into())
    };
    let ((lead, gone, trail), (first, new, rest)) = (around(&out), around(&into));
    match (gone.is_empty(), new.is_empty()) {
        // Blanks alone changed: those of the new text.
        (true, true) => put(made, Mark::Kept, if into.is_empty() { &out } else { &into }),
        (false, true) => {
            put(made, Mark::Kept, &lead);
            put(made, Mark::Removed, &gone);
            put(made, Mark::Kept, &trail);
        }
        (true, false) => {
            put(made, Mark::Kept, &first);
            put(made, Mark::Added, &new);
            put(made, Mark::Kept, &rest);
        }
        (false, false) => {
            put(made, Mark::Kept, &lead);
            put(made, Mark::Removed, &gone);
            put(made, Mark::Kept, " ");
            put(made, Mark::Added, &new);
            put(made, Mark::Kept, &rest);
        }
    }
}

/// The most of `a` that is in `b` in the same order: the places of each in both. None when they
/// are too long to be compared.
fn kept_in_both<T: PartialEq>(a: &[T], b: &[T]) -> Option<Vec<(usize, usize)>> {
    if a.len() * b.len() > MAX_PAIRS {
        return None;
    }
    // The longest they share, from each place of both.
    let wide = b.len() + 1;
    let mut shared = vec![0u32; (a.len() + 1) * wide];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            shared[i * wide + j] = match a[i] == b[j] {
                true => shared[(i + 1) * wide + j + 1] + 1,
                false => shared[(i + 1) * wide + j].max(shared[i * wide + j + 1]),
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut found = Vec::new();
    while i < a.len() && j < b.len() {
        if a[i] == b[j] {
            found.push((i, j));
            i += 1;
            j += 1;
        } else if shared[(i + 1) * wide + j] >= shared[i * wide + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    Some(found)
}

/// A change of a comparison, as `document.compare` says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    /// The passage of the new text it is, or the one it stood before when it was taken out.
    pub at: usize,
    /// How many of the new text it is.
    pub passages: usize,
    pub before: Option<String>,
    pub after: Option<String>,
}

/// A passage of a comparison, as it is drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Compared {
    pub kind: Kind,
    /// A title's level; how many items it is under, for anything else.
    pub level: usize,
    /// It says the same as before, at another place.
    pub moved: bool,
    /// Whether an item is done, for one that says; and what it said before, when that changed.
    pub done: Option<bool>,
    pub was_done: Option<bool>,
    pub body: Body,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Body {
    /// The same in both: its Markdown, after the mark of its item when it is one, as below.
    Same(Option<String>, String),
    /// What changed in it, after the mark of its item when it is one (`3.`, or nothing for a dot).
    Words(Option<String>, Vec<Run>),
    /// A table's row, cell by cell, changed or not.
    Cells(Vec<Vec<Run>>),
}

/// The new text with what `changes` say of the former one: each passage in its place, one taken
/// out where it stood.
pub fn compared(text: &str, changes: &[Change]) -> Vec<Compared> {
    let passages = merge::passages(text);
    let mut gone: BTreeMap<usize, Vec<&str>> = BTreeMap::new();
    let mut here: BTreeMap<usize, &Change> = BTreeMap::new();
    let mut moved: BTreeSet<usize> = BTreeSet::new();
    for change in changes {
        match (&change.before, &change.after) {
            (Some(before), None) => gone.entry(change.at).or_default().push(before),
            (Some(before), Some(after)) if before == after => {
                moved.insert(change.at);
            }
            _ => {
                here.insert(change.at, change);
            }
        }
    }
    let mut made: Vec<Compared> = Vec::new();
    // The items a passage is under, by their indentation, each with its number.
    let mut items: Vec<(usize, usize)> = Vec::new();
    // The columns of the table a row is in.
    let mut columns: Vec<Column> = Vec::new();
    let mut at = 0;
    loop {
        for before in gone.remove(&at).unwrap_or_default() {
            let out = taken_out(before, made.last(), items.len(), &columns);
            if out.kind == Kind::Head {
                columns.clear();
            }
            made.push(out);
        }
        let Some(passage) = passages.get(at) else {
            break;
        };
        let kind = shown_as(passage);
        let mark = place(&mut items, passage, kind);
        let level = match kind {
            Kind::Heading => passage.depth,
            Kind::Item => items.len().saturating_sub(1),
            _ => items.len(),
        };
        let change = here.get(&at);
        let before = change.and_then(|change| change.before.as_deref());
        let after = change
            .and_then(|change| change.after.as_deref())
            .unwrap_or(&passage.text);
        let own = Own::of(kind, after);
        let mut was_done = None;
        let body = match kind {
            Kind::Head | Kind::Row => {
                if kind == Kind::Head {
                    columns = aligned(before.unwrap_or(after), after);
                }
                Body::Cells(match change {
                    Some(_) => cells_compared(before, after, &columns),
                    None => {
                        let now: Vec<Column> = columns.iter().map(|(_, to)| (*to, *to)).collect();
                        cells_compared(Some(after), after, &now)
                    }
                })
            }
            _ => match (change, before) {
                (Some(_), Some(before)) => {
                    let was = Own::of(kind, before);
                    was_done = was.done.filter(|_| was.done != own.done);
                    let mut runs = words(&plain(was.words), &plain(own.words));
                    if !marks(&runs) {
                        // What changed is in no word (a link's address): the Markdown as written.
                        runs = words(was.words, own.words);
                    }
                    if !marks(&runs) && was.done == own.done {
                        runs = words(before.trim(), after.trim());
                    }
                    Body::Words(mark, runs)
                }
                (Some(_), None) => Body::Words(mark, words("", &plain(own.words))),
                (None, _) => Body::Same(mark, own.words.to_owned()),
            },
        };
        made.push(Compared {
            kind,
            level,
            moved: moved.contains(&at),
            done: own.done,
            was_done,
            body,
        });
        at += change.map_or(1, |change| change.passages.max(1));
    }
    made
}

/// What a passage is drawn as: an item of a list in a quote is a passage of the quote, whose bar and
/// list its Markdown says together.
fn shown_as(passage: &merge::Said) -> Kind {
    match passage.kind {
        Kind::Item if passage.text.trim_start().starts_with('>') => Kind::Other,
        kind => kind,
    }
}

fn marks(runs: &[Run]) -> bool {
    runs.iter().any(|(mark, _)| *mark != Mark::Kept)
}

/// What a passage says after its mark and its box, which are drawn beside it.
struct Own<'a> {
    done: Option<bool>,
    words: &'a str,
}

impl Own<'_> {
    fn of(kind: Kind, text: &str) -> Own<'_> {
        let text = text.trim_start();
        if kind != Kind::Item {
            return Own {
                done: None,
                words: text,
            };
        }
        let own = text
            .split_once(char::is_whitespace)
            .map_or("", |(_, own)| own.trim_start());
        let done = match own.as_bytes() {
            [b'[', b' ', b']', b' ' | b'\n', ..] => Some(false),
            [b'[', b'x' | b'X', b']', b' ' | b'\n', ..] => Some(true),
            _ => None,
        };
        Own {
            done,
            words: if done.is_some() {
                own[3..].trim_start()
            } else {
                own
            },
        }
    }
}

/// Where a passage stands among the items before it, and its number when it is one of an ordered
/// list.
fn place(items: &mut Vec<(usize, usize)>, passage: &merge::Said, kind: Kind) -> Option<String> {
    let depth = match kind {
        Kind::Heading | Kind::Head | Kind::Row => {
            items.clear();
            return None;
        }
        Kind::Item => passage.depth,
        // Under an item only when it is indented past its mark.
        _ => {
            items.retain(|(depth, _)| *depth < passage.depth);
            return None;
        }
    };
    items.retain(|(other, _)| *other <= depth);
    let typed = passage.text.trim_start();
    let digits = typed.bytes().take_while(u8::is_ascii_digit).count();
    let typed: Option<usize> = typed[..digits].parse().ok();
    match (items.last_mut(), typed) {
        (Some((other, number)), Some(_)) if *other == depth => *number += 1,
        (Some((other, _)), None) if *other == depth => {}
        (_, typed) => items.push((depth, typed.unwrap_or(1))),
    }
    let number = items.last().map_or(1, |(_, number)| *number);
    typed.map(|_| format!("{number}."))
}

/// A passage of the former text that the new one no longer has.
fn taken_out(before: &str, last: Option<&Compared>, under: usize, columns: &[Column]) -> Compared {
    let own = merge::passages(before).into_iter().next();
    let (kind, depth) = own.map_or((Kind::Other, 0), |own| (shown_as(&own), own.depth));
    let in_table = last.is_some_and(|last| matches!(last.kind, Kind::Head | Kind::Row));
    let out = |text: String| vec![(Mark::Removed, text)];
    // A row alone is a line of bars to the parser: the table it stood in says what it was.
    if kind == Kind::Head || (in_table && kind == Kind::Paragraph && before.contains('|')) {
        return Compared {
            kind: if kind == Kind::Head { kind } else { Kind::Row },
            level: 0,
            moved: false,
            done: None,
            was_done: None,
            body: Body::Cells(match kind == Kind::Head || columns.is_empty() {
                true => cells(before)
                    .iter()
                    .map(|cell| out(plain_cell(cell)))
                    .collect(),
                false => cells_compared(Some(before), "", columns),
            }),
        };
    }
    let digits: String = before
        .trim_start()
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    let own = Own::of(kind, before);
    Compared {
        kind,
        moved: false,
        done: own.done,
        was_done: None,
        level: match kind {
            Kind::Heading => depth,
            Kind::Item => under.saturating_sub(1),
            _ => under,
        },
        body: Body::Words(
            (kind == Kind::Item && !digits.is_empty()).then(|| format!("{digits}.")),
            out(plain(own.words)),
        ),
    }
}

/// The cells of a table's row, as they are written; of its head, not the line under it.
pub fn cells(row: &str) -> Vec<String> {
    let line = row.lines().next().unwrap_or_default();
    // Of a table in a quote, without the quote's mark.
    let line = line.trim_start_matches(['>', ' ', '\t']).trim_end();
    if line.is_empty() {
        return Vec::new();
    }
    let line = line.strip_prefix('|').unwrap_or(line);
    let line = match line.strip_suffix('|') {
        Some(rest) if !rest.ends_with('\\') => rest,
        _ => line,
    };
    let mut found = vec![String::new()];
    let mut escaped = false;
    for c in line.chars() {
        match c {
            '|' if !escaped => found.push(String::new()),
            _ => found.last_mut().expect("one cell at least").push(c),
        }
        escaped = c == '\\' && !escaped;
    }
    found.iter().map(|cell| cell.trim().to_owned()).collect()
}

/// A column of a compared table: its place in the former one and in the new one.
type Column = (Option<usize>, Option<usize>);

/// The columns of both tables by the names in their heads: one that was renamed is still it.
fn aligned(before: &str, after: &str) -> Vec<Column> {
    let named = |head: &str| -> Vec<String> { cells(head).iter().map(|c| plain_cell(c)).collect() };
    let (a, b) = (named(before), named(after));
    let kept = kept_in_both(&a, &b).unwrap_or_default();
    let (mut i, mut j) = (0, 0);
    let mut found = Vec::new();
    for (k, l) in kept.into_iter().chain([(a.len(), b.len())]) {
        if k - i == l - j {
            found.extend((i..k).zip(j..l).map(|(i, j)| (Some(i), Some(j))));
        } else {
            found.extend((i..k).map(|i| (Some(i), None)));
            found.extend((j..l).map(|j| (None, Some(j))));
        }
        if k < a.len() {
            found.push((Some(k), Some(l)));
        }
        (i, j) = (k + 1, l + 1);
    }
    found
}

/// The cells of a row in the columns of its table, or in its own order when it has none; `before`:
/// none for a row that is new.
fn cells_compared(before: Option<&str>, after: &str, columns: &[Column]) -> Vec<Vec<Run>> {
    let (was, now) = (before.map(cells).unwrap_or_default(), cells(after));
    let own: Vec<Column>;
    let columns = match columns.is_empty() {
        true => {
            own = (0..was.len().max(now.len()))
                .map(|k| (Some(k), Some(k)))
                .collect();
            &own
        }
        false => columns,
    };
    let cell = |of: &[String], at: Option<usize>| -> String {
        at.and_then(|at| of.get(at)).cloned().unwrap_or_default()
    };
    columns
        .iter()
        .map(|(from, to)| {
            let (was, now) = (cell(&was, *from), cell(&now, *to));
            let (mut before, mut after) = (plain_cell(&was), plain_cell(&now));
            let mut runs = Vec::new();
            if was == now {
                put(&mut runs, Mark::Kept, &after);
                return runs;
            }
            if before == after {
                (before, after) = (was, now);
            }
            put(&mut runs, Mark::Removed, &before);
            if !before.is_empty() && !after.is_empty() {
                put(&mut runs, Mark::Kept, " ");
            }
            put(&mut runs, Mark::Added, &after);
            runs
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const WEEK: &str = "# The week\n\n14 to 18 **December**: see [#21](https://a.test/21).\n\n\
        ## Next\n\n1. Decide\n1. Merge\n   the colours\n\n| Project | Merged |\n|---|---:|\n\
        | app | 8 |\n| site | 3 |\n";

    fn change(before: Option<&str>, after: Option<&str>, at: usize) -> Change {
        Change {
            at,
            passages: usize::from(after.is_some()),
            before: before.map(str::to_owned),
            after: after.map(str::to_owned),
        }
    }

    fn said(runs: &[Run]) -> String {
        runs.iter()
            .map(|(mark, words)| match mark {
                Mark::Kept => words.clone(),
                Mark::Removed => format!("[-{words}]"),
                Mark::Added => format!("[+{words}]"),
            })
            .collect()
    }

    #[test]
    fn a_list_in_a_quote_is_the_quote_s() {
        let found = compared("- One\n\n> - a\n> - b\n", &[]);
        let said: Vec<(Kind, &Body)> = found.iter().map(|one| (one.kind, &one.body)).collect();
        assert_eq!(
            said[1..],
            [
                (Kind::Other, &Body::Same(None, "> - a".into())),
                (Kind::Other, &Body::Same(None, "> - b".into())),
            ]
        );
        assert_eq!(cells("> | app | 8 |"), ["app", "8"]);
    }

    #[test]
    fn a_link_to_a_ticket_or_a_pull_request_is_a_reference() {
        for (words, is) in [
            ("#12", true),
            ("site#31", true),
            ("ABC-12", true),
            ("the plan", false),
            ("#", false),
            ("x-ray", false),
            ("abc-12", false),
        ] {
            assert_eq!(is_reference(words), is, "{words}");
        }
    }

    #[test]
    fn a_document_is_about_its_first_paragraph() {
        assert_eq!(
            line(WEEK).as_deref(),
            Some("14 to 18 December: see #21."),
            "its words, without their marks"
        );
        assert_eq!(line("# A title\n\n- an item\n"), None);
        let long = line(&"a word ".repeat(80)).unwrap();
        assert!(long.chars().count() <= LINE_CHARS + 1 && long.ends_with("word…"));
    }

    #[test]
    fn what_changed_reads_word_by_word() {
        let runs = words(
            "The test read the file too early on Monday morning.",
            "The test waits for the file on Monday morning.",
        );
        assert_eq!(
            said(&runs),
            "The test [-read the file too early] [+waits for the file] on Monday morning."
        );
        assert_eq!(
            said(&words("One two.", "One two. Three.")),
            "One two. [+Three.]"
        );
        assert_eq!(said(&words("", "New.")), "[+New.]");
        assert_eq!(said(&words("Same.", "Same.")), "Same.");
        let many = "a b ".repeat(2_000);
        let other = "c d ".repeat(2_000);
        assert_eq!(words(&many, &other).len(), 2, "written again");
    }

    #[test]
    fn a_version_against_another_keeps_each_passage_in_its_place() {
        let before = WEEK.replace(
            "1. Merge\n   the colours",
            "1. Merge it\n1. Write the notes",
        );
        let before = before.replace("| app | 8 |", "| app | 7 |\n| docs | 1 |");
        let changes: Vec<Change> = merge::placed(&before, WEEK)
            .into_iter()
            .map(|placed| {
                let said = placed.to_json();
                let text = |key: &str| said[key].as_str().map(str::to_owned);
                Change {
                    at: placed.at,
                    passages: placed.passages,
                    before: text("before"),
                    after: text("after"),
                }
            })
            .collect();
        let drawn: Vec<String> = compared(WEEK, &changes)
            .iter()
            .map(|passage| match &passage.body {
                Body::Same(mark, text) => format!("{}{text}", mark.clone().unwrap_or_default()),
                Body::Words(mark, runs) => {
                    format!("{}{}", mark.clone().unwrap_or_default(), said(runs))
                }
                Body::Cells(cells) => {
                    let cells: Vec<String> = cells.iter().map(|cell| said(cell)).collect();
                    cells.join(" / ")
                }
            })
            .collect();
        assert_eq!(drawn[0], "# The week");
        assert_eq!(drawn[3], "1.Decide");
        assert!(
            drawn.contains(&"3.[-Write the notes]".to_owned())
                || drawn.contains(&"1.[-Write the notes]".to_owned()),
            "{drawn:?}"
        );
        assert!(drawn.contains(&"Project / Merged".to_owned()), "{drawn:?}");
        assert!(drawn.contains(&"app / [-7] [+8]".to_owned()), "{drawn:?}");
        assert!(drawn.contains(&"[-docs] / [-1]".to_owned()), "{drawn:?}");
        assert_eq!(drawn.last().unwrap(), "site / 3");
    }

    #[test]
    fn a_passage_under_an_item_is_drawn_under_it() {
        let text = "- One\n  - Two\n- Three\n\nAfter.\n";
        let levels: Vec<usize> = compared(text, &[change(None, Some("- Three"), 2)])
            .iter()
            .map(|passage| passage.level)
            .collect();
        assert_eq!(levels, [0, 1, 0, 0]);
        // One taken out at the end is drawn at the end.
        let gone = compared("A.\n", &[change(Some("B."), None, 1)]);
        assert_eq!(gone.len(), 2);
        assert_eq!(
            gone[1].body,
            Body::Words(None, vec![(Mark::Removed, "B.".into())])
        );
    }

    /// Each passage of `after` against `before`, as it is drawn.
    fn against(before: &str, after: &str) -> Vec<String> {
        let changes: Vec<Change> = merge::placed(&merge::normal(before), &merge::normal(after))
            .into_iter()
            .map(|placed| {
                let said = placed.to_json();
                let text = |key: &str| said[key].as_str().map(str::to_owned);
                Change {
                    at: placed.at,
                    passages: placed.passages,
                    before: text("before"),
                    after: text("after"),
                }
            })
            .collect();
        compared(after, &changes)
            .iter()
            .map(|passage| {
                let body = match &passage.body {
                    Body::Same(_, text) => text.clone(),
                    Body::Words(_, runs) => said(runs),
                    Body::Cells(cells) => {
                        let cells: Vec<String> = cells.iter().map(|cell| said(cell)).collect();
                        cells.join(" / ")
                    }
                };
                let done = |done: Option<bool>| match done {
                    Some(true) => "x ",
                    Some(false) => "o ",
                    None => "",
                };
                let was = done(passage.was_done);
                let was = if was.is_empty() { "" } else { was.trim_end() };
                let moved = if passage.moved { "moved " } else { "" };
                format!("{moved}{was}{}{body}", done(passage.done))
            })
            .collect()
    }

    #[test]
    fn what_changed_in_no_word_is_shown() {
        assert_eq!(
            against("- [ ] One\n- [x] Two\n", "- [x] One\n- [x] Two\n"),
            ["ox One", "x Two"]
        );
        assert_eq!(
            against(
                "See [the plan](https://a.test/1).\n",
                "See [the plan](https://a.test/2).\n"
            ),
            ["See [the [-plan](https://a.test/1).] [+plan](https://a.test/2).]"]
        );
        assert_eq!(
            against("One.\n\n## Next\n", "One.\n\n### Next\n")[1],
            "[-##] [+###] Next"
        );
    }

    #[test]
    fn a_passage_moved_says_so() {
        let drawn = against(
            "The first of them says this.\n\nThe second says that.\n\nThe third is last.\n",
            "The second says that.\n\nThe third is last.\n\nThe first of them says this.\n",
        );
        assert_eq!(
            drawn,
            [
                "The second says that.",
                "The third is last.",
                "moved The first of them says this."
            ]
        );
    }

    #[test]
    fn the_columns_of_a_table_are_compared_by_their_names() {
        let before = "| Project | Merged | Opened |\n|---|---|---|\n| app | 8 | 3 |\n";
        assert_eq!(
            against(before, "| Project | Opened |\n|---|---|\n| app | 3 |\n"),
            ["Project / [-Merged] / Opened", "app / [-8] / 3"]
        );
        assert_eq!(
            against(
                before,
                "| Project | Owner | Merged | Opened |\n|---|---|---|---|\n| app | - | 8 | 3 |\n"
            ),
            ["Project / [+Owner] / Merged / Opened", "app / [+-] / 8 / 3"]
        );
    }
}

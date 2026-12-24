//! A document as a window draws it: its blocks, the words that changed in a passage, and one
//! version against another. Pure functions of its Markdown.

use std::collections::BTreeMap;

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// A title, of its level.
    Title(u8),
    /// An item of a list, with what is under it.
    Item,
    Table,
    Other,
}

/// What a text is drawn by: Markdown that reads alone as it does in the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub shape: Shape,
    pub text: String,
}

/// The blocks of `text`: a paragraph, a title, each item of a list, a whole table.
pub fn blocks(text: &str) -> Vec<Block> {
    let text = merge::normal(text);
    let Ok(root) = markdown::to_mdast(&text, &ParseOptions::gfm()) else {
        let shape = Shape::Other;
        return vec![Block { shape, text }];
    };
    let source = |node: &Node| {
        let place = node.position();
        place.map_or("", |at| text[at.start.offset..at.end.offset].trim_end())
    };
    let mut found = Vec::new();
    for node in root.children().into_iter().flatten() {
        let shape = match node {
            Node::Heading(title) => Shape::Title(title.depth),
            Node::Table(_) => Shape::Table,
            Node::List(list) => {
                let first = list.start.unwrap_or(1) as usize;
                found.extend(list.children.iter().enumerate().map(|(k, item)| Block {
                    shape: Shape::Item,
                    text: match list.ordered {
                        true => numbered(source(item), first + k),
                        false => source(item).to_owned(),
                    },
                }));
                continue;
            }
            _ => Shape::Other,
        };
        let text = source(node).to_owned();
        found.push(Block { shape, text });
    }
    found
}

/// An item of an ordered list as the one `number`, whatever number its author typed.
fn numbered(item: &str, number: usize) -> String {
    let typed = item.bytes().take_while(u8::is_ascii_digit).count();
    let number = number.to_string();
    // What is under it stays under it when its number is wider.
    let wider = " ".repeat(number.len().saturating_sub(typed));
    let mut lines = item[typed..].split('\n');
    let mut said = format!("{number}{}", lines.next().unwrap_or_default());
    for line in lines {
        said.push('\n');
        if !line.is_empty() {
            said.push_str(&wider);
        }
        said.push_str(line);
    }
    said
}

/// The words of a Markdown text, without its marks.
pub fn plain(text: &str) -> String {
    fn walk(node: &Node, said: &mut String) {
        match node {
            Node::Text(text) => said.push_str(&text.value.replace('\n', " ")),
            Node::InlineCode(code) => said.push_str(&code.value),
            Node::Code(code) => said.push_str(&code.value),
            Node::Image(image) => said.push_str(&image.alt),
            Node::Html(html) => said.push_str(&html.value),
            Node::Break(_) => said.push(' '),
            _ => {
                for child in node.children().into_iter().flatten() {
                    walk(child, said);
                }
            }
        }
    }
    let mut said = String::new();
    if let Ok(root) = markdown::to_mdast(text.trim_start(), &ParseOptions::gfm()) {
        walk(&root, &mut said);
    }
    said.trim().to_owned()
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
    if a.len() * b.len() > MAX_PAIRS {
        put(&mut runs, Mark::Removed, before);
        put(&mut runs, Mark::Added, after);
        return runs;
    }
    // The longest words they share, from each place of both.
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
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            put(&mut runs, Mark::Kept, a[i]);
            i += 1;
            j += 1;
        } else if i < a.len()
            && (j == b.len() || shared[(i + 1) * wide + j] >= shared[i * wide + j + 1])
        {
            put(&mut runs, Mark::Removed, a[i]);
            i += 1;
        } else {
            put(&mut runs, Mark::Added, b[j]);
            j += 1;
        }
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
    pub body: Body,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Body {
    /// The same in both: its Markdown.
    Same(String),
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
    for change in changes {
        match (&change.before, &change.after) {
            (Some(before), None) => gone.entry(change.at).or_default().push(before),
            // Moved, it says the same: it is drawn as it is.
            (Some(before), Some(after)) if before == after => {}
            _ => {
                here.insert(change.at, change);
            }
        }
    }
    let mut made: Vec<Compared> = Vec::new();
    // The items a passage is under, by their indentation, each with its number.
    let mut items: Vec<(usize, usize)> = Vec::new();
    let mut at = 0;
    loop {
        for before in gone.remove(&at).unwrap_or_default() {
            made.push(taken_out(before, made.last(), items.len()));
        }
        let Some(passage) = passages.get(at) else {
            break;
        };
        let kind = passage.kind;
        let mark = place(&mut items, passage);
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
        let body = match kind {
            Kind::Head | Kind::Row => Body::Cells(match change {
                Some(_) => cells_compared(before.unwrap_or_default(), after),
                None => cells(after)
                    .into_iter()
                    .map(|cell| vec![(Mark::Kept, cell)])
                    .collect(),
            }),
            _ => match change {
                Some(_) => Body::Words(
                    mark,
                    words(&plain(before.unwrap_or_default()), &plain(after)),
                ),
                None => Body::Same(match &mark {
                    Some(number) => {
                        let typed = passage.text.trim_start();
                        let digits = typed.bytes().take_while(u8::is_ascii_digit).count();
                        format!("{}{}", number.trim_end_matches('.'), &typed[digits..])
                    }
                    None => passage.text.trim_start().to_owned(),
                }),
            },
        };
        made.push(Compared { kind, level, body });
        at += change.map_or(1, |change| change.passages.max(1));
    }
    made
}

/// Where a passage stands among the items before it, and its number when it is one of an ordered
/// list.
fn place(items: &mut Vec<(usize, usize)>, passage: &merge::Said) -> Option<String> {
    let depth = match passage.kind {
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
fn taken_out(before: &str, last: Option<&Compared>, under: usize) -> Compared {
    let own = merge::passages(before).into_iter().next();
    let (kind, depth) = own.map_or((Kind::Other, 0), |own| (own.kind, own.depth));
    let in_table = last.is_some_and(|last| matches!(last.kind, Kind::Head | Kind::Row));
    let out = |text: String| vec![(Mark::Removed, text)];
    // A row alone is a line of bars to the parser: the table it stood in says what it was.
    if kind == Kind::Head || (in_table && kind == Kind::Paragraph && before.contains('|')) {
        return Compared {
            kind: if kind == Kind::Head { kind } else { Kind::Row },
            level: 0,
            body: Body::Cells(cells(before).into_iter().map(out).collect()),
        };
    }
    let digits: String = before
        .trim_start()
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    Compared {
        kind,
        level: match kind {
            Kind::Heading => depth,
            Kind::Item => under.saturating_sub(1),
            _ => under,
        },
        body: Body::Words(
            (kind == Kind::Item && !digits.is_empty()).then(|| format!("{digits}.")),
            out(plain(before)),
        ),
    }
}

/// The cells of a table's row, their words alone; of its head, not the line under it.
fn cells(row: &str) -> Vec<String> {
    let line = row.trim_start().lines().next().unwrap_or_default().trim();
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
    found.iter().map(|cell| plain(cell)).collect()
}

fn cells_compared(before: &str, after: &str) -> Vec<Vec<Run>> {
    let was = match before.is_empty() {
        true => Vec::new(),
        false => cells(before),
    };
    cells(after)
        .into_iter()
        .enumerate()
        .map(|(k, now)| {
            let mut runs = Vec::new();
            match was.get(k) {
                Some(was) if *was == now => put(&mut runs, Mark::Kept, &now),
                was => {
                    let was = was.map_or("", String::as_str);
                    put(&mut runs, Mark::Removed, was);
                    if !was.is_empty() {
                        put(&mut runs, Mark::Kept, " ");
                    }
                    put(&mut runs, Mark::Added, &now);
                }
            }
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
    fn a_text_is_its_blocks_and_each_item_has_its_number() {
        let found = blocks(WEEK);
        let shapes: Vec<Shape> = found.iter().map(|block| block.shape).collect();
        assert_eq!(
            shapes,
            [
                Shape::Title(1),
                Shape::Other,
                Shape::Title(2),
                Shape::Item,
                Shape::Item,
                Shape::Table
            ]
        );
        assert_eq!(found[4].text, "2. Merge\n   the colours");
        assert!(found[5].text.ends_with("| site | 3 |"));
        assert!(blocks("").is_empty());
        assert_eq!(numbered("9. a\n   b", 10), "10. a\n    b");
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
                Body::Same(text) => text.clone(),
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
        assert_eq!(drawn[3], "1. Decide");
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
}

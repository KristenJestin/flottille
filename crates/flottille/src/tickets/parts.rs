//! A ticket's description a part at a time (#1836, `docs/tickets.md`, "A long description"): its
//! outline, one section, the passages that hold some words; and an edit of one part, made on the
//! tracker's own document (Jira's ADF, GitHub's Markdown) so that the rest keeps what the tracker
//! stored. Never a rendering sent back: a block of Jira's document is written again from its words
//! only when the passage replaced runs across it, and only when its words hold all of it.

use markdown::mdast::Node;
use markdown::{Constructs, ParseOptions};
use serde_json::{Value, json};

use crate::forge::masked;

/// How many passages `find` gives; the others are counted.
const PASSAGES: usize = 20;
/// The characters of context `find` gives on each side of what it found.
const CONTEXT: usize = 200;

/// One part of a description an `edit` changes.
#[derive(Debug, PartialEq)]
pub(super) enum Part {
    /// Text added at the end.
    Append(String),
    /// One passage, quoted exactly as a read gives it, and its new words.
    Replace { passage: String, with: String },
    /// One section by its heading: what is under the heading, replaced whole.
    Section { heading: String, body: String },
}

impl Part {
    /// The part an `edit` asks to change, none for a whole edit, or why the call is refused.
    pub(super) fn asked(args: &Value) -> Result<Option<Part>, String> {
        if args["action"] != "edit" {
            return Ok(None);
        }
        let given = |key: &str| args[key].as_str();
        let one_of = "refused: tickets edit takes one of body (the whole description), append, \
            replace with with, or section with body";
        match (
            given("append"),
            given("replace"),
            given("with"),
            given("section"),
            given("body"),
        ) {
            (None, None, None, None, _) => Ok(None),
            (Some(append), None, None, None, None) => match append.trim().is_empty() {
                true => Err("refused: tickets edit append is empty: what is added".into()),
                false => Ok(Some(Part::Append(append.to_owned()))),
            },
            (None, Some(passage), Some(with), None, None) => match passage.is_empty() {
                true => Err("refused: tickets edit replace is empty: quote the passage".into()),
                false => Ok(Some(Part::Replace {
                    passage: passage.to_owned(),
                    with: with.to_owned(),
                })),
            },
            (None, Some(_), None, None, None) => Err(
                "refused: tickets edit with replace needs with, the passage's new words (empty \
                 to take it out)"
                    .into(),
            ),
            (None, None, Some(_), None, None) => {
                Err("refused: tickets edit with with needs replace, the passage it replaces".into())
            }
            (None, None, None, Some(heading), Some(body)) => match heading.trim().is_empty() {
                true => Err("refused: tickets edit section is empty: name a heading".into()),
                false => Ok(Some(Part::Section {
                    heading: heading.to_owned(),
                    body: body.to_owned(),
                })),
            },
            (None, None, None, Some(_), None) => Err(
                "refused: tickets edit with section needs body, the section's new text (its \
                 heading is kept)"
                    .into(),
            ),
            _ => Err(one_of.into()),
        }
    }

    /// What the card says the edit does to the description of `ticket`.
    fn said(&self, ticket: &str) -> String {
        match self {
            Part::Append(_) => format!("It adds to the end of the description of {ticket}"),
            Part::Replace { .. } => {
                format!("It changes only one passage of the description of {ticket}")
            }
            Part::Section { heading, .. } => format!(
                "It changes only the section \"{}\" of the description of {ticket}",
                masked(heading.trim())
            ),
        }
    }
}

/// A part changed: what it was and what it becomes, as Markdown.
#[derive(Debug, PartialEq)]
pub(super) struct Change {
    pub before: String,
    pub after: String,
}

impl Change {
    /// The lines of the card of an edit of `part` on `ticket`: the part alone, before and after.
    pub(super) fn says(&self, ticket: &str, part: &Part) -> Vec<String> {
        let before = match self.before.trim() {
            "" => "nothing (it is added at the end)".to_owned(),
            before => masked(before),
        };
        let after = match self.after.trim() {
            "" => "nothing (it is taken out)".to_owned(),
            after => masked(after),
        };
        vec![
            format!(
                "{}, the rest kept as the tracker holds it",
                part.said(ticket)
            ),
            format!("Before: {before}"),
            format!("After: {after}"),
        ]
    }
}

/// A description as its tracker holds it, and as it is written back.
#[derive(Debug, PartialEq)]
pub(super) enum Document {
    /// Jira's ADF (`null` for no description).
    Adf(Value),
    /// GitHub's Markdown, or a Jira description held as a string.
    Markdown(String),
}

impl Document {
    /// The document with `part` changed, and the change; or why it cannot be (a passage found
    /// twice or not at all, a heading no section has).
    pub(super) fn edited(&self, part: &Part) -> Result<(Document, Change), String> {
        match self {
            Document::Markdown(text) => {
                edited_text(text, part).map(|(text, change)| (Document::Markdown(text), change))
            }
            // Writing it back would make a document of the whole text: no part of it would stay
            // as the site holds it.
            Document::Adf(Value::String(_)) => Err(
                "refused: this description is held by Jira as plain text, not as its document, so \
                 a part of it cannot be changed without writing it all again: edit it whole with \
                 body; nothing was written"
                    .into(),
            ),
            Document::Adf(document) => edited_adf(document, part),
        }
    }
}

fn options() -> ParseOptions {
    ParseOptions {
        constructs: Constructs {
            gfm_table: true,
            gfm_strikethrough: true,
            gfm_autolink_literal: true,
            ..Constructs::default()
        },
        ..ParseOptions::default()
    }
}

/// A heading of a Markdown text, at the top of it (not in a quote, a list or a code block).
#[derive(Debug)]
struct Heading {
    level: u8,
    title: String,
    /// Where its line starts and ends.
    start: usize,
    end: usize,
}

fn headings(text: &str) -> Vec<Heading> {
    let Ok(root) = markdown::to_mdast(text, &options()) else {
        return Vec::new();
    };
    root.children()
        .into_iter()
        .flatten()
        .filter_map(|node| match node {
            Node::Heading(heading) => {
                let at = heading.position.as_ref()?;
                Some(Heading {
                    level: heading.depth,
                    title: node
                        .to_string()
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" "),
                    start: at.start.offset,
                    end: at.end.offset,
                })
            }
            _ => None,
        })
        .collect()
}

/// A heading as it is named: its words, whatever their case, its `#` left out.
fn named(title: &str) -> String {
    title
        .trim()
        .trim_start_matches('#')
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Where the section of heading `at` ends: at the next heading of its level or above.
fn section_end(headings: &[Heading], at: usize, len: usize) -> usize {
    headings[at + 1..]
        .iter()
        .find(|next| next.level <= headings[at].level)
        .map_or(len, |next| next.start)
}

/// The heading named `name`, or why there is none to take.
fn heading_named(headings: &[Heading], name: &str) -> Result<usize, String> {
    let wanted = named(name);
    let found: Vec<usize> = (0..headings.len())
        .filter(|at| named(&headings[*at].title) == wanted)
        .collect();
    match found.as_slice() {
        [at] => Ok(*at),
        [] if headings.is_empty() => Err(format!(
            "the description has no section \"{}\": it has no heading",
            masked(name.trim())
        )),
        [] => Err(format!(
            "the description has no section \"{}\": its headings are {}",
            masked(name.trim()),
            masked(
                &headings
                    .iter()
                    .map(|h| h.title.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        )),
        many => Err(format!(
            "the description has {} headings \"{}\": a section of a heading found once only",
            many.len(),
            masked(name.trim())
        )),
    }
}

/// The outline of a description (its headings, each with the size of its section), for a
/// description too long to be read in one answer.
pub(super) fn outline(text: &str, ticket: &str) -> String {
    let headings = headings(text);
    let chars = text.chars().count();
    let again = |key: &str, what: &str| {
        format!(
            "{{\"action\": \"show\", \"ticket\": {}, \"{key}\": \"{what}\"}}",
            Value::from(ticket)
        )
    };
    let mut said = format!(
        "\nOutline of the description ({chars} characters, longer than one answer gives): read \
         one section whole with tickets {}, or the passages that hold some words with tickets {}\n",
        again("section", "<a heading>"),
        again("find", "<words>")
    );
    if headings.is_empty() {
        said.push_str("(no heading: find words in it)\n");
    }
    let top = headings.iter().map(|h| h.level).min().unwrap_or(1);
    for (at, heading) in headings.iter().enumerate() {
        let size = text[heading.start..section_end(&headings, at, text.len())]
            .chars()
            .count();
        said.push_str(&format!(
            "{}- {} ({size} characters)\n",
            "  ".repeat(usize::from(heading.level - top)),
            heading.title
        ));
    }
    said
}

/// The section of `text` under the heading `name`, its heading first, whole.
pub(super) fn section(text: &str, name: &str) -> Result<String, String> {
    let headings = headings(text);
    let at = heading_named(&headings, name)?;
    Ok(
        text[headings[at].start..section_end(&headings, at, text.len())]
            .trim()
            .to_owned(),
    )
}

/// Where `needle` is in `text`, whatever the case: the byte ranges, apart.
fn found_in(text: &str, needle: &str) -> Vec<(usize, usize)> {
    let wanted: Vec<char> = needle.chars().flat_map(char::to_lowercase).collect();
    let mut found = Vec::new();
    let mut from = 0;
    let starts: Vec<usize> = text.char_indices().map(|(at, _)| at).collect();
    for &start in &starts {
        if start < from {
            continue;
        }
        let mut chars = text[start..].char_indices().flat_map(|(at, c)| {
            c.to_lowercase()
                .map(move |lower| (at + c.len_utf8(), lower))
        });
        let mut end = start;
        let matched = wanted.iter().all(|want| match chars.next() {
            Some((after, c)) if c == *want => {
                end = start + after;
                true
            }
            _ => false,
        });
        if matched && !wanted.is_empty() {
            found.push((start, end));
            from = end;
        }
    }
    found
}

/// The nearest character boundary of `text` at or before `at`.
fn floor(text: &str, mut at: usize) -> usize {
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// The passages of `text` that hold `words`, each with a little context and the section it is in.
pub(super) fn find(text: &str, words: &str) -> String {
    let words = words.trim();
    let found = found_in(text, words);
    let shown = masked(words);
    if found.is_empty() {
        return format!("No passage of the description holds \"{shown}\".\n");
    }
    let headings = headings(text);
    // Each one with its context, those whose contexts meet as one passage.
    // (where it starts, where it ends, where the first found in it is)
    let mut passages: Vec<(usize, usize, usize)> = Vec::new();
    for (start, end) in &found {
        let from = floor(text, start.saturating_sub(CONTEXT));
        let to = floor(text, (end + CONTEXT).min(text.len()));
        match passages.last_mut() {
            Some(last) if from <= last.1 => last.1 = to,
            _ => passages.push((from, to, *start)),
        }
    }
    let times = match found.len() {
        1 => "1 time".to_owned(),
        n => format!("{n} times"),
    };
    let mut said = format!("\"{shown}\" is found {times} in the description:\n");
    for (from, to, first) in passages.iter().take(PASSAGES) {
        let under = headings
            .iter()
            .rev()
            .find(|h| h.start <= *first)
            .map_or_else(
                || "before any heading".to_owned(),
                |h| format!("in \"{}\"", h.title),
            );
        let before = if *from > 0 { "…" } else { "" };
        let after = if *to < text.len() { "…" } else { "" };
        said.push_str(&format!(
            "\n[{under}]\n{before}{}{after}\n",
            text[*from..*to].trim()
        ));
    }
    if passages.len() > PASSAGES {
        said.push_str(&format!(
            "\n… and {} more passages: give more words\n",
            passages.len() - PASSAGES
        ));
    }
    masked(&said)
}

/// Where `passage` is in `text`, exactly: refused when it is not there or there more than once.
fn once(text: &str, passage: &str) -> Result<usize, String> {
    let found: Vec<usize> = text.match_indices(passage).map(|(at, _)| at).collect();
    match found.as_slice() {
        [at] => Ok(*at),
        [] => Err(
            "refused: the passage is not found in the description: quote it exactly as show \
             gives it; nothing was written"
                .into(),
        ),
        many => Err(format!(
            "refused: the passage is found {} times in the description: quote more of it, so \
             that it is found once; nothing was written",
            many.len()
        )),
    }
}

/// A Markdown description with `part` changed.
fn edited_text(text: &str, part: &Part) -> Result<(String, Change), String> {
    match part {
        Part::Append(added) => {
            let added = added.trim();
            let text = match text.trim_end() {
                "" => added.to_owned(),
                kept => format!("{kept}\n\n{added}"),
            };
            Ok((
                text,
                Change {
                    before: String::new(),
                    after: added.to_owned(),
                },
            ))
        }
        Part::Replace { passage, with } => {
            let at = once(text, passage)?;
            let edited = format!("{}{with}{}", &text[..at], &text[at + passage.len()..]);
            Ok((
                edited,
                Change {
                    before: passage.clone(),
                    after: with.clone(),
                },
            ))
        }
        Part::Section { heading, body } => {
            let headings = headings(text);
            let at = heading_named(&headings, heading).map_err(|why| format!("refused: {why}"))?;
            let (start, end) = (headings[at].end, section_end(&headings, at, text.len()));
            let body = body.trim();
            let rest = &text[end..];
            let edited = match (body.is_empty(), rest.is_empty()) {
                (false, false) => format!("{}\n\n{body}\n\n{rest}", &text[..start]),
                (false, true) => format!("{}\n\n{body}\n", &text[..start]),
                (true, false) => format!("{}\n\n{rest}", &text[..start]),
                (true, true) => format!("{}\n", &text[..start]),
            };
            Ok((
                edited,
                Change {
                    before: text[start..end].trim().to_owned(),
                    after: body.to_owned(),
                },
            ))
        }
    }
}

fn blocks(document: &Value) -> Vec<Value> {
    document["content"].as_array().cloned().unwrap_or_default()
}

/// Each block of a document as a read gives it: its Markdown, empty for one a read leaves out.
fn block_texts(blocks: &[Value]) -> Vec<String> {
    blocks
        .iter()
        .map(|block| crate::adf::to_markdown(&json!({"type": "doc", "content": [block]})))
        .collect()
}

/// The Markdown a read gives of `texts` together, and where each one is in it (none for one a
/// read leaves out).
fn joined(texts: &[String]) -> (String, Vec<Option<(usize, usize)>>) {
    let mut whole = String::new();
    let mut spans = Vec::new();
    for text in texts {
        if text.is_empty() {
            spans.push(None);
            continue;
        }
        if !whole.is_empty() {
            whole.push_str("\n\n");
        }
        spans.push(Some((whole.len(), whole.len() + text.len())));
        whole.push_str(text);
    }
    (whole, spans)
}

/// The blocks of a Markdown text as ADF.
fn converted(text: &str) -> Vec<Value> {
    if text.trim().is_empty() {
        return Vec::new();
    }
    blocks(&crate::adf::from_markdown(text))
}

fn document_of(mut content: Vec<Value>) -> Value {
    // Jira holds a document of one block at least.
    if content.is_empty() {
        content.push(json!({"type": "paragraph"}));
    }
    json!({"type": "doc", "version": 1, "content": content})
}

/// An ADF description with `part` changed: only the blocks the part covers are new.
fn edited_adf(document: &Value, part: &Part) -> Result<(Document, Change), String> {
    let mut content = blocks(document);
    let texts = block_texts(&content);
    match part {
        Part::Append(added) => {
            content.extend(converted(added));
            let change = Change {
                before: String::new(),
                after: added.trim().to_owned(),
            };
            Ok((Document::Adf(document_of(content)), change))
        }
        Part::Section { heading, body } => {
            // The headings of the document's own blocks, as a read names them.
            let found: Vec<(usize, Heading)> = texts
                .iter()
                .enumerate()
                .filter(|(at, _)| content[*at]["type"] == "heading")
                .filter_map(|(at, text)| Some((at, headings(text).into_iter().next()?)))
                .collect();
            let (ats, listed): (Vec<usize>, Vec<Heading>) = found.into_iter().unzip();
            let index = heading_named(&listed, heading).map_err(|why| format!("refused: {why}"))?;
            let level = listed[index].level;
            let start = ats[index] + 1;
            let end = ats[index + 1..]
                .iter()
                .zip(&listed[index + 1..])
                .find(|(_, next)| next.level <= level)
                .map_or(content.len(), |(at, _)| *at);
            // What the agent read of the section is what goes: a heading the document holds
            // deeper (in a panel) ends it in a read and not here.
            let whole = joined(&texts).0;
            let read = section(&whole, heading).map_err(|why| format!("refused: {why}"))?;
            if read != joined(&texts[ats[index]..end]).0.trim() {
                return Err(format!(
                    "refused: the section \"{}\" does not end in Jira's document where it ends \
                     as it reads (a heading inside another block): replace passages of it, or ask \
                     the user; nothing was written",
                    masked(heading.trim())
                ));
            }
            if let Some(kind) = content[start..end].iter().find_map(unshown) {
                return Err(format!(
                    "refused: the section \"{}\" holds what a read does not show as it is ({kind}), \
                     which replacing it would delete unseen: replace passages of it, or ask the \
                     user; nothing was written",
                    masked(heading.trim())
                ));
            }
            let before = joined(&texts[start..end]).0;
            content.splice(start..end, converted(body));
            let change = Change {
                before,
                after: body.trim().to_owned(),
            };
            Ok((Document::Adf(document_of(content)), change))
        }
        Part::Replace { passage, with } => {
            let (whole, spans) = joined(&texts);
            let at = once(&whole, passage)?;
            let change = Change {
                before: passage.clone(),
                after: with.clone(),
            };
            let end = at + passage.len();
            // Within one text of the block the passage was found in, with plain words: that text
            // alone changes.
            if let Some(block) = (0..content.len())
                .find(|i| spans[*i].is_some_and(|(from, to)| from <= at && end <= to))
                && let Some(edited) = within_one_text(&content[block], passage, with)
            {
                content[block] = edited;
                return Ok((Document::Adf(document_of(content)), change));
            }
            let touched: Vec<usize> = (0..content.len())
                .filter(|i| spans[*i].is_some_and(|(from, to)| from < end && to > at))
                .collect();
            let (Some(&first), Some(&last)) = (touched.first(), touched.last()) else {
                return Err(
                    "refused: the passage is only the space between two blocks: quote words of \
                     them; nothing was written"
                        .into(),
                );
            };
            if let Some(kind) = content[first..=last].iter().find_map(rebuilt_loses) {
                return Err(format!(
                    "refused: the passage runs across a part of the description that its words \
                     alone do not hold ({kind}), which writing it again would lose: replace a \
                     passage within one text, or its section; nothing was written"
                ));
            }
            let (from, _) = spans[first].unwrap_or_default();
            let (_, to) = spans[last].unwrap_or_default();
            // What of the touched blocks is around the passage, which may begin or end between
            // two of them.
            let words = format!(
                "{}{with}{}",
                &whole[from..at.max(from)],
                &whole[end.min(to)..to]
            );
            content.splice(first..=last, converted(&words));
            Ok((Document::Adf(document_of(content)), change))
        }
    }
}

/// `block` with `passage` replaced in the one text node of it that holds it, when only one holds
/// it, once, the passage reads as its text does (no character a read escapes) and `with` is words
/// with no Markdown in them: none otherwise.
fn within_one_text(block: &Value, passage: &str, with: &str) -> Option<Value> {
    // What a read writes with a backslash, or as a line of its own: the words quoted would not
    // be the text's.
    if passage.contains([
        '\\', '*', '`', '[', ']', '<', '~', '_', '#', '>', '-', '+', '=', '|', '\n',
    ]) {
        return None;
    }
    let plain = with.is_empty()
        || crate::adf::from_markdown(with)
            == json!({"type": "doc", "version": 1, "content": [
                {"type": "paragraph", "content": [{"type": "text", "text": with}]}]});
    if !plain {
        return None;
    }
    let mut holding = 0;
    count_in(std::slice::from_ref(block), passage, &mut holding);
    if holding != 1 {
        return None;
    }
    let mut edited = [block.clone()];
    replace_in(&mut edited, passage, with).then(|| edited[0].clone())
}

fn count_in(nodes: &[Value], passage: &str, holding: &mut usize) {
    for node in nodes {
        if node["type"] == "text" {
            *holding += node["text"]
                .as_str()
                .unwrap_or_default()
                .matches(passage)
                .count();
        } else {
            count_in(&blocks(node), passage, holding);
        }
    }
}

/// Replaces `passage` in the text node that holds it; false when that would leave it empty.
fn replace_in(nodes: &mut [Value], passage: &str, with: &str) -> bool {
    for node in nodes {
        if node["type"] == "text" {
            let text = node["text"].as_str().unwrap_or_default();
            if text.contains(passage) {
                let edited = text.replacen(passage, with, 1);
                if edited.is_empty() {
                    return false;
                }
                node["text"] = edited.into();
                return true;
            }
        } else if let Some(children) = node.get_mut("content").and_then(Value::as_array_mut)
            && replace_in(children, passage, with)
        {
            return true;
        }
    }
    false
}

/// The first kind of node or mark in `node` that a read does not show as it is (a panel, a
/// media, an emoji, an underline…): none when its Markdown says all of its kinds.
fn unshown(node: &Value) -> Option<String> {
    const NODES: [&str; 14] = [
        "paragraph",
        "heading",
        "text",
        "hardBreak",
        "codeBlock",
        "bulletList",
        "orderedList",
        "listItem",
        "blockquote",
        "rule",
        "table",
        "tableRow",
        "tableHeader",
        "tableCell",
    ];
    const MARKS: [&str; 5] = ["strong", "em", "strike", "code", "link"];
    let kind = node["type"].as_str().unwrap_or_default();
    if !NODES.contains(&kind) {
        return Some(kind.to_owned());
    }
    if let Some(mark) = node["marks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|mark| mark["type"].as_str())
        .find(|mark| !MARKS.contains(mark))
    {
        return Some(format!("the mark {mark}"));
    }
    node["content"]
        .as_array()
        .into_iter()
        .flatten()
        .find_map(unshown)
}

/// What writing `node` again from its Markdown would lose, the first found: a kind a read does
/// not show (`unshown`), an attribute its Markdown does not give back (an id, a merged cell, a
/// cell's width or colour, a table's layout, a link's other attributes), a table whose first row
/// is not its header alone, or a cell holding more than one paragraph.
fn rebuilt_loses(node: &Value) -> Option<String> {
    if let Some(kind) = unshown(node) {
        return Some(kind);
    }
    lost_in(node)
}

fn lost_in(node: &Value) -> Option<String> {
    let kind = node["type"].as_str().unwrap_or_default();
    // Each attribute a block's Markdown writes, and the value it writes when it has one.
    let kept: &[(&str, Option<Value>)] = match kind {
        "heading" => &[("level", None)],
        "codeBlock" => &[("language", None)],
        "orderedList" => &[("order", None)],
        "table" => &[
            ("isNumberColumnEnabled", Some(Value::Bool(false))),
            ("layout", Some(json!("default"))),
        ],
        "tableHeader" | "tableCell" => &[("colspan", Some(json!(1))), ("rowspan", Some(json!(1)))],
        _ => &[],
    };
    for (key, value) in node["attrs"].as_object().into_iter().flatten() {
        let held = kept.iter().find(|(name, _)| name == key);
        match held {
            Some((_, None)) => {}
            Some((_, Some(default))) if default == value => {}
            _ => return Some(format!("the {key} of a {kind}")),
        }
    }
    for mark in node["marks"].as_array().into_iter().flatten() {
        let name = mark["type"].as_str().unwrap_or_default();
        let allowed: &[&str] = if name == "link" {
            &["href", "title"]
        } else {
            &[]
        };
        if let Some(key) = mark["attrs"]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(key, _)| key.as_str())
            .find(|key| !allowed.contains(key))
        {
            return Some(format!("the {key} of a {name} mark"));
        }
    }
    let children = node["content"].as_array().map_or(&[][..], Vec::as_slice);
    match kind {
        "table" => {
            let row_kinds = |row: &Value| -> Vec<String> {
                row["content"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|cell| cell["type"].as_str().unwrap_or_default().to_owned())
                    .collect()
            };
            let width = children.first().map_or(0, |row| row_kinds(row).len());
            for (at, row) in children.iter().enumerate() {
                let kinds = row_kinds(row);
                let wanted = if at == 0 { "tableHeader" } else { "tableCell" };
                if kinds.iter().any(|kind| kind != wanted) {
                    return Some("a table whose first row is not its header alone".into());
                }
                if kinds.len() != width {
                    return Some("a table whose rows are not all as wide".into());
                }
            }
        }
        "tableHeader" | "tableCell" => {
            let one_paragraph = match children {
                [] => true,
                [only] => only["type"] == "paragraph",
                _ => false,
            };
            if !one_paragraph {
                return Some(format!(
                    "a {kind} holding more than one paragraph, or a list"
                ));
            }
            if children
                .iter()
                .flat_map(|p| p["content"].as_array().into_iter().flatten())
                .any(|inline| inline["type"] == "hardBreak")
            {
                return Some(format!("a line break in a {kind}"));
            }
        }
        _ => {}
    }
    children.iter().find_map(lost_in)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(text: &str) -> Value {
        json!({"type": "text", "text": text})
    }

    fn paragraph(content: Value) -> Value {
        json!({"type": "paragraph", "content": content})
    }

    fn heading(level: u64, title: &str) -> Value {
        json!({"type": "heading", "attrs": {"level": level}, "content": [text(title)]})
    }

    fn doc(content: Value) -> Value {
        json!({"type": "doc", "version": 1, "content": content})
    }

    #[test]
    fn the_blocks_of_a_document_join_as_a_read_gives_it() {
        let document = doc(json!([
            heading(1, "Goal"),
            {"type": "status", "attrs": {"text": "DONE"}},
            paragraph(json!([text("Let users *log in*.")])),
            {"type": "bulletList", "content": [
                {"type": "listItem", "content": [paragraph(json!([text("a form")]))]}]}
        ]));
        let (whole, spans) = joined(&block_texts(&blocks(&document)));
        assert_eq!(whole, crate::adf::to_markdown(&document));
        assert_eq!(spans[1], None);
    }

    #[test]
    fn a_heading_in_a_code_block_is_no_section() {
        let text = "# A\n\none\n\n```\n# not one\n```\n\n## B\n\ntwo\n\n# C\n\nthree\n";
        let listed: Vec<String> = headings(text).into_iter().map(|h| h.title).collect();
        assert_eq!(listed, ["A", "B", "C"]);
        assert_eq!(
            section(text, "a").unwrap(),
            "# A\n\none\n\n```\n# not one\n```\n\n## B\n\ntwo"
        );
        assert_eq!(section(text, "## b").unwrap(), "## B\n\ntwo");
    }

    #[test]
    fn a_heading_named_twice_is_no_section_to_take() {
        let text = "# A\n\none\n\n# A\n\ntwo\n";
        let refused = section(text, "A").unwrap_err();
        assert!(refused.contains("2 headings \"A\""), "{refused}");
    }

    #[test]
    fn a_part_takes_one_way_at_a_time() {
        let asked = |args: Value| {
            let mut args = args;
            args["action"] = "edit".into();
            Part::asked(&args)
        };
        assert_eq!(asked(json!({"body": "all"})), Ok(None));
        assert_eq!(
            asked(json!({"append": "more"})),
            Ok(Some(Part::Append("more".into())))
        );
        assert_eq!(
            asked(json!({"replace": "a", "with": ""})),
            Ok(Some(Part::Replace {
                passage: "a".into(),
                with: String::new()
            }))
        );
        assert!(asked(json!({"append": "a", "section": "b", "body": "c"})).is_err());
        assert!(asked(json!({"replace": "a", "body": "c"})).is_err());
        assert!(asked(json!({"append": " "})).is_err());
    }

    #[test]
    fn a_passage_in_a_mention_s_block_is_not_written_again() {
        let document = doc(json!([paragraph(json!([
            text("Ask "),
            {"type": "mention", "attrs": {"id": "5b10ac8d82e05b22cc7d4ef5", "text": "@Ana"}},
            text(" about the plan.")
        ]))]));
        let part = Part::Replace {
            passage: "@Ana about".into(),
            with: "Ana *about*".into(),
        };
        let refused = Document::Adf(document.clone()).edited(&part).unwrap_err();
        assert!(refused.contains("(mention)"), "{refused}");

        // Within its text, the mention stays.
        let part = Part::Replace {
            passage: "the plan".into(),
            with: "the new plan".into(),
        };
        let (Document::Adf(edited), _) = Document::Adf(document).edited(&part).unwrap() else {
            panic!("an ADF document");
        };
        assert_eq!(edited["content"][0]["content"][1]["type"], "mention");
        assert_eq!(
            edited["content"][0]["content"][2]["text"],
            " about the new plan."
        );
    }

    #[test]
    fn a_description_held_as_a_string_is_not_edited_a_part_at_a_time() {
        let refused = Document::Adf(json!("First."))
            .edited(&Part::Append("More.".into()))
            .unwrap_err();
        assert!(refused.contains("plain text"), "{refused}");
    }

    /// Why `block` is not written again from its words, as `replace` across it would.
    fn rebuilt(block: Value) -> Option<String> {
        rebuilt_loses(&block)
    }

    fn table(rows: Value) -> Value {
        json!({"type": "table", "content": rows})
    }

    fn row(cells: Value) -> Value {
        json!({"type": "tableRow", "content": cells})
    }

    fn cell(kind: &str, attrs: Value, content: Value) -> Value {
        json!({"type": kind, "attrs": attrs, "content": content})
    }

    #[test]
    fn what_a_block_s_markdown_does_not_give_back_keeps_it_from_being_written_again() {
        let words = |t: &str| json!([paragraph(json!([text(t)]))]);
        let header = row(json!([cell("tableHeader", json!({}), words("A"))]));
        // What its Markdown gives back as it was.
        assert_eq!(rebuilt(paragraph(json!([text("plain")]))), None);
        assert_eq!(
            rebuilt(table(json!([
                header.clone(),
                row(json!([cell(
                    "tableCell",
                    json!({"colspan": 1, "rowspan": 1}),
                    words("b")
                )]))
            ]))),
            None
        );
        assert_eq!(
            rebuilt(paragraph(json!([{"type": "text", "text": "x", "marks": [
                {"type": "link", "attrs": {"href": "https://example.com", "title": "t"}}]}]))),
            None
        );
        // What it would lose.
        for (block, said) in [
            (
                json!({"type": "paragraph", "attrs": {"localId": "p-1"}, "content": [text("x")]}),
                "localId",
            ),
            (
                paragraph(json!([{"type": "text", "text": "x", "marks": [
                    {"type": "link", "attrs": {"href": "https://example.com", "id": "l-1"}}]}])),
                "the id of a link mark",
            ),
            (
                table(json!([
                    header.clone(),
                    row(json!([cell(
                        "tableCell",
                        json!({"colspan": 2}),
                        words("b")
                    )]))
                ])),
                "colspan",
            ),
            (
                table(json!([
                    header.clone(),
                    row(json!([cell(
                        "tableCell",
                        json!({"rowspan": 2}),
                        words("b")
                    )]))
                ])),
                "rowspan",
            ),
            (
                table(json!([
                    header.clone(),
                    row(json!([cell(
                        "tableCell",
                        json!({"colwidth": [120]}),
                        words("b")
                    )]))
                ])),
                "colwidth",
            ),
            (
                table(json!([
                    header.clone(),
                    row(json!([cell(
                        "tableCell",
                        json!({"background": "#ffeeee"}),
                        words("b")
                    )]))
                ])),
                "background",
            ),
            (
                json!({"type": "table", "attrs": {"layout": "wide"}, "content": [header.clone()]}),
                "layout",
            ),
            (
                table(json!([row(json!([cell(
                    "tableCell",
                    json!({}),
                    words("no header")
                )]))])),
                "first row",
            ),
            (
                table(json!([
                    header.clone(),
                    row(json!([cell(
                        "tableCell",
                        json!({}),
                        json!([
                            paragraph(json!([text("one")])),
                            paragraph(json!([text("two")]))
                        ])
                    )]))
                ])),
                "more than one paragraph",
            ),
            (
                table(json!([
                    header,
                    row(json!([cell(
                        "tableCell",
                        json!({}),
                        json!([
                    {"type": "bulletList", "content": [{"type": "listItem",
                        "content": [paragraph(json!([text("item")]))]}]}])
                    )]))
                ])),
                "a list",
            ),
        ] {
            let lost = rebuilt(block.clone()).unwrap_or_else(|| panic!("kept: {block}"));
            assert!(lost.contains(said), "{said}: {lost}");
        }
    }

    #[test]
    fn a_heading_inside_a_panel_ends_a_section_as_it_reads_and_the_section_is_refused() {
        let document = doc(json!([
            heading(2, "Setup"),
            paragraph(json!([text("one")])),
            {"type": "panel", "content": [heading(2, "Inner"), paragraph(json!([text("two")]))]},
            heading(2, "Notes")
        ]));
        let part = Part::Section {
            heading: "Setup".into(),
            body: "new".into(),
        };
        let refused = Document::Adf(document).edited(&part).unwrap_err();
        assert!(refused.contains("does not end"), "{refused}");
    }

    #[test]
    fn the_last_section_replaced_ends_the_text() {
        let part = Part::Section {
            heading: "B".into(),
            body: "new".into(),
        };
        let (edited, change) = Document::Markdown("# A\n\none\n\n# B\n\ntwo\n".into())
            .edited(&part)
            .unwrap();
        assert_eq!(
            edited,
            Document::Markdown("# A\n\none\n\n# B\n\nnew\n".into())
        );
        assert_eq!(change.before, "two");
    }
}

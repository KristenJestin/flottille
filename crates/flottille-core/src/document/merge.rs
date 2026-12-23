//! The merge of a document two write (`docs/documents.md`, "When both write"): a pure function of
//! three Markdown texts, passage by passage. A passage is what the Markdown parser says one is (a
//! paragraph, a title, a list's item, a table's row, a block of code), never a line. The agent's
//! goes in where the user wrote nothing; where both wrote, the user's words stay and the agent's
//! are kept beside, to be chosen.

use std::collections::BTreeMap;

use markdown::mdast::Node;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The most passages a document has: what bounds the time a merge takes.
pub const MAX_PASSAGES: usize = 2_000;

/// The most pairs of rewritten passages weighed by their words; past it they pair in their order.
const MAX_WEIGHED: usize = 40_000;

/// A passage both wrote: the user's words are in the text, the agent's are here until the user
/// keeps theirs or takes the agent's.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    /// What names it in its document.
    pub id: u64,
    /// The passage of the text it is about, by its place; where it would go, for one the user
    /// deleted.
    pub at: usize,
    /// The user's words, as the text holds them; none: they deleted the passage.
    pub mine: Option<String>,
    /// The agent's words; none: it took the passage out.
    pub other: Option<String>,
}

impl Choice {
    pub fn to_json(&self) -> Value {
        json!({"id": self.id, "at": self.at, "mine": self.mine, "other": self.other})
    }
}

/// What two texts written from the same one make together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Merged {
    pub text: String,
    /// The passages both wrote, in their order, numbered from 1.
    pub choices: Vec<Choice>,
}

/// One passage that is not the same in two texts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Changed {
    Added(String),
    Removed(String),
    Changed(String, String),
    /// The same words at another place.
    Moved(String),
}

impl Changed {
    pub fn to_json(&self) -> Value {
        match self {
            Changed::Added(after) => json!({"change": "added", "before": null, "after": after}),
            Changed::Removed(before) => {
                json!({"change": "removed", "before": before, "after": null})
            }
            Changed::Changed(before, after) => {
                json!({"change": "changed", "before": before, "after": after})
            }
            Changed::Moved(text) => json!({"change": "moved", "before": text, "after": text}),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Paragraph,
    Heading,
    Item,
    Row,
    Code,
    Other,
}

#[derive(Clone, Debug)]
struct Passage {
    kind: Kind,
    /// Its text, without the blank after it.
    body: String,
    /// The blank between it and the next.
    gap: String,
    /// What makes it the same passage: its words, however they are wrapped, aligned or numbered.
    key: String,
}

/// The text as it is kept and compared: one kind of line end, no blank line first, one line end
/// last; empty when it says nothing.
pub fn normal(text: &str) -> String {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let text = text.trim_start_matches('\n').trim_end();
    match text.is_empty() {
        true => String::new(),
        false => format!("{text}\n"),
    }
}

/// How many passages the text has.
pub fn count(text: &str) -> usize {
    split(text).len()
}

/// Where each passage of `text` starts: always at the start of a line.
fn starts(text: &str) -> BTreeMap<usize, Kind> {
    fn walk(node: &Node, text: &str, starts: &mut BTreeMap<usize, Kind>) {
        let kind = match node {
            Node::Root(_) | Node::List(_) | Node::Blockquote(_) | Node::Table(_) => None,
            Node::ListItem(_) => Some(Kind::Item),
            Node::Paragraph(_) => Some(Kind::Paragraph),
            Node::Heading(_) => Some(Kind::Heading),
            Node::TableRow(_) => Some(Kind::Row),
            Node::Code(_) => Some(Kind::Code),
            _ => Some(Kind::Other),
        };
        if let (Some(kind), Some(position)) = (kind, node.position()) {
            let at = position.start.offset.min(text.len());
            let line = text.as_bytes()[..at]
                .iter()
                .rposition(|byte| *byte == b'\n')
                .map_or(0, |end| end + 1);
            // The first to start on a line is the passage: an item, not the paragraph in it.
            starts.entry(line).or_insert(kind);
        }
        let within = match node {
            Node::Root(_)
            | Node::List(_)
            | Node::Blockquote(_)
            | Node::Table(_)
            | Node::ListItem(_) => node.children(),
            _ => None,
        };
        for child in within.into_iter().flatten() {
            walk(child, text, starts);
        }
    }
    // Where the passages are is all that is read: what is in a line (a link, a bold word) is not.
    let mut options = markdown::ParseOptions::gfm();
    options.constructs = markdown::Constructs {
        attention: false,
        autolink: false,
        character_reference: false,
        code_text: false,
        gfm_autolink_literal: false,
        gfm_label_start_footnote: false,
        gfm_strikethrough: false,
        html_text: false,
        label_end: false,
        label_start_image: false,
        label_start_link: false,
        ..options.constructs
    };
    let mut found = BTreeMap::new();
    if let Ok(root) = markdown::to_mdast(text, &options) {
        walk(&root, text, &mut found);
    }
    found
}

fn split(text: &str) -> Vec<Passage> {
    if text.trim().is_empty() {
        return Vec::new();
    }
    let mut starts: Vec<(usize, Kind)> = starts(text).into_iter().collect();
    // What comes before the first belongs to it: nothing of the text is outside a passage.
    match starts.first_mut() {
        Some(first) => first.0 = 0,
        None => starts.push((0, Kind::Other)),
    }
    let ends = starts
        .iter()
        .skip(1)
        .map(|(at, _)| *at)
        .chain([text.len()])
        .collect::<Vec<_>>();
    starts
        .iter()
        .zip(ends)
        .map(|((at, kind), end)| {
            let whole = &text[*at..end];
            let body = whole.trim_end();
            Passage {
                kind: *kind,
                body: body.to_owned(),
                gap: whole[body.len()..].to_owned(),
                key: key(*kind, body),
            }
        })
        .collect()
}

fn key(kind: Kind, body: &str) -> String {
    if kind == Kind::Code {
        return body.to_owned();
    }
    let mut words: Vec<&str> = body.split_whitespace().collect();
    // An item pushed one lower by another is not written again.
    if kind == Kind::Item
        && let Some(first) = words.first_mut()
        && let Some(number) = first.strip_suffix(['.', ')'])
        && !number.is_empty()
        && number.bytes().all(|byte| byte.is_ascii_digit())
    {
        *first = "1.";
    }
    let mut key = words.join(" ");
    // Nor is a table's head when its columns are aligned again.
    if kind == Kind::Row {
        while key.contains("----") {
            key = key.replace("----", "---");
        }
    }
    key
}

/// What became of a passage of the text both started from, in one of the two.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Became {
    Kept(usize),
    Rewritten(usize),
    Gone,
}

/// One of the two texts against the one it was written from.
struct Side {
    became: Vec<Became>,
    /// What it adds before each passage of the former text, and, last, after them all.
    added: Vec<Vec<usize>>,
    /// The passages it moved: gone from their place, the same words added elsewhere.
    moved: BTreeMap<usize, usize>,
}

fn align(from: &[Passage], to: &[Passage]) -> Side {
    let mut became = vec![Became::Gone; from.len()];
    let (mut at, mut other) = (0, 0);
    let kept = common(from, to);
    for (i, j) in kept.iter().copied().chain([(from.len(), to.len())]) {
        for (a, b) in rewritten(&from[at..i], &to[other..j]) {
            became[at + a] = Became::Rewritten(other + b);
        }
        if i < from.len() {
            became[i] = Became::Kept(j);
        }
        (at, other) = (i + 1, j + 1);
    }
    let mut added = vec![Vec::new(); from.len() + 1];
    let mut next = 0;
    for (i, became) in became.iter().enumerate() {
        if let Became::Kept(j) | Became::Rewritten(j) = became {
            added[i].extend(next..*j);
            next = j + 1;
        }
    }
    added[from.len()].extend(next..to.len());
    let mut moved = BTreeMap::new();
    for (i, _) in became
        .iter()
        .enumerate()
        .filter(|(_, became)| **became == Became::Gone)
    {
        let found = added
            .iter()
            .flatten()
            .find(|j| to[**j].key == from[i].key && !moved.values().any(|taken| taken == *j));
        if let Some(j) = found {
            moved.insert(i, *j);
        }
    }
    Side {
        became,
        added,
        moved,
    }
}

/// The passages of the same words in both texts, in the same order: the longest such list.
fn common(from: &[Passage], to: &[Passage]) -> Vec<(usize, usize)> {
    let same = |i: usize, j: usize| from[i].key == to[j].key;
    let most = from.len().min(to.len());
    let first = (0..most).take_while(|i| same(*i, *i)).count();
    let last = (0..most - first)
        .take_while(|k| same(from.len() - 1 - k, to.len() - 1 - k))
        .count();
    let (rows, columns) = (from.len() - first - last, to.len() - first - last);
    // `length[i][j]`: the longest list of what is left from `i` and `j` on.
    let mut length = vec![vec![0u16; columns + 1]; rows + 1];
    for i in (0..rows).rev() {
        for j in (0..columns).rev() {
            length[i][j] = match same(first + i, first + j) {
                true => length[i + 1][j + 1] + 1,
                false => length[i + 1][j].max(length[i][j + 1]),
            };
        }
    }
    let mut found: Vec<(usize, usize)> = (0..first).map(|i| (i, i)).collect();
    let (mut i, mut j) = (0, 0);
    while i < rows && j < columns {
        if same(first + i, first + j) {
            found.push((first + i, first + j));
            (i, j) = (i + 1, j + 1);
        } else if length[i + 1][j] >= length[i][j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    found.extend((0..last).map(|k| (from.len() - last + k, to.len() - last + k)));
    found
}

/// Which passages of `to` are those of `from` written again, none of either being the same: pairs
/// of one kind, in order, the ones that share the most words.
fn rewritten(from: &[Passage], to: &[Passage]) -> Vec<(usize, usize)> {
    if from.is_empty() || to.is_empty() {
        return Vec::new();
    }
    if from.len() * to.len() > MAX_WEIGHED {
        return (0..from.len().min(to.len()))
            .filter(|i| from[*i].kind == to[*i].kind)
            .map(|i| (i, i))
            .collect();
    }
    let words = |list: &[Passage]| -> Vec<Vec<String>> {
        list.iter()
            .map(|passage| {
                // Without what is no word: "three." and "three," are the same one.
                let mut words: Vec<String> = passage
                    .key
                    .split(|c: char| !c.is_alphanumeric())
                    .filter(|word| !word.is_empty())
                    .map(str::to_owned)
                    .collect();
                words.sort_unstable();
                words
            })
            .collect()
    };
    let (theirs, ours) = (words(from), words(to));
    let weight = |i: usize, j: usize| match from[i].kind == to[j].kind {
        // Two of one kind that share nothing are still one written over the other.
        true => 1 + 100 * shared(&theirs[i], &ours[j]) / (theirs[i].len() + ours[j].len()).max(1),
        false => 0,
    };
    let mut best = vec![vec![0usize; to.len() + 1]; from.len() + 1];
    let mut weights = vec![vec![0usize; to.len()]; from.len()];
    for i in (0..from.len()).rev() {
        for j in (0..to.len()).rev() {
            weights[i][j] = weight(i, j);
            let paired = match weights[i][j] {
                0 => 0,
                weight => weight + best[i + 1][j + 1],
            };
            best[i][j] = paired.max(best[i + 1][j]).max(best[i][j + 1]);
        }
    }
    let mut found = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < from.len() && j < to.len() {
        if weights[i][j] > 0 && best[i][j] == weights[i][j] + best[i + 1][j + 1] {
            found.push((i, j));
            (i, j) = (i + 1, j + 1);
        } else if best[i][j] == best[i + 1][j] {
            i += 1;
        } else {
            j += 1;
        }
    }
    found
}

/// How many words two sorted lists share, counted in both.
fn shared(a: &[String], b: &[String]) -> usize {
    let (mut i, mut j, mut found) = (0, 0, 0);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                found += 2;
                (i, j) = (i + 1, j + 1);
            }
        }
    }
    found
}

/// A passage of the text being made: whose words, and where it was in each text, which says what
/// goes between it and the next.
#[derive(Clone, Copy)]
struct Put<'a> {
    passage: &'a Passage,
    base: Option<usize>,
    ours: Option<usize>,
    theirs: Option<usize>,
}

/// What `ours` (the user's text) and `theirs` (the agent's), both written from `base`, make
/// together. Nothing of either is lost: what does not go in is a choice.
pub fn merge(base: &str, ours: &str, theirs: &str) -> Merged {
    let (base, ours, theirs) = (normal(base), normal(ours), normal(theirs));
    let whole = |text: &String| Merged {
        text: text.clone(),
        choices: Vec::new(),
    };
    if ours == base || ours == theirs {
        return whole(&theirs);
    }
    if theirs == base {
        return whole(&ours);
    }
    by_passage(&base, &ours, &theirs)
}

fn by_passage(base: &str, ours: &str, theirs: &str) -> Merged {
    let (base, ours, theirs) = (split(base), split(ours), split(theirs));
    let (mine, other) = (align(&base, &ours), align(&base, &theirs));
    let mut put: Vec<Put> = Vec::new();
    let mut choices: Vec<Choice> = Vec::new();
    let mut choose = |at: usize, mine: Option<&Passage>, other: Option<&Passage>| {
        choices.push(Choice {
            id: choices.len() as u64 + 1,
            at,
            mine: mine.map(|passage| passage.body.clone()),
            other: other.map(|passage| passage.body.clone()),
        });
    };
    for i in 0..=base.len() {
        for &j in &mine.added[i] {
            let from = mine.moved.iter().find(|(_, to)| **to == j).map(|(b, _)| *b);
            // One the user only moved has the agent's words, at the user's place.
            let (passage, there) = match from.map(|b| other.became[b]) {
                Some(Became::Rewritten(k)) => (&theirs[k], Some(k)),
                Some(Became::Kept(k)) => (&ours[j], Some(k)),
                _ => (&ours[j], None),
            };
            put.push(Put {
                passage,
                base: from,
                ours: Some(j),
                theirs: there,
            });
        }
        for &k in &other.added[i] {
            let twice = mine.added[i].iter().any(|j| ours[*j].key == theirs[k].key);
            // One the agent moved goes where it put it, unless the user wrote it, deleted it or
            // moved it: it stays where they left it.
            let from = other
                .moved
                .iter()
                .find(|(_, to)| **to == k)
                .map(|(b, _)| *b);
            let held = from.is_some_and(|b| !matches!(mine.became[b], Became::Kept(_)));
            if !twice && !held {
                put.push(Put {
                    passage: &theirs[k],
                    base: None,
                    ours: None,
                    theirs: Some(k),
                });
            }
        }
        let Some(former) = base.get(i) else {
            break;
        };
        let at = put.len();
        let mut keep = |passage, ours, theirs| {
            put.push(Put {
                passage,
                base: Some(i),
                ours: Some(ours),
                theirs,
            });
        };
        match (mine.became[i], other.became[i]) {
            (Became::Kept(j), Became::Kept(k)) => {
                // The same words: wrapped, aligned or numbered as the one who changed that.
                let passage = match ours[j].body == former.body {
                    true => &theirs[k],
                    false => &ours[j],
                };
                keep(passage, j, Some(k));
            }
            (Became::Kept(j), Became::Rewritten(k)) => keep(&theirs[k], j, Some(k)),
            (Became::Kept(_), Became::Gone) => {}
            (Became::Rewritten(j), Became::Kept(k)) => keep(&ours[j], j, Some(k)),
            (Became::Rewritten(j), Became::Rewritten(k)) => {
                if ours[j].key != theirs[k].key {
                    choose(at, Some(&ours[j]), Some(&theirs[k]));
                }
                keep(&ours[j], j, Some(k));
            }
            (Became::Rewritten(j), Became::Gone) => {
                if !other.moved.contains_key(&i) {
                    choose(at, Some(&ours[j]), None);
                }
                keep(&ours[j], j, None);
            }
            (Became::Gone, Became::Rewritten(k)) => {
                if !mine.moved.contains_key(&i) {
                    choose(at, None, Some(&theirs[k]));
                }
            }
            (Became::Gone, Became::Kept(_) | Became::Gone) => {}
        }
    }
    Merged {
        text: joined(&put, &base, &ours, &theirs),
        choices,
    }
}

/// The passages as one text, each followed by the blank it had before the same next one, or by
/// the one Markdown needs.
fn joined(put: &[Put], base: &[Passage], ours: &[Passage], theirs: &[Passage]) -> String {
    fn between(list: &[Passage], one: Option<usize>, next: Option<usize>) -> Option<&str> {
        (next? == one? + 1).then(|| list[one.unwrap_or_default()].gap.as_str())
    }
    let mut text = String::new();
    for (at, one) in put.iter().enumerate() {
        text.push_str(&one.passage.body);
        let Some(next) = put.get(at + 1) else {
            text.push('\n');
            break;
        };
        let was = between(base, one.base, next.base);
        let gap = match (
            between(ours, one.ours, next.ours),
            between(theirs, one.theirs, next.theirs),
        ) {
            (Some(mine), Some(other)) if Some(mine) == was => other,
            (Some(mine), _) => mine,
            (None, Some(other)) => other,
            (None, None) => needed(one.passage.kind, next.passage.kind),
        };
        text.push_str(gap);
    }
    text
}

fn needed(one: Kind, next: Kind) -> &'static str {
    match (one, next) {
        (Kind::Item, Kind::Item) | (Kind::Row, Kind::Row) => "\n",
        _ => "\n\n",
    }
}

/// What changed from one text to another, in the order of the new one.
pub fn changes(before: &str, after: &str) -> Vec<Changed> {
    let (from, to) = (split(&normal(before)), split(&normal(after)));
    let side = align(&from, &to);
    let mut found = Vec::new();
    for i in 0..=from.len() {
        for j in &side.added[i] {
            let body = to[*j].body.clone();
            found.push(match side.moved.values().any(|moved| moved == j) {
                true => Changed::Moved(body),
                false => Changed::Added(body),
            });
        }
        match side.became.get(i) {
            Some(Became::Rewritten(j)) => {
                found.push(Changed::Changed(from[i].body.clone(), to[*j].body.clone()));
            }
            Some(Became::Gone) if !side.moved.contains_key(&i) => {
                found.push(Changed::Removed(from[i].body.clone()));
            }
            _ => {}
        }
    }
    found
}

/// The passage of `text` the choice is about: the one of its words nearest to its place.
fn place(text: &[Passage], choice: &Choice) -> Option<usize> {
    let mine = choice.mine.as_deref()?.trim_end();
    (0..text.len())
        .filter(|i| text[*i].body == mine)
        .min_by_key(|i| i.abs_diff(choice.at))
}

/// The choices still open once the user made `after` of `before`: each follows its passage, and
/// one whose passage now says what the agent wrote is settled.
pub fn followed(choices: &[Choice], before: &str, after: &str) -> Vec<Choice> {
    if choices.is_empty() || before == after {
        return choices.to_vec();
    }
    let (from, to) = (split(before), split(after));
    let side = align(&from, &to);
    // Where what stood before the passage `at` now ends.
    let end = |at: usize| {
        side.became
            .iter()
            .take(at)
            .rev()
            .find_map(|became| match became {
                Became::Kept(j) | Became::Rewritten(j) => Some(j + 1),
                Became::Gone => None,
            })
            .unwrap_or(0)
    };
    choices
        .iter()
        .filter_map(|choice| {
            let mut choice = choice.clone();
            let now = match place(&from, &choice) {
                Some(i) => match (side.became[i], side.moved.get(&i)) {
                    (Became::Kept(j) | Became::Rewritten(j), _) => Some(j),
                    (Became::Gone, Some(j)) => Some(*j),
                    (Became::Gone, None) => None,
                },
                None => None,
            };
            choice.at = now.unwrap_or_else(|| end(choice.at.min(from.len())));
            choice.mine = now.map(|j| to[j].body.clone());
            let said = |other: &str| {
                now.map_or_else(
                    || side.added.iter().flatten().any(|j| to[*j].body == other),
                    |j| to[j].body == other,
                )
            };
            let settled = match choice.other.as_deref() {
                Some(other) => said(other.trim_end()),
                None => now.is_none(),
            };
            (!settled).then_some(choice)
        })
        .collect()
}

/// The choices still open once the agent handed `theirs`: one whose words it no longer says is
/// settled, since it took the user's or wrote others, which are a choice of their own.
pub fn still_said(choices: &[Choice], theirs: &str) -> Vec<Choice> {
    let theirs = split(theirs);
    let says = |text: &Option<String>| {
        text.as_deref()
            .is_some_and(|text| theirs.iter().any(|passage| passage.body == text.trim_end()))
    };
    choices
        .iter()
        .filter(|choice| match &choice.other {
            Some(_) => says(&choice.other),
            None => !says(&choice.mine),
        })
        .cloned()
        .collect()
}

/// `text` with the agent's words of the choice in place of the user's; none when the passage it
/// is about is no longer there.
pub fn taken(text: &str, choice: &Choice) -> Option<String> {
    let ours = split(text);
    let at = match &choice.mine {
        Some(_) => place(&ours, choice)?,
        None => choice.at.min(ours.len()),
    };
    let near = [at.checked_sub(1), Some(at)]
        .into_iter()
        .flatten()
        .filter_map(|i| ours.get(i).map(|passage| passage.kind));
    let other: Vec<Passage> = choice
        .other
        .iter()
        .map(|body| Passage {
            kind: alone(body, near.clone()),
            body: body.trim_end().to_owned(),
            gap: String::new(),
            key: String::new(),
        })
        .collect();
    let own = |i: usize| Put {
        passage: &ours[i],
        base: None,
        ours: Some(i),
        theirs: None,
    };
    let rest = at + usize::from(choice.mine.is_some());
    let mut put: Vec<Put> = (0..at).map(own).collect();
    put.extend(other.iter().enumerate().map(|(k, passage)| Put {
        passage,
        base: None,
        // Put over the user's, it has the blanks theirs had.
        ours: (choice.mine.is_some() && k == 0).then_some(at),
        theirs: Some(k),
    }));
    put.extend((rest..ours.len()).map(own));
    Some(joined(&put, &[], &ours, &other))
}

/// The kind of a passage out of its text, where a row reads as a paragraph and an item under
/// another as code: that of its neighbours when it is written as they are.
fn alone(body: &str, mut near: impl Iterator<Item = Kind>) -> Kind {
    let body = body.trim_start();
    let written_as = |kind: &Kind| match kind {
        Kind::Row => body.starts_with('|'),
        Kind::Item => body.starts_with(['-', '*', '+']) || body.starts_with(char::is_numeric),
        _ => false,
    };
    near.find(written_as).unwrap_or(Kind::Other)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One case: what both started from, the user's, the agent's, what they make, and each
    /// passage left to choose, the user's words then the agent's (`-`: none).
    struct Case {
        name: &'static str,
        base: &'static str,
        ours: &'static str,
        theirs: &'static str,
        text: &'static str,
        choices: &'static [(&'static str, &'static str)],
    }

    const CASES: &[Case] = &[
        Case {
            name: "each wrote its own paragraph",
            base: "One.\n\nTwo.\n\nThree.\n",
            ours: "One, mine.\n\nTwo.\n\nThree.\n",
            theirs: "One.\n\nTwo.\n\nThree, its.\n",
            text: "One, mine.\n\nTwo.\n\nThree, its.\n",
            choices: &[],
        },
        Case {
            name: "two paragraphs that touch, one each",
            base: "One.\n\nTwo.\n",
            ours: "One, mine.\n\nTwo.\n",
            theirs: "One.\n\nTwo, its.\n",
            text: "One, mine.\n\nTwo, its.\n",
            choices: &[],
        },
        Case {
            name: "both wrote the same paragraph",
            base: "The build is red.\n",
            ours: "The build is red since Monday.\n",
            theirs: "The build is green.\n",
            text: "The build is red since Monday.\n",
            choices: &[("The build is red since Monday.", "The build is green.")],
        },
        Case {
            name: "both wrote the same words",
            base: "The build is red.\n\nEnd.\n",
            ours: "The build is green.\n\nEnd.\n",
            theirs: "The build is green.\n\nEnd of it.\n",
            text: "The build is green.\n\nEnd of it.\n",
            choices: &[],
        },
        Case {
            name: "deleted by the user, changed by the agent",
            base: "One.\n\nTwo is here.\n\nThree.\n",
            ours: "One.\n\nThree.\n",
            theirs: "One.\n\nTwo is there.\n\nThree.\n",
            text: "One.\n\nThree.\n",
            choices: &[("-", "Two is there.")],
        },
        Case {
            name: "deleted by the user, untouched by the agent",
            base: "One.\n\nTwo.\n\nThree.\n",
            ours: "One.\n\nThree.\n",
            theirs: "One.\n\nTwo.\n\nThree, its.\n",
            text: "One.\n\nThree, its.\n",
            choices: &[],
        },
        Case {
            name: "changed by the user, deleted by the agent",
            base: "One.\n\nTwo is here.\n\nThree.\n",
            ours: "One.\n\nTwo is mine.\n\nThree.\n",
            theirs: "One.\n\nThree.\n",
            text: "One.\n\nTwo is mine.\n\nThree.\n",
            choices: &[("Two is mine.", "-")],
        },
        Case {
            name: "deleted by the agent alone",
            base: "One.\n\nTwo.\n\nThree.\n",
            ours: "One, mine.\n\nTwo.\n\nThree.\n",
            theirs: "One.\n\nThree.\n",
            text: "One, mine.\n\nThree.\n",
            choices: &[],
        },
        Case {
            name: "deleted by both",
            base: "One.\n\nTwo.\n\nThree.\n",
            ours: "One, mine.\n\nThree.\n",
            theirs: "One.\n\nThree, its.\n",
            text: "One, mine.\n\nThree, its.\n",
            choices: &[],
        },
        Case {
            name: "each added at the same place",
            base: "One.\n\nTwo.\n",
            ours: "One.\n\nMine.\n\nTwo.\n",
            theirs: "One.\n\nIts.\n\nTwo.\n",
            text: "One.\n\nMine.\n\nIts.\n\nTwo.\n",
            choices: &[],
        },
        Case {
            name: "both added the same",
            base: "One.\n",
            ours: "One.\n\nNew.\n",
            theirs: "One.\n\nNew.\n\nMore.\n",
            text: "One.\n\nNew.\n\nMore.\n",
            choices: &[],
        },
        Case {
            name: "a list, item by item",
            base: "- apples\n- pears\n- plums\n",
            ours: "- green apples\n- pears\n- plums\n",
            theirs: "- apples\n- pears\n- ripe plums\n- figs\n",
            text: "- green apples\n- pears\n- ripe plums\n- figs\n",
            choices: &[],
        },
        Case {
            name: "the items under an item",
            base: "- fruit\n  - apples\n  - pears\n- bread\n",
            ours: "- fruit\n  - green apples\n  - pears\n- bread\n",
            theirs: "- fruit\n  - apples\n  - ripe pears\n- bread\n",
            text: "- fruit\n  - green apples\n  - ripe pears\n- bread\n",
            choices: &[],
        },
        Case {
            name: "an item put first numbers the others again",
            base: "1. build\n2. test\n",
            ours: "1. build\n2. test twice\n",
            theirs: "1. pull\n2. build\n3. test\n",
            text: "1. pull\n2. build\n2. test twice\n",
            choices: &[],
        },
        Case {
            name: "a table, row by row",
            base: "| who | days |\n|---|---|\n| Ada | 2 |\n| Max | 3 |\n",
            ours: "| who | days |\n|---|---|\n| Ada | 4 |\n| Max | 3 |\n",
            theirs: "| who | days |\n|---|---|\n| Ada | 2 |\n| Max | 5 |\n| Zoe | 1 |\n",
            text: "| who | days |\n|---|---|\n| Ada | 4 |\n| Max | 5 |\n| Zoe | 1 |\n",
            choices: &[],
        },
        Case {
            name: "a row both wrote",
            base: "| who | days |\n|---|---|\n| Ada | 2 |\n",
            ours: "| who | days |\n|---|---|\n| Ada | 4 |\n",
            theirs: "| who | days |\n|---|---|\n| Ada | 5 |\n",
            text: "| who | days |\n|---|---|\n| Ada | 4 |\n",
            choices: &[("| Ada | 4 |", "| Ada | 5 |")],
        },
        Case {
            name: "a paragraph after a table stays out of it",
            base: "| a |\n|---|\n| 1 |\n| 2 |\n\nEnd.\n",
            ours: "| a |\n|---|\n| 1 |\n\nEnd.\n",
            theirs: "| a |\n|---|\n| 1 |\n| 2 |\n\nThe end.\n",
            text: "| a |\n|---|\n| 1 |\n\nThe end.\n",
            choices: &[],
        },
        Case {
            name: "a block of code is one passage, blank lines and all",
            base: "Run:\n\n```sh\na\n\nb\n```\n\nThen wait.\n",
            ours: "Run:\n\n```sh\na\n\nb\n```\n\nThen wait an hour.\n",
            theirs: "Run:\n\n```sh\na\n\nc\n```\n\nThen wait.\n",
            text: "Run:\n\n```sh\na\n\nc\n```\n\nThen wait an hour.\n",
            choices: &[],
        },
        Case {
            name: "a block of code both wrote",
            base: "```\na\n\nb\n```\n",
            ours: "```\na\n\nmine\n```\n",
            theirs: "```\nits\n\nb\n```\n",
            text: "```\na\n\nmine\n```\n",
            choices: &[("```\na\n\nmine\n```", "```\nits\n\nb\n```")],
        },
        Case {
            name: "a title and its text",
            base: "# Plan\n\nFirst.\n\n## Risks\n\nNone.\n",
            ours: "# The plan\n\nFirst.\n\n## Risks\n\nNone.\n",
            theirs: "# Plan\n\nFirst, then.\n\n## Risks\n\nOne.\n",
            text: "# The plan\n\nFirst, then.\n\n## Risks\n\nOne.\n",
            choices: &[],
        },
        Case {
            name: "wrapped again by the agent, corrected by the user",
            base: "A long line\nof words.\n\nTwo.\n",
            ours: "A long line\nof my words.\n\nTwo.\n",
            theirs: "A long line of\nwords.\n\nTwo, its.\n",
            text: "A long line\nof my words.\n\nTwo, its.\n",
            choices: &[],
        },
        Case {
            name: "moved by the user, changed by the agent",
            base: "Alpha is one.\n\nBeta is two.\n\nGamma is three.\n",
            ours: "Beta is two.\n\nGamma is three.\n\nAlpha is one.\n",
            theirs: "Alpha is one, its.\n\nBeta is two.\n\nGamma is three.\n",
            text: "Beta is two.\n\nGamma is three.\n\nAlpha is one, its.\n",
            choices: &[],
        },
        Case {
            name: "changed by the user, moved by the agent",
            base: "Alpha is one.\n\nBeta is two.\n\nGamma is three.\n",
            ours: "Alpha is mine.\n\nBeta is two.\n\nGamma is three.\n",
            theirs: "Beta is two.\n\nGamma is three.\n\nAlpha is one.\n",
            text: "Alpha is mine.\n\nBeta is two.\n\nGamma is three.\n",
            choices: &[],
        },
        Case {
            name: "deleted by the user, moved by the agent",
            base: "Alpha is one.\n\nBeta is two.\n\nGamma is three.\n",
            ours: "Beta is two.\n\nGamma is three.\n",
            theirs: "Beta is two.\n\nGamma is three.\n\nAlpha is one.\n",
            text: "Beta is two.\n\nGamma is three.\n",
            choices: &[],
        },
        Case {
            name: "all of it deleted by the user",
            base: "One is here.\n",
            ours: "",
            theirs: "One is there.\n",
            text: "",
            choices: &[("-", "One is there.")],
        },
        Case {
            name: "line ends of another system",
            base: "One.\r\n\r\nTwo.\r\n",
            ours: "One, mine.\r\n\r\nTwo.\r\n",
            theirs: "One.\n\nTwo, its.\n",
            text: "One, mine.\n\nTwo, its.\n",
            choices: &[],
        },
    ];

    fn said(choices: &[Choice]) -> Vec<(String, String)> {
        let words = |text: &Option<String>| text.clone().unwrap_or_else(|| "-".to_owned());
        choices
            .iter()
            .map(|choice| (words(&choice.mine), words(&choice.other)))
            .collect()
    }

    #[test]
    fn the_merge_of_each_case() {
        let mut wrong = Vec::new();
        for case in CASES {
            let merged = merge(case.base, case.ours, case.theirs);
            let choices: Vec<(String, String)> = case
                .choices
                .iter()
                .map(|(mine, other)| ((*mine).to_owned(), (*other).to_owned()))
                .collect();
            if merged.text != case.text || said(&merged.choices) != choices {
                wrong.push(format!("{}: {merged:#?}", case.name));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    /// The passages of what each wrote are in the text or in a choice, whatever was written.
    #[test]
    fn nothing_either_wrote_is_lost() {
        for case in CASES {
            let base = split(&normal(case.base));
            for (ours, theirs) in [(case.ours, case.theirs), (case.theirs, case.ours)] {
                let merged = merge(case.base, ours, theirs);
                let kept: Vec<String> = split(&merged.text)
                    .into_iter()
                    .map(|passage| passage.key)
                    .chain(
                        merged
                            .choices
                            .iter()
                            .flat_map(|choice| choice.mine.iter().chain(&choice.other))
                            .flat_map(|text| split(text))
                            .map(|passage| passage.key),
                    )
                    .collect();
                for passage in split(&normal(ours)).iter().chain(&split(&normal(theirs))) {
                    if base.iter().any(|former| former.key == passage.key) {
                        continue;
                    }
                    // A row alone is a paragraph to the parser: its words are what is looked for.
                    assert!(
                        kept.iter().any(|kept| kept.contains(&passage.key)),
                        "{}: lost {:?} of {merged:#?}",
                        case.name,
                        passage.body
                    );
                }
            }
        }
    }

    #[test]
    fn one_text_changed_alone_is_that_text_to_the_letter() {
        for case in CASES {
            let base = normal(case.base);
            for text in [case.ours, case.theirs] {
                let text = normal(text);
                for (ours, theirs) in [(&base, &text), (&text, &base), (&text, &text)] {
                    let merged = by_passage(&base, ours, theirs);
                    assert_eq!(merged.text, text, "{}", case.name);
                    assert_eq!(merged.choices, [], "{}", case.name);
                }
            }
        }
    }

    #[test]
    fn a_text_is_its_passages_end_to_end() {
        let text = "  \nIntro:\n- a\n- b\n\n  more of b\n\n> quoted\n>\n> twice\n\n---\n\n<b>x</b>\n\n\
            | a |\n|---|\n| 1 |\nAfter.\n\n    code\n\n[link]: https://example.com\n";
        let passages = split(text);
        let whole: String = passages
            .iter()
            .map(|passage| format!("{}{}", passage.body, passage.gap))
            .collect();
        assert_eq!(whole, text);
        assert_eq!(passages[0].body, "  \nIntro:");
        assert_eq!(passages[1].body, "- a");
        assert_eq!(passages[2].body, "- b");
        assert_eq!(passages[3].body, "  more of b");
    }

    #[test]
    fn what_changed_is_said_by_passage() {
        let found = changes(
            "# Plan\n\nBuild it.\n\nShip it.\n\nOld.\n",
            "# Plan\n\nBuild it twice.\n\nShip it.\n\nNew one.\n\nAnd another.\n",
        );
        assert_eq!(
            found,
            [
                Changed::Changed("Build it.".into(), "Build it twice.".into()),
                Changed::Changed("Old.".into(), "New one.".into()),
                Changed::Added("And another.".into()),
            ]
        );
        assert_eq!(
            changes(
                "A one.\n\nB two.\n\nC three.\n",
                "B two.\n\nC three.\n\nA one.\n"
            ),
            [Changed::Moved("A one.".into())]
        );
        assert_eq!(changes("A.\n", "A.\n"), []);
    }

    #[test]
    fn a_choice_is_taken_where_its_passage_is() {
        let merged = merge(
            "One.\n\nTwo is here.\n\nThree.\n",
            "One.\n\nTwo is mine.\n\nThree.\n",
            "One.\n\nTwo is its.\n\nThree.\n",
        );
        assert_eq!(
            taken(&merged.text, &merged.choices[0]).as_deref(),
            Some("One.\n\nTwo is its.\n\nThree.\n")
        );
        // One the user deleted comes back where it was.
        let merged = merge(
            "- a\n- b is here\n- c\n",
            "- a\n- c\n",
            "- a\n- b is there\n- c\n",
        );
        assert_eq!(
            taken(&merged.text, &merged.choices[0]).as_deref(),
            Some("- a\n- b is there\n- c\n")
        );
        let merged = merge(
            "| a |\n|---|\n| 1 is |\n| 2 |\n",
            "| a |\n|---|\n| 2 |\n",
            "| a |\n|---|\n| 1 was |\n| 2 |\n",
        );
        assert_eq!(
            taken(&merged.text, &merged.choices[0]).as_deref(),
            Some("| a |\n|---|\n| 1 was |\n| 2 |\n")
        );
        // One the agent took out goes, and what is around it stays apart.
        let merged = merge(
            "| a |\n|---|\n| 1 |\n\nTwo is here.\n\nEnd.\n",
            "| a |\n|---|\n| 1 |\n\nTwo is mine.\n\nEnd.\n",
            "| a |\n|---|\n| 1 |\n\nEnd.\n",
        );
        assert_eq!(
            taken(&merged.text, &merged.choices[0]).as_deref(),
            Some("| a |\n|---|\n| 1 |\n\nEnd.\n")
        );
    }

    #[test]
    fn a_choice_the_agent_no_longer_says_is_settled() {
        let merged = merge("Two is here.\n", "Two is mine.\n", "Two is its.\n");
        assert_eq!(still_said(&merged.choices, "Two is its.\n").len(), 1);
        assert_eq!(still_said(&merged.choices, "Two is mine.\n"), []);
        // One it took out and puts back as the user wrote it.
        let merged = merge("A.\n\nTwo is here.\n", "A.\n\nTwo is mine.\n", "A.\n");
        assert_eq!(still_said(&merged.choices, "A.\n").len(), 1);
        assert_eq!(still_said(&merged.choices, "A.\n\nTwo is mine.\n"), []);
    }

    #[test]
    fn a_choice_follows_its_passage_until_it_is_settled() {
        let merged = merge("Two is here.\n", "Two is mine.\n", "Two is its.\n");
        let before = &merged.text;

        // More written before it and in it: it is still about that passage.
        let after = "First.\n\nTwo is mine, really.\n";
        let open = followed(&merged.choices, before, after);
        assert_eq!(open.len(), 1);
        assert_eq!(open[0].mine.as_deref(), Some("Two is mine, really."));
        assert_eq!(open[0].at, 1);
        assert_eq!(
            taken(after, &open[0]).as_deref(),
            Some("First.\n\nTwo is its.\n")
        );
        // The agent's words written by hand settle it; the passage deleted does not.
        assert_eq!(followed(&merged.choices, before, "Two is its.\n"), []);
        let gone = followed(&merged.choices, before, "First.\n");
        assert_eq!(gone.len(), 1);
        assert_eq!(gone[0].other.as_deref(), Some("Two is its."));
    }
}

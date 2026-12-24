//! The merge of a document two write (`docs/documents.md`, "When both write"): a pure function of
//! three Markdown texts, passage by passage. A passage is what the Markdown parser says one is (a
//! paragraph, a title, a list's item, a table's row, a block of code), never a line. The agent's
//! goes in where the user wrote nothing; where both wrote, the user's words stay and the agent's
//! are kept beside, to be chosen.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use markdown::mdast::Node;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::By;

/// The most passages a document has: what bounds the time a merge takes.
pub const MAX_PASSAGES: usize = 2_000;

/// The most pairs of rewritten passages weighed by their words; past it they pair in their order.
const MAX_WEIGHED: usize = 40_000;

/// A passage both wrote: the user's words are in the text, the others are here until the user keeps
/// theirs or takes them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    /// What names it in its document.
    pub id: u64,
    /// The passage of the text it is about, by its place; where it would go, for one the user
    /// deleted.
    pub at: usize,
    /// The user's words, as the text holds them (several passages when they split one); none: they
    /// deleted the passage.
    pub mine: Option<String>,
    /// The other words; none: the passage taken out.
    pub other: Option<String>,
    /// Whose the other words are: the agent's, or the user's own, written from another client.
    pub by: By,
}

impl Choice {
    pub fn to_json(&self) -> Value {
        json!({"id": self.id, "at": self.at, "mine": self.mine, "other": self.other,
            "by": self.by.as_str()})
    }
}

/// What two texts written from the same one make together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Merged {
    pub text: String,
    /// The passages both wrote, in their order, numbered from 1, the other words the agent's.
    pub choices: Vec<Choice>,
    /// What each was in the text both started from; none for one the agent added.
    former: Vec<Option<String>>,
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
    /// How deep it is: a title's level, the indentation of anything else.
    depth: usize,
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
fn starts(text: &str) -> BTreeMap<usize, (Kind, usize)> {
    fn walk(node: &Node, text: &str, starts: &mut BTreeMap<usize, (Kind, usize)>) {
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
            let depth = match node {
                Node::Heading(heading) => heading.depth.into(),
                _ => text[line..]
                    .bytes()
                    .take_while(|byte| *byte == b' ' || *byte == b'\t')
                    .count(),
            };
            starts.entry(line).or_insert((kind, depth));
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
    let mut starts: Vec<(usize, (Kind, usize))> = starts(text).into_iter().collect();
    // What comes before the first belongs to it: nothing of the text is outside a passage.
    match starts.first_mut() {
        Some(first) => first.0 = 0,
        None => starts.push((0, (Kind::Other, 0))),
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
        .map(|((at, (kind, depth)), end)| {
            let whole = &text[*at..end];
            let body = whole.trim_end();
            Passage {
                kind: *kind,
                depth: *depth,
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
    /// The passages it adds, those it moved left out.
    new: BTreeSet<usize>,
}

/// The passages one of the two made of one: none when it deleted it.
type Run = Option<Range<usize>>;

/// Words the user wrote, and the passage of the former text they wrote them over, when they did.
struct Written<'a> {
    key: &'a str,
    over: Option<usize>,
}

/// `to` against the text it was written from. What it says that is in `written` it took from the
/// user: it is no passage of its own, and is neither added nor paired with another.
fn align(from: &[Passage], to: &[Passage], written: &[Written]) -> Side {
    let kept = common(from, to);
    let (stays, holds): (BTreeSet<usize>, BTreeSet<usize>) = kept.iter().copied().unzip();
    let mut written: Vec<&Written> = written.iter().collect();
    let mut took: BTreeMap<usize, Option<usize>> = BTreeMap::new();
    for k in (0..to.len()).filter(|k| !holds.contains(k)) {
        if let Some(at) = written.iter().position(|words| words.key == to[k].key) {
            let over = written.remove(at).over.filter(|i| !stays.contains(i));
            took.insert(k, over);
        }
    }
    let agreed: BTreeSet<usize> = took.values().flatten().copied().collect();
    // The same words elsewhere are the passage moved, never another one written again.
    let mut moved = BTreeMap::new();
    let mut placed = BTreeSet::new();
    for i in (0..from.len()).filter(|i| !stays.contains(i) && !agreed.contains(i)) {
        let found = (0..to.len()).find(|j| {
            to[*j].key == from[i].key
                && !holds.contains(j)
                && !took.contains_key(j)
                && !placed.contains(j)
        });
        if let Some(j) = found {
            placed.insert(j);
            moved.insert(i, j);
        }
    }
    let mut became = vec![Became::Gone; from.len()];
    let (mut at, mut other) = (0, 0);
    for (i, j) in kept.iter().copied().chain([(from.len(), to.len())]) {
        let former: Vec<usize> = (at..i)
            .filter(|a| !agreed.contains(a) && !moved.contains_key(a))
            .collect();
        let new: Vec<usize> = (other..j)
            .filter(|b| !took.contains_key(b) && !placed.contains(b))
            .collect();
        let passages = |list: &[usize], of: &[Passage]| -> Vec<Passage> {
            list.iter().map(|i| of[*i].clone()).collect()
        };
        for (a, b) in rewritten(&passages(&former, from), &passages(&new, to)) {
            became[former[a]] = Became::Rewritten(new[b]);
        }
        if i < from.len() {
            became[i] = Became::Kept(j);
        }
        (at, other) = (i + 1, j + 1);
    }
    let own = |range: Range<usize>| range.filter(|k| !took.contains_key(k)).collect::<Vec<_>>();
    let mut added = vec![Vec::new(); from.len() + 1];
    let mut next = 0;
    for (i, became) in became.iter().enumerate() {
        if let Became::Kept(j) | Became::Rewritten(j) = became {
            added[i].extend(own(next..*j));
            next = j + 1;
        }
    }
    added[from.len()].extend(own(next..to.len()));
    for (k, over) in &took {
        if let Some(i) = over {
            became[*i] = Became::Rewritten(*k);
        }
    }
    let new = added.iter().flatten().copied();
    let new = new.filter(|j| !placed.contains(j)).collect();
    Side {
        became,
        added,
        moved,
        new,
    }
}

impl Side {
    /// Whether the passage `i` of the former text is no longer there, at any place.
    fn deleted(&self, i: usize) -> bool {
        self.became[i] == Became::Gone && !self.moved.contains_key(&i)
    }

    /// The passages of `to` that are the passage `i` of `from` written again: several when it was
    /// split, those beside it that hold the words it no longer does.
    fn run(&self, i: usize, j: usize, from: &[Passage], to: &[Passage]) -> Range<usize> {
        let mut left = without(words(&from[i]), &words(&to[j]));
        let mut half = |x: usize| {
            if !self.new.contains(&x) {
                return false;
            }
            let own = words(&to[x]);
            let kind = to[x].kind == from[i].kind || to[x].kind == Kind::Paragraph;
            // Three words of five, of `shared`'s two for each.
            let half = kind && !own.is_empty() && shared(&own, &left) * 5 >= own.len() * 6;
            if half {
                left = without(std::mem::take(&mut left), &own);
            }
            half
        };
        let (mut start, mut end) = (j, j + 1);
        while end < to.len() && half(end) {
            end += 1;
        }
        while start > 0 && half(start - 1) {
            start -= 1;
        }
        start..end
    }
}

/// The words of a passage, sorted: "Three." and "three," are the same one.
fn words(passage: &Passage) -> Vec<String> {
    let mut words: Vec<String> = passage
        .key
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect();
    words.sort_unstable();
    words
}

/// The words of a sorted list less those of another, one for one.
fn without(from: Vec<String>, less: &[String]) -> Vec<String> {
    let mut less = less.iter().peekable();
    from.into_iter()
        .filter(|word| {
            while less.next_if(|other| *other < word).is_some() {}
            less.next_if(|other| *other == word).is_none()
        })
        .collect()
}

/// The passages of `list` a text says as one, with the blanks between them.
fn said(list: &[Passage], run: Range<usize>) -> String {
    let mut text = String::new();
    for i in run.clone() {
        text.push_str(&list[i].body);
        if i + 1 < run.end {
            text.push_str(&list[i].gap);
        }
    }
    text
}

/// The passages in a row of `list` that say `text`, whatever the blanks between them.
fn runs<'a>(list: &'a [Passage], text: &'a str) -> impl Iterator<Item = Range<usize>> + 'a {
    let text = text.trim_end();
    (0..list.len()).filter_map(move |start| {
        let mut rest = text;
        for (i, passage) in list.iter().enumerate().skip(start) {
            rest = rest.strip_prefix(passage.body.as_str())?;
            if rest.is_empty() {
                return Some(start..i + 1);
            }
            // The blank between two: up to the line the next one starts on.
            let blank = &rest[..rest.len() - rest.trim_start().len()];
            rest = &rest[blank.rfind('\n')? + 1..];
        }
        None
    })
}

/// What holds the passage `k` of `list`: the titles over it and the items it is under, the nearest
/// first.
fn holders(list: &[Passage], k: usize) -> Vec<usize> {
    let mut found = Vec::new();
    let mut level = usize::MAX;
    let mut indent = list[k].depth;
    let mut in_list = list[k].kind != Kind::Heading;
    if !in_list {
        level = list[k].depth;
    }
    for i in (0..k).rev() {
        let passage = &list[i];
        if passage.kind == Kind::Heading {
            in_list = false;
            if passage.depth < level {
                level = passage.depth;
                found.push(i);
            }
        } else if in_list && passage.kind == Kind::Item && passage.depth < indent {
            indent = passage.depth;
            found.push(i);
        } else if passage.kind != Kind::Item && passage.depth == 0 {
            in_list = false;
        }
    }
    found
}

/// What the title or the item `i` of `list` holds, itself first.
fn held(list: &[Passage], i: usize) -> Range<usize> {
    let head = &list[i];
    let end = (i + 1..list.len()).find(|x| match head.kind {
        Kind::Heading => list[*x].kind == Kind::Heading && list[*x].depth <= head.depth,
        _ => list[*x].kind == Kind::Heading || list[*x].depth <= head.depth,
    });
    i..end.unwrap_or(list.len())
}

/// Whether the passage `k` the agent added is in what the user deleted: a section, an item, a list
/// or a table of which they left nothing. It has no place in their text.
/// `was_at`: where each of the agent's passages was in the former text, when it was there.
fn in_deleted(
    k: usize,
    base: &[Passage],
    theirs: &[Passage],
    mine: &Side,
    was_at: &[Option<usize>],
) -> bool {
    let former = |x: usize| was_at[x];
    let gone = holders(theirs, k)
        .into_iter()
        .filter_map(former)
        .any(|i| held(base, i).all(|i| mine.deleted(i)));
    if gone || !matches!(theirs[k].kind, Kind::Item | Kind::Row) {
        return gone;
    }
    // The list or the table it is in.
    let same = |x: &usize| {
        let passage = &theirs[*x];
        passage.kind == theirs[k].kind || (theirs[k].kind == Kind::Item && passage.depth > 0)
    };
    let around: Vec<usize> = (0..k)
        .rev()
        .take_while(same)
        .chain((k + 1..theirs.len()).take_while(same))
        .filter_map(former)
        .collect();
    !around.is_empty() && around.iter().all(|i| mine.deleted(*i))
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
            .filter(|i| shared(&words(&from[*i]), &words(&to[*i])) > 0)
            .map(|i| (i, i))
            .collect();
    }
    let all = |list: &[Passage]| -> Vec<Vec<String>> { list.iter().map(words).collect() };
    let (theirs, ours) = (all(from), all(to));
    // Two that share no word are not one written over the other.
    let weight = |i: usize, j: usize| match from[i].kind == to[j].kind {
        true => {
            (100 * shared(&theirs[i], &ours[j])).div_ceil((theirs[i].len() + ours[j].len()).max(1))
        }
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
        former: Vec::new(),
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
    let mine = align(&base, &ours, &[]);
    let over = mine
        .became
        .iter()
        .enumerate()
        .filter_map(|(i, became)| match became {
            Became::Rewritten(j) => Some((*j, Some(i))),
            _ => None,
        });
    let new = mine.new.iter().map(|j| (*j, None));
    let written: Vec<Written> = over
        .chain(new)
        .map(|(j, over)| Written {
            key: &ours[j].key,
            over,
        })
        .collect();
    let other = align(&base, &theirs, &written);
    // The passages both wrote, or the user deleted, and what each made of them.
    let mut runs: BTreeMap<usize, (Run, Run)> = BTreeMap::new();
    for i in 0..base.len() {
        let run = |side: &Side, list: &[Passage]| match side.became[i] {
            Became::Kept(j) | Became::Rewritten(j) => Some(side.run(i, j, &base, list)),
            Became::Gone => None,
        };
        let both = match (mine.became[i], other.became[i]) {
            (Became::Rewritten(j), Became::Rewritten(k)) => ours[j].key != theirs[k].key,
            (Became::Rewritten(_), Became::Gone) => !other.moved.contains_key(&i),
            (Became::Gone, Became::Rewritten(_)) => true,
            _ => false,
        };
        if both {
            runs.insert(i, (run(&mine, &ours), run(&other, &theirs)));
        }
    }
    // What the agent made of one is put, or left to choose, whole: none of it is added beside.
    let whole: BTreeSet<usize> = runs
        .values()
        .filter_map(|(_, other)| other.clone())
        .flatten()
        .collect();
    // The rest of a passage the user split is put beside its main part.
    let halves: BTreeSet<usize> = runs
        .values()
        .filter_map(|(mine, _)| mine.clone())
        .flatten()
        .collect();
    let mut was_at = vec![None; theirs.len()];
    for (i, became) in other.became.iter().enumerate() {
        if let Became::Kept(k) | Became::Rewritten(k) = became {
            was_at[*k] = Some(i);
        }
    }
    let nowhere: BTreeSet<usize> = other
        .added
        .iter()
        .flatten()
        .copied()
        .filter(|k| ours.is_empty() || in_deleted(*k, &base, &theirs, &mine, &was_at))
        .collect();
    let mut put: Vec<Put> = Vec::new();
    let mut choices: Vec<Choice> = Vec::new();
    let mut former: Vec<Option<String>> = Vec::new();
    let mut choose =
        |at: usize, was: Option<&Passage>, mine: Option<String>, other: Option<String>| {
            choices.push(Choice {
                id: choices.len() as u64 + 1,
                at,
                mine,
                other,
                by: By::Agent,
            });
            former.push(was.map(|passage| passage.body.clone()));
        };
    for i in 0..=base.len() {
        for &j in mine.added[i].iter().filter(|j| !halves.contains(j)) {
            let from = mine.moved.iter().find(|(_, to)| **to == j).map(|(b, _)| *b);
            // One the user only moved has the agent's words, at the user's place.
            if let Some((None, Some(run))) = from.and_then(|b| runs.get(&b)) {
                put.extend(run.clone().map(|k| Put {
                    passage: &theirs[k],
                    base: None,
                    ours: (run.len() == 1).then_some(j),
                    theirs: Some(k),
                }));
                continue;
            }
            let there = from.and_then(|b| match other.became[b] {
                Became::Kept(k) => Some(k),
                _ => None,
            });
            put.push(Put {
                passage: &ours[j],
                base: from,
                ours: Some(j),
                theirs: there,
            });
        }
        for &k in other.added[i].iter().filter(|k| !whole.contains(k)) {
            let from = other
                .moved
                .iter()
                .find(|(_, to)| **to == k)
                .map(|(b, _)| *b);
            // One the agent moved goes where it put it, unless the user wrote it, deleted it or
            // moved it, or has nothing left there: it stays where they left it.
            match (from, nowhere.contains(&k)) {
                (Some(b), nowhere) if nowhere || !matches!(mine.became[b], Became::Kept(_)) => {}
                (None, true) => choose(put.len(), None, None, Some(theirs[k].body.clone())),
                _ => put.push(Put {
                    passage: &theirs[k],
                    base: None,
                    ours: None,
                    theirs: Some(k),
                }),
            }
        }
        let Some(was) = base.get(i) else {
            break;
        };
        if let Some((run, others)) = runs.get(&i)
            && !mine.moved.contains_key(&i)
        {
            choose(
                put.len(),
                Some(was),
                run.clone().map(|run| said(&ours, run)),
                others.clone().map(|run| said(&theirs, run)),
            );
        }
        let mine_alone = |j: usize| Put {
            passage: &ours[j],
            base: None,
            ours: Some(j),
            theirs: None,
        };
        let run = runs.get(&i).and_then(|(mine, _)| mine.clone());
        let mut keep = |passage, j: usize, theirs| {
            let run = run.clone().unwrap_or(j..j + 1);
            put.extend((run.start..j).map(mine_alone));
            put.push(Put {
                passage,
                base: Some(i),
                ours: Some(j),
                theirs,
            });
            put.extend((j + 1..run.end).map(mine_alone));
        };
        match (mine.became[i], other.became[i]) {
            (Became::Kept(j), Became::Kept(k)) => {
                // The same words: wrapped, aligned or numbered as the one who changed that.
                let passage = match ours[j].body == was.body {
                    true => &theirs[k],
                    false => &ours[j],
                };
                keep(passage, j, Some(k));
            }
            (Became::Kept(j), Became::Rewritten(k)) => keep(&theirs[k], j, Some(k)),
            (Became::Kept(j), Became::Gone) => {
                if other.moved.get(&i).is_some_and(|k| nowhere.contains(k)) {
                    keep(&ours[j], j, None);
                }
            }
            (Became::Rewritten(j), Became::Kept(k) | Became::Rewritten(k)) => {
                keep(&ours[j], j, Some(k));
            }
            (Became::Rewritten(j), Became::Gone) => keep(&ours[j], j, None),
            (Became::Gone, _) => {}
        }
    }
    Merged {
        text: joined(&put, &base, &ours, &theirs),
        choices,
        former,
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
    let side = align(&from, &to, &[]);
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

/// The passages of `text` the choice is about: those of its words nearest to its place.
fn place(text: &[Passage], choice: &Choice) -> Option<Range<usize>> {
    runs(text, choice.mine.as_deref()?).min_by_key(|run| run.start.abs_diff(choice.at))
}

/// The choices still open once `after` was made of `before`: each follows its passage, and one
/// whose passage now says the other words is settled.
fn followed(choices: &[Choice], before: &str, after: &str) -> Vec<Choice> {
    if choices.is_empty() || before == after {
        return choices.to_vec();
    }
    let (from, to) = (split(before), split(after));
    let side = align(&from, &to, &[]);
    let now = |i: usize| match side.became[i] {
        Became::Kept(j) | Became::Rewritten(j) => Some(j),
        Became::Gone => side.moved.get(&i).copied(),
    };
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
            let run = place(&from, &choice).and_then(|run| {
                let all: Vec<usize> = run.filter_map(now).collect();
                Some(*all.iter().min()?..*all.iter().max()? + 1)
            });
            choice.at = match &run {
                Some(run) => run.start,
                None => end(choice.at.min(from.len())),
            };
            choice.mine = run.map(|run| said(&to, run));
            let settled = match choice.other.as_deref().map(str::trim_end) {
                Some(other) => {
                    choice.mine.as_deref() == Some(other)
                        || (runs(&to, other).next().is_some()
                            && runs(&from, other).next().is_none())
                }
                None => choice.mine.is_none(),
            };
            (!settled).then_some(choice)
        })
        .collect()
}

/// The choices still open once the agent handed `theirs`: one whose words it no longer says is
/// settled, since it took the user's or wrote others, which are a choice of their own.
fn still_said(choices: &[Choice], theirs: &str) -> Vec<Choice> {
    let theirs = split(theirs);
    let says = |text: &str| runs(&theirs, text).next().is_some();
    choices
        .iter()
        .filter(|choice| match (&choice.other, &choice.mine) {
            _ if choice.by == By::User => true,
            (Some(other), _) => says(other),
            (None, Some(mine)) => !says(mine),
            (None, None) => false,
        })
        .cloned()
        .collect()
}

/// `text` with the other words of the choice in place of the user's; none when the passage it is
/// about is no longer there.
fn taken(text: &str, choice: &Choice) -> Option<String> {
    let ours = split(text);
    let run = match &choice.mine {
        Some(_) => place(&ours, choice)?,
        None => {
            let at = choice.at.min(ours.len());
            at..at
        }
    };
    let near = [run.start.checked_sub(1), Some(run.start)]
        .into_iter()
        .flatten()
        .filter_map(|i| ours.get(i).map(|passage| passage.kind));
    let other = choice.other.as_ref().map(|body| Passage {
        kind: alone(body, near),
        depth: 0,
        body: body.trim_end().to_owned(),
        gap: String::new(),
        key: String::new(),
    });
    let own = |i: usize| Put {
        passage: &ours[i],
        base: None,
        ours: Some(i),
        theirs: None,
    };
    let mut put: Vec<Put> = (0..run.start).map(own).collect();
    put.extend(other.iter().map(|passage| Put {
        passage,
        base: None,
        // Put over one of the user's, it has the blanks theirs had.
        ours: (run.len() == 1).then_some(run.start),
        theirs: None,
    }));
    put.extend((run.end..ours.len()).map(own));
    Some(joined(&put, &[], &ours, &[]))
}

/// A document as both write it: what a change of either makes of it, and of what is left to
/// choose.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Both {
    /// The agent's text: what its next one is written from.
    pub handed: String,
    /// What the document says.
    pub text: String,
    pub choices: Vec<Choice>,
    /// The last number a choice was given: none is given twice.
    pub numbered: u64,
}

impl Both {
    /// The agent hands a whole text, which it may write from memory: the user's words stay where
    /// they wrote.
    pub fn handed(&self, given: &str) -> Both {
        let merged = merge(&self.handed, &self.text, given);
        let open = still_said(&self.choices, given);
        let open = followed(&open, &self.text, &merged.text);
        self.with(given.to_owned(), merged.text, open, merged.choices)
    }

    /// The agent makes `text` of what the document says now, whose words it quoted: it has read
    /// them, the user's included. Its own text has that change alone: what else the user wrote is
    /// still theirs.
    pub fn quoted(&self, text: &str) -> Both {
        let mut own = merge(&self.text, &self.handed, text);
        // From the last: the place of those before is as it was.
        while let Some(choice) = own.choices.pop() {
            if let Some(took) = taken(&own.text, &choice) {
                own.text = took;
            }
        }
        // A passage it wrote again is no longer to choose.
        let open = still_said(&self.choices, &own.text)
            .iter()
            .filter_map(|choice| {
                let now = followed(std::slice::from_ref(choice), &self.text, text).pop()?;
                (now.mine == choice.mine).then_some(now)
            })
            .collect();
        self.with(own.text, text.to_owned(), open, Vec::new())
    }

    /// The user makes `text` of `from`, what the document said when they started.
    pub fn corrected(&self, from: &str, text: &str) -> Both {
        let mut merged = merge(from, text, &self.text);
        let handed = split(&self.handed);
        let says = |text: &str| runs(&handed, text).next().is_some();
        for (choice, former) in merged.choices.iter_mut().zip(&merged.former) {
            // What is there now and is not the agent's is theirs, from another client.
            let agents = match &choice.other {
                Some(other) => says(other),
                None => !former.as_deref().is_some_and(says),
            };
            if !agents {
                choice.by = By::User;
            }
        }
        let open = followed(&self.choices, &self.text, &merged.text);
        self.with(self.handed.clone(), merged.text, open, merged.choices)
    }

    /// The user takes the other words of the choice `id`; none when it is not there, or its
    /// passage no longer is.
    pub fn took(&self, id: u64) -> Option<Both> {
        let choice = self.choices.iter().find(|choice| choice.id == id)?;
        let text = taken(&self.text, choice)?;
        let rest: Vec<Choice> = self
            .choices
            .iter()
            .filter(|c| c.id != id)
            .cloned()
            .collect();
        let open = followed(&rest, &self.text, &text);
        Some(self.with(self.handed.clone(), text, open, Vec::new()))
    }

    fn with(&self, handed: String, text: String, open: Vec<Choice>, new: Vec<Choice>) -> Both {
        let mut choices: Vec<Choice> = open
            .into_iter()
            .filter(|old| {
                // One passage has one choice, the last; two deleted at one place are two.
                !new.iter().any(|new| match &new.mine {
                    Some(_) => (new.at, &new.mine) == (old.at, &old.mine),
                    None => old.mine.is_none() && new.other == old.other,
                })
            })
            .collect();
        let numbered = self.numbered + new.len() as u64;
        choices.extend(
            (self.numbered + 1..)
                .zip(new)
                .map(|(id, choice)| Choice { id, ..choice }),
        );
        choices.sort_by_key(|choice| (choice.at, choice.id));
        Both {
            handed,
            text,
            choices,
            numbered,
        }
    }
}

/// Whether most of the words of `before` are no longer in `after`.
pub fn drops_most(before: &str, after: &str) -> bool {
    let all = |text: &str| {
        let mut all: Vec<String> = split(text).iter().flat_map(words).collect();
        all.sort_unstable();
        all
    };
    let before = all(before);
    // `shared` counts each in both.
    shared(&before, &all(after)) < before.len()
}

/// The characters and the passages of `text` that are not the agent's `handed`.
pub fn own(text: &str, handed: &str) -> (usize, usize) {
    let handed: BTreeSet<String> = split(handed)
        .into_iter()
        .map(|passage| passage.key)
        .collect();
    split(text)
        .iter()
        .filter(|passage| !handed.contains(&passage.key))
        .fold((0, 0), |(characters, passages), passage| {
            (characters + passage.body.chars().count(), passages + 1)
        })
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
            name: "added by the user, taken over by the agent",
            base: "- Ada: 2 days\n",
            ours: "- Ada: 2 days\n- Max: 2 days\n",
            theirs: "- Ada: 5 weeks\n- Max: 2 days\n",
            text: "- Ada: 5 weeks\n- Max: 2 days\n",
            choices: &[],
        },
        Case {
            name: "added by the user, taken over by the agent at another place",
            base: "# Plan\n\nOne is here.\n",
            ours: "# Plan\n\nMine.\n\nOne is here.\n",
            theirs: "# Plan\n\nOne is there.\n\nMine.\n",
            text: "# Plan\n\nMine.\n\nOne is there.\n",
            choices: &[],
        },
        Case {
            name: "corrected by the user, taken over by the agent at another place",
            base: "One is here.\n\nTwo.\n\nThree.\n",
            ours: "One is mine.\n\nTwo.\n\nThree.\n",
            theirs: "Two.\n\nThree.\n\nOne is mine.\n",
            text: "One is mine.\n\nTwo.\n\nThree.\n",
            choices: &[],
        },
        Case {
            name: "two passages that share no word are not one written again",
            base: "Alpha.\n\nEnd.\n",
            ours: "Wholly other words.\n\nEnd.\n",
            theirs: "Alpha, its.\n\nEnd.\n",
            text: "Wholly other words.\n\nEnd.\n",
            choices: &[("-", "Alpha, its.")],
        },
        Case {
            name: "added by the agent to a section the user deleted",
            base: "# A\n\nOne.\n\n# B\n\nTwo.\n",
            ours: "# A\n\nOne.\n",
            theirs: "# A\n\nOne.\n\n# B\n\nTwo.\n\nThree.\n",
            text: "# A\n\nOne.\n",
            choices: &[("-", "Three.")],
        },
        Case {
            name: "a section of its own after the one the user deleted",
            base: "# A\n\nOne.\n\n# B\n\nTwo.\n",
            ours: "# A\n\nOne.\n",
            theirs: "# A\n\nOne.\n\n# B\n\nTwo.\n\n# C\n\nThree.\n",
            text: "# A\n\nOne.\n\n# C\n\nThree.\n",
            choices: &[],
        },
        Case {
            name: "added to a section whose title alone the user deleted",
            base: "# A\n\nOne.\n\n# B\n\nTwo.\n",
            ours: "# A\n\nOne.\n\nTwo.\n",
            theirs: "# A\n\nOne.\n\n# B\n\nTwo.\n\nThree.\n",
            text: "# A\n\nOne.\n\nTwo.\n\nThree.\n",
            choices: &[],
        },
        Case {
            name: "a row added to a table the user deleted",
            base: "Days:\n\n| who |\n|---|\n| Ada |\n\nEnd.\n",
            ours: "Days:\n\nEnd.\n",
            theirs: "Days:\n\n| who |\n|---|\n| Ada |\n| Max |\n\nEnd.\n",
            text: "Days:\n\nEnd.\n",
            choices: &[("-", "| Max |")],
        },
        Case {
            name: "an item added under one the user deleted",
            base: "- bread\n- fruit\n  - apples\n",
            ours: "- bread\n",
            theirs: "- bread\n- fruit\n  - apples\n  - figs\n",
            text: "- bread\n",
            choices: &[("-", "  - figs")],
        },
        Case {
            name: "moved by the agent into a section the user deleted",
            base: "# A\n\nOne is here.\n\n# B\n\nTwo.\n",
            ours: "# A\n\nOne is here.\n",
            theirs: "# A\n\n# B\n\nTwo.\n\nOne is here.\n",
            text: "# A\n\nOne is here.\n",
            choices: &[],
        },
        Case {
            name: "split by the user, changed by the agent",
            base: "Before.\n\nThe build is red and the tests are slow.\n\nAfter.\n",
            ours: "Before.\n\nThe build is red.\n\nThe tests are slow.\n\nAfter.\n",
            theirs: "Before.\n\nThe build is green and the tests are slow.\n\nAfter.\n",
            text: "Before.\n\nThe build is red.\n\nThe tests are slow.\n\nAfter.\n",
            choices: &[(
                "The build is red.\n\nThe tests are slow.",
                "The build is green and the tests are slow.",
            )],
        },
        Case {
            name: "changed by the user, split by the agent",
            base: "The build is red and the tests are slow.\n\nAfter.\n",
            ours: "The build is green and the tests are slow.\n\nAfter.\n",
            theirs: "The build is red.\n\nThe tests are slow.\n\nAfter.\n",
            text: "The build is green and the tests are slow.\n\nAfter.\n",
            choices: &[(
                "The build is green and the tests are slow.",
                "The build is red.\n\nThe tests are slow.",
            )],
        },
        Case {
            name: "the same words written by each under its own title",
            base: "# Risks\n\nTo write.\n\n# Costs\n\nTo write.\n",
            ours: "# Risks\n\nNone.\n\n# Costs\n\nTo write.\n",
            theirs: "# Risks\n\nTo write.\n\n# Costs\n\nNone.\n",
            text: "# Risks\n\nNone.\n\n# Costs\n\nNone.\n",
            choices: &[],
        },
        Case {
            name: "the same title added by each to another section",
            base: "# A\n\nOne.\n\n# B\n\nTwo.\n",
            ours: "# A\n\nOne.\n\n### Tests\n\nUnits.\n\n# B\n\nTwo.\n",
            theirs: "# A\n\nOne.\n\n# B\n\nTwo.\n\n### Tests\n\nFrames.\n",
            text: "# A\n\nOne.\n\n### Tests\n\nUnits.\n\n# B\n\nTwo.\n\n### Tests\n\nFrames.\n",
            choices: &[],
        },
        Case {
            name: "the same title added by both to one section",
            base: "# A\n\nOne.\n",
            ours: "# A\n\nOne.\n\n### Tests\n\nUnits.\n",
            theirs: "# A\n\nOne.\n\n### Tests\n\nFrames.\n",
            text: "# A\n\nOne.\n\n### Tests\n\nUnits.\n\nFrames.\n",
            choices: &[],
        },
        Case {
            name: "added by the user to a section the agent moved",
            base: "# P\n\n## A\n\na1\n\n## B\n\nb1\n\nb2\n\nb3\n",
            ours: "# P\n\n## A\n\na1\n\nN\n\n## B\n\nb1\n\nb2\n\nb3\n",
            theirs: "# P\n\n## B\n\nb1\n\nb2\n\nb3\n\n## A\n\na1\n",
            text: "# P\n\n## B\n\nb1\n\nb2\n\nb3\n\n## A\n\na1\n\nN\n",
            choices: &[],
        },
        Case {
            name: "added by the agent to a section the user moved",
            base: "# P\n\n## A\n\na1\n\n## B\n\nb1\n\nb2\n\nb3\n",
            ours: "# P\n\n## B\n\nb1\n\nb2\n\nb3\n\n## A\n\na1\n",
            theirs: "# P\n\n## A\n\na1\n\nN\n\n## B\n\nb1\n\nb2\n\nb3\n",
            text: "# P\n\n## B\n\nb1\n\nb2\n\nb3\n\n## A\n\na1\n\nN\n",
            choices: &[],
        },
        Case {
            name: "added by the user to a section the agent deleted",
            base: "# A\n\nOne.\n\n# B\n\nTwo.\n",
            ours: "# A\n\nOne.\n\n# B\n\nTwo.\n\nMine.\n",
            theirs: "# A\n\nOne.\n",
            text: "# A\n\nOne.\n\n# B\n\nMine.\n",
            choices: &[("# B", "-")],
        },
        Case {
            name: "nearly the same added by both at the same place",
            base: "- buy bread\n",
            ours: "- buy bread\n- ask bob about the budget\n",
            theirs: "- buy bread\n- Ask Bob about the budget first.\n",
            text: "- buy bread\n- ask bob about the budget\n",
            choices: &[(
                "- ask bob about the budget",
                "- Ask Bob about the budget first.",
            )],
        },
        Case {
            name: "moved by the user to another section, changed by the agent",
            base: "# A\n\nAlpha is one.\n\nEnd.\n\n# B\n\nTwo.\n",
            ours: "# A\n\nEnd.\n\n# B\n\nTwo.\n\nAlpha is one.\n",
            theirs: "# A\n\nAlpha is one, its.\n\nEnd.\n\n# B\n\nTwo.\n",
            text: "# A\n\nEnd.\n\n# B\n\nTwo.\n\nAlpha is one.\n",
            choices: &[("Alpha is one.", "Alpha is one, its.")],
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
                Changed::Removed("Old.".into()),
                Changed::Added("New one.".into()),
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

    /// What one of the two does in an exchange.
    enum Step {
        /// The agent hands a whole text.
        Hands(&'static str),
        /// The agent makes this of what the document says, whose words it quoted.
        Quotes(&'static str),
        /// The user makes this of what the document says.
        Corrects(&'static str),
        /// The user makes this of that, which it no longer says.
        CorrectsFrom(&'static str, &'static str),
        Takes(u64),
        Keeps(u64),
    }
    use Step::*;

    /// An exchange from the agent's first text: what the document says at its end, and each
    /// passage left to choose, its number, the user's words, the others and whose they are.
    struct Exchange {
        name: &'static str,
        first: &'static str,
        steps: &'static [Step],
        text: &'static str,
        choices: &'static [(u64, &'static str, &'static str, By)],
    }

    const EXCHANGES: &[Exchange] = &[
        Exchange {
            name: "of two passages the user deleted, each changed in its turn, both are shown",
            first: "One is here.\n\nTwo is here.\n\nEnd.\n",
            steps: &[
                Corrects("End.\n"),
                Hands("One is there.\n\nTwo is here.\n\nEnd.\n"),
                Hands("One is there.\n\nTwo is there.\n\nEnd.\n"),
            ],
            text: "End.\n",
            choices: &[
                (1, "-", "One is there.", By::Agent),
                (2, "-", "Two is there.", By::Agent),
            ],
        },
        Exchange {
            name: "a deleted passage changed twice is shown as it is last",
            first: "One is here.\n\nEnd.\n",
            steps: &[
                Corrects("End.\n"),
                Hands("One is there.\n\nEnd.\n"),
                Hands("One is everywhere.\n\nEnd.\n"),
            ],
            text: "End.\n",
            choices: &[(2, "-", "One is everywhere.", By::Agent)],
        },
        Exchange {
            name: "a number is never given to another passage",
            first: "One is here.\n\nTwo is here.\n",
            steps: &[
                Corrects("One is mine.\n\nTwo is here.\n"),
                Hands("One is its.\n\nTwo is here.\n"),
                Keeps(1),
                Corrects("One is mine.\n\nTwo is mine.\n"),
                Hands("One is its.\n\nTwo is its.\n"),
            ],
            text: "One is mine.\n\nTwo is mine.\n",
            choices: &[(2, "Two is mine.", "Two is its.", By::Agent)],
        },
        Exchange {
            name: "the agent rewrites what the user corrected, quoted, and nothing else of theirs",
            first: "One is here.\n\nTwo is here.\n",
            steps: &[
                Corrects("One is mine.\n\nTwo is mine.\n"),
                Quotes("One is as you asked.\n\nTwo is mine.\n"),
                Hands("One is as you asked.\n\nTwo is here.\n\nThree.\n"),
            ],
            text: "One is as you asked.\n\nTwo is mine.\n\nThree.\n",
            choices: &[],
        },
        Exchange {
            name: "the agent removes the line the user added",
            first: "- one\n- two\n",
            steps: &[
                Corrects("- one\n- two\n- three\n"),
                Quotes("- one\n- two\n"),
                Hands("- one\n- two more\n"),
            ],
            text: "- one\n- two more\n",
            choices: &[],
        },
        Exchange {
            name: "the agent puts back what it had",
            first: "One is here.\n\nTwo is here.\n",
            steps: &[
                Corrects("One is mine.\n\nTwo is here.\n"),
                Quotes("One is here.\n\nTwo is here.\n"),
                Hands("One is there.\n\nTwo is here.\n"),
            ],
            text: "One is there.\n\nTwo is here.\n",
            choices: &[],
        },
        Exchange {
            name: "what the agent rewrites is no longer to choose, the rest is",
            first: "One is here.\n\nTwo is here.\n",
            steps: &[
                Corrects("One is mine.\n\nTwo is mine.\n"),
                Hands("One is its.\n\nTwo is its.\n"),
                Quotes("One is ours.\n\nTwo is mine.\n"),
            ],
            text: "One is ours.\n\nTwo is mine.\n",
            choices: &[(2, "Two is mine.", "Two is its.", By::Agent)],
        },
        Exchange {
            name: "taken where the user split it, both halves go",
            first: "The build is red and the tests are slow.\n\nAfter.\n",
            steps: &[
                Corrects("The build is red.\n\nThe tests are slow.\n\nAfter.\n"),
                Hands("The build is green and the tests are slow.\n\nAfter.\n"),
                Takes(1),
            ],
            text: "The build is green and the tests are slow.\n\nAfter.\n",
            choices: &[],
        },
        Exchange {
            name: "added to a deleted section, taken one by one, they come back in order",
            first: "# A\n\nOne.\n\n# B\n\nTwo.\n",
            steps: &[
                Corrects("# A\n\nOne.\n"),
                Hands("# A\n\nOne.\n\n# B\n\nTwo.\n\nThree.\n\nFour.\n\nFive.\n"),
                Takes(2),
                Takes(1),
                Takes(3),
            ],
            text: "# A\n\nOne.\n\nThree.\n\nFour.\n\nFive.\n",
            choices: &[],
        },
        Exchange {
            name: "handed again, the same words under each title stay",
            first: "# Risks\n\nTo write.\n\n# Costs\n\nTo write.\n",
            steps: &[
                Corrects("# Risks\n\nNone.\n\n# Costs\n\nTo write.\n"),
                Hands("# Risks\n\nTo write.\n\n# Costs\n\nNone.\n"),
                Hands("# Risks\n\nTo write.\n\n# Costs\n\nNone.\n\nDone.\n"),
            ],
            text: "# Risks\n\nNone.\n\n# Costs\n\nNone.\n\nDone.\n",
            choices: &[],
        },
        Exchange {
            name: "from another client of the user's, the other words are theirs",
            first: "One is here.\n\nTwo is here.\n",
            steps: &[
                Corrects("One is mine.\n\nTwo is here.\n"),
                CorrectsFrom(
                    "One is here.\n\nTwo is here.\n",
                    "One is mine too.\n\nTwo is here.\n",
                ),
            ],
            text: "One is mine too.\n\nTwo is here.\n",
            choices: &[(1, "One is mine too.", "One is mine.", By::User)],
        },
        Exchange {
            name: "from a text the agent changed meanwhile, the other words are the agent's",
            first: "One is here.\n\nTwo is here.\n",
            steps: &[
                Hands("One is there.\n\nTwo is here.\n"),
                CorrectsFrom(
                    "One is here.\n\nTwo is here.\n",
                    "One is mine.\n\nTwo is here.\n",
                ),
            ],
            text: "One is mine.\n\nTwo is here.\n",
            choices: &[(1, "One is mine.", "One is there.", By::Agent)],
        },
    ];

    #[test]
    fn what_each_exchange_makes() {
        let mut wrong = Vec::new();
        for exchange in EXCHANGES {
            let mut both = Both {
                handed: exchange.first.to_owned(),
                text: exchange.first.to_owned(),
                choices: Vec::new(),
                numbered: 0,
            };
            for step in exchange.steps {
                both = match step {
                    Hands(text) => both.handed(text),
                    Quotes(text) => both.quoted(text),
                    Corrects(text) => both.corrected(&both.text, text),
                    CorrectsFrom(from, text) => both.corrected(from, text),
                    Takes(id) => both.took(*id).expect("the choice is there"),
                    Keeps(id) => {
                        let mut kept = both.clone();
                        kept.choices.retain(|choice| choice.id != *id);
                        kept
                    }
                };
            }
            let left: Vec<(u64, String, String, By)> = both
                .choices
                .iter()
                .zip(said(&both.choices))
                .map(|(choice, (mine, other))| (choice.id, mine, other, choice.by))
                .collect();
            let choices: Vec<(u64, String, String, By)> = exchange
                .choices
                .iter()
                .map(|(id, mine, other, by)| (*id, (*mine).into(), (*other).into(), *by))
                .collect();
            if both.text != exchange.text || left != choices {
                wrong.push(format!("{}: {both:#?}", exchange.name));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    /// What `who` may do to a text, one thing each: change, delete or move a passage, or add one.
    fn done(text: &[String], who: &str) -> Vec<Vec<String>> {
        let mut all = Vec::new();
        for i in 1..text.len() {
            let mut changed = text.to_vec();
            changed[i] = format!("{} as {who} says.", changed[i].trim_end_matches('.'));
            all.push(changed);
            let mut deleted = text.to_vec();
            let gone = deleted.remove(i);
            all.push(deleted.clone());
            deleted.push(gone);
            all.push(deleted);
            let mut more = text.to_vec();
            more.insert(i, format!("Something {who} thought of."));
            all.push(more);
        }
        all
    }

    /// Whatever each does, from the same text or the agent from the user's: no passage comes out
    /// twice, in the text or beside it, and none that one of them wrote is lost.
    #[test]
    fn no_passage_of_either_comes_out_twice() {
        let base: Vec<String> = ["# Plan", "Alpha is one.", "Beta is two.", "Gamma is three."]
            .map(str::to_owned)
            .to_vec();
        let whole = |text: &[String]| format!("{}\n", text.join("\n\n"));
        let keys = |text: &str| -> Vec<String> {
            split(text).into_iter().map(|passage| passage.key).collect()
        };
        let mut users = done(&base, "the user");
        for once in users.clone() {
            users.extend(done(&once, "their second thought"));
        }
        let mut wrong = Vec::new();
        for ours in &users {
            let mut agents = done(&base, "the agent");
            agents.extend(done(ours, "the agent"));
            for theirs in &agents {
                let first = Both {
                    handed: whole(&base),
                    text: whole(&base),
                    choices: Vec::new(),
                    numbered: 0,
                };
                let corrected = first.corrected(&first.text, &whole(ours));
                let both = corrected.handed(&whole(theirs));
                let mut out = keys(&both.text);
                for choice in &both.choices {
                    if let Some(other) = &choice.other {
                        out.extend(keys(other));
                    }
                }
                let twice = (0..out.len()).any(|i| out[i + 1..].contains(&out[i]));
                let lost = ours
                    .iter()
                    .chain(theirs)
                    .filter(|passage| !base.contains(passage))
                    .any(|passage| !out.contains(&key(Kind::Paragraph, passage)));
                let unplaced = both.choices.iter().any(|choice| {
                    choice.mine.is_some() && place(&split(&both.text), choice).is_none()
                });
                // Handed again, it changes nothing.
                let again = both.handed(&whole(theirs));
                let taken = both.choices.iter().any(|choice| {
                    let took = keys(&both.took(choice.id).expect("it can be taken").text);
                    (0..took.len()).any(|i| took[i + 1..].contains(&took[i]))
                });
                if twice || lost || unplaced || again != both || taken {
                    wrong.push(format!(
                        "twice {twice} lost {lost} unplaced {unplaced} again {} taken {taken}\n\
                         user: {ours:?}\nagent: {theirs:?}\n{both:#?}",
                        again != both
                    ));
                }
            }
        }
        assert!(
            wrong.is_empty(),
            "{} wrong:\n{}",
            wrong.len(),
            wrong[..wrong.len().min(6)].join("\n\n")
        );
    }

    /// What `who` may do to a text of sections, one thing each, with words the other may write
    /// too: the same short answers, the same titles.
    fn done_with_the_same_words(text: &[&str], who: &str) -> Vec<Vec<String>> {
        let own: Vec<String> = text.iter().map(|passage| (*passage).to_owned()).collect();
        let titles: Vec<usize> = (1..own.len())
            .filter(|i| own[*i].starts_with('#'))
            .collect();
        let mut all = Vec::new();
        for i in 1..own.len() {
            for added in [
                vec!["None.".to_owned()],
                vec!["Done.".to_owned()],
                vec![format!("Something {who} thought of.")],
                vec!["### Tests".to_owned(), format!("Frames for {who}.")],
            ] {
                let mut more = own.clone();
                more.splice(i + 1..i + 1, added);
                all.push(more);
            }
            if titles.contains(&i) {
                continue;
            }
            for changed in ["None.", "TBD", &format!("{} as {who} says.", own[i])] {
                let mut other = own.clone();
                other[i] = changed.to_owned();
                all.push(other);
            }
            let mut without = own.clone();
            let gone = without.remove(i);
            all.push(without.clone());
            without.push(gone);
            all.push(without);
        }
        for (at, start) in titles.iter().enumerate() {
            let end = titles.get(at + 1).copied().unwrap_or(own.len());
            let mut without = own.clone();
            let section: Vec<String> = without.drain(*start..end).collect();
            all.push(without.clone());
            without.extend(section);
            all.push(without);
        }
        all
    }

    /// Each passage of `text` that is no title, after the titles it is under.
    fn titled(text: &str) -> Vec<(String, String)> {
        let mut over: Vec<(usize, String)> = Vec::new();
        let mut found = Vec::new();
        for passage in split(text) {
            if passage.kind == Kind::Heading {
                over.retain(|(depth, _)| *depth < passage.depth);
                over.push((passage.depth, passage.key));
            } else {
                let under: Vec<&str> = over.iter().map(|(_, title)| title.as_str()).collect();
                found.push((under.join(" > "), passage.key));
            }
        }
        found
    }

    /// Whatever each writes, with the same words or not: each passage of the result is under the
    /// titles it had in the text of one of them, no more often than they wrote it there, and what
    /// each wrote is under the titles it wrote it under, or left to choose.
    #[test]
    fn each_passage_is_under_the_title_it_was_written_under() {
        let base = [
            "# Plan",
            "## Risks",
            "Alpha is one here",
            "None.",
            "## Costs",
            "To write.",
            "Beta is two here",
            "## Time",
            "None.",
        ];
        let whole = |text: &[String]| format!("{}\n", text.join("\n\n"));
        let first = whole(&base.map(str::to_owned));
        let was = titled(&first);
        let mut wrong = Vec::new();
        for ours in done_with_the_same_words(&base, "the user") {
            let mut agents = done_with_the_same_words(&base, "the agent");
            let theirs: Vec<&str> = ours.iter().map(String::as_str).collect();
            agents.extend(done_with_the_same_words(&theirs, "the agent"));
            let ours = whole(&ours);
            for theirs in agents {
                let theirs = whole(&theirs);
                let start = Both {
                    handed: first.clone(),
                    text: first.clone(),
                    choices: Vec::new(),
                    numbered: 0,
                };
                let both = start.corrected(&first, &ours).handed(&theirs);
                let (mine, other, out) = (titled(&ours), titled(&theirs), titled(&both.text));
                let count = |list: &[(String, String)], one: &(String, String)| {
                    list.iter().filter(|passage| *passage == one).count()
                };
                let misplaced = out
                    .iter()
                    .any(|one| count(&out, one) > count(&mine, one).max(count(&other, one)));
                let left = |one: &(String, String)| {
                    both.choices.iter().any(|choice| {
                        choice
                            .other
                            .as_deref()
                            .is_some_and(|other| split(other).iter().any(|p| p.key == one.1))
                    })
                };
                let wrote = |list: &[(String, String)], one: &(String, String)| {
                    count(list, one) > count(&was, one)
                };
                let lost = mine
                    .iter()
                    .any(|one| wrote(&mine, one) && count(&out, one) < 1)
                    || other
                        .iter()
                        .any(|one| wrote(&other, one) && count(&out, one) < 1 && !left(one));
                let again = both.handed(&theirs) != both;
                if misplaced || lost || again {
                    wrong.push(format!(
                        "misplaced {misplaced} lost {lost} again {again}\nuser: {ours:?}\n\
                         agent: {theirs:?}\n{both:#?}"
                    ));
                }
            }
        }
        assert!(
            wrong.is_empty(),
            "{} wrong:\n{}",
            wrong.len(),
            wrong[..wrong.len().min(8)].join("\n\n")
        );
    }
}

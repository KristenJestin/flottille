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

/// How many pairs of rewritten passages are all weighed by their words; past it, only those near
/// each other in their order are.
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
    /// The titles it is under in the text that has the other words, one a line.
    #[serde(default)]
    pub under: String,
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

/// What a passage is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Paragraph,
    Heading,
    Item,
    /// The head of a table, with the line under it.
    Head,
    Row,
    Code,
    Other,
}

#[derive(Clone, Debug)]
struct Passage {
    kind: Kind,
    /// How deep it is: a title's level, the indentation of anything else.
    depth: usize,
    /// The level a title is written at, when it is read at another (`levelled`); 0 for the rest.
    level: usize,
    /// Its text, without the blank after it.
    body: String,
    /// The blank between it and the next.
    gap: String,
    /// What makes it the same passage: its words, however they are wrapped, aligned or numbered.
    key: String,
}

impl Passage {
    /// What one changes who writes it again: its words, and a title's level.
    fn wording(&self) -> (&str, usize) {
        (&self.key, self.level)
    }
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

/// A passage of a text, as it is read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Said {
    pub kind: Kind,
    /// A title's level, the indentation of anything else.
    pub depth: usize,
    pub text: String,
}

/// The passages of `text`, in order: what `Placed::at` counts.
pub fn passages(text: &str) -> Vec<Said> {
    split(&normal(text))
        .into_iter()
        .map(|passage| Said {
            kind: passage.kind,
            depth: passage.depth,
            text: passage.body,
        })
        .collect()
}

/// Where each of the [`passages`] of `text`, as it is kept, starts in it.
pub fn places(text: &str) -> Vec<usize> {
    let mut at = 0;
    split(text)
        .into_iter()
        .map(|passage| {
            let start = at;
            at += passage.body.len() + passage.gap.len();
            start
        })
        .collect()
}

/// Where each passage of `text` starts: always at the start of a line.
fn starts(text: &str) -> BTreeMap<usize, (Kind, usize)> {
    fn walk(node: &Node, text: &str, starts: &mut BTreeMap<usize, (Kind, usize)>) {
        let kind = match node {
            Node::Root(_) | Node::List(_) | Node::Blockquote(_) => None,
            // Its first row starts where it does.
            Node::Table(_) => Some(Kind::Head),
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
                level: if *kind == Kind::Heading { *depth } else { 0 },
                body: body.to_owned(),
                gap: whole[body.len()..].to_owned(),
                key: key(*kind, body),
            }
        })
        .collect()
}

/// `list` with each title that `like` has at another level read at that one: it is the same title
/// when its words are and most of what is under it, and holds what it held.
fn levelled(mut list: Vec<Passage>, like: &[Passage]) -> Vec<Passage> {
    let titles = |list: &[Passage]| -> Vec<usize> {
        let title = |k: &usize| list[*k].kind == Kind::Heading;
        (0..list.len()).filter(title).collect()
    };
    fn name(title: &Passage) -> &str {
        title.key.trim_start_matches('#')
    }
    // Up to the next title.
    let section = |list: &[Passage], k: usize| {
        let under = list[k + 1..].iter().take_while(|p| p.kind != Kind::Heading);
        let mut all: Vec<String> = words(&list[k]);
        all.extend(under.flat_map(words));
        all.sort_unstable();
        all
    };
    let mut left = titles(like);
    let mut others = titles(&list);
    // Those that did not change first, whatever is under them.
    for unchanged in [true, false] {
        others.retain(|k| {
            let now = &list[*k];
            let found = left.iter().position(|i| {
                let was = &like[*i];
                name(was) == name(now)
                    && match unchanged {
                        true => was.key == now.key || was.level == now.level,
                        false => {
                            let (was, now) = (section(like, *i), section(&list, *k));
                            shared(&was, &now) * 2 >= was.len() + now.len()
                        }
                    }
            });
            if let Some(at) = found {
                let was = &like[left.remove(at)];
                list[*k].depth = was.depth;
                list[*k].key.clone_from(&was.key);
            }
            found.is_none()
        });
    }
    list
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
    if kind == Kind::Head {
        while key.contains("----") {
            key = key.replace("----", "---");
        }
    }
    key
}

/// The passages of a text and what holds each: the titles over it, the items it is under, the head
/// of its table.
struct Tree<'a> {
    list: &'a [Passage],
    /// What holds each passage directly; the length of the list for one that nothing holds.
    parent: Vec<usize>,
    /// What each holds, in order; last, what nothing holds.
    children: Vec<Vec<usize>>,
}

impl<'a> Tree<'a> {
    fn of(list: &'a [Passage]) -> Tree<'a> {
        let root = list.len();
        let (mut titles, mut items): (Vec<usize>, Vec<usize>) = (Vec::new(), Vec::new());
        let mut table = None;
        let mut parent = Vec::with_capacity(root);
        for (k, passage) in list.iter().enumerate() {
            let shallower = |i: &usize| list[*i].depth < passage.depth;
            let over = match passage.kind {
                Kind::Heading => {
                    titles.truncate(titles.iter().take_while(|i| shallower(i)).count());
                    items.clear();
                    let over = titles.last().copied();
                    titles.push(k);
                    over
                }
                Kind::Row => table,
                kind => {
                    items.truncate(items.iter().take_while(|i| shallower(i)).count());
                    let over = items.last().or(titles.last()).copied();
                    if kind == Kind::Item {
                        items.push(k);
                    }
                    over
                }
            };
            if passage.kind != Kind::Row {
                table = (passage.kind == Kind::Head).then_some(k);
            }
            parent.push(over.unwrap_or(root));
        }
        let mut children = vec![Vec::new(); root + 1];
        for (k, over) in parent.iter().enumerate() {
            children[*over].push(k);
        }
        Tree {
            list,
            parent,
            children,
        }
    }

    fn root(&self) -> usize {
        self.list.len()
    }

    fn title(&self, k: usize) -> bool {
        self.list[k].kind == Kind::Heading
    }

    /// The titles over the passage `k`, one a line.
    fn under(&self, k: usize) -> String {
        let mut titles = Vec::new();
        let mut at = self.parent[k];
        while at != self.root() {
            if self.title(at) {
                titles.push(self.list[at].key.as_str());
            }
            at = self.parent[at];
        }
        titles.reverse();
        titles.join("\n")
    }

    /// The titles over the passage `k` in its text as it is written, one a line.
    fn under_as_written(&self, k: usize) -> String {
        let mut titles = Vec::new();
        let mut level = match self.title(k) {
            true => self.list[k].level,
            false => usize::MAX,
        };
        for title in self.list[..k].iter().rev() {
            if title.kind == Kind::Heading && title.level < level {
                level = title.level;
                titles.push(key(title.kind, &title.body));
            }
        }
        titles.reverse();
        titles.join("\n")
    }

    /// All that a passage holds, at any depth.
    fn holds(&self, k: usize) -> Vec<usize> {
        let mut found = Vec::new();
        let mut rest: Vec<usize> = self.children[k].iter().rev().copied().collect();
        while let Some(k) = rest.pop() {
            found.push(k);
            rest.extend(self.children[k].iter().rev());
        }
        found
    }

    /// The words of a passage and of all it holds, sorted.
    fn all_words(&self, k: usize) -> Vec<String> {
        let mut found = words(&self.list[k]);
        for k in self.holds(k) {
            found.extend(words(&self.list[k]));
        }
        found.sort_unstable();
        found
    }
}

/// The fewest words that are the same passage under another title: fewer ("None.", "To write.")
/// are written anywhere.
const TELLING: usize = 3;

/// One text against the one it was written from: which passage of each is the same.
struct Match {
    /// For each passage of the former text, what it is in this one; none: it is gone.
    to: Vec<Option<usize>>,
    /// The reverse.
    of: Vec<Option<usize>>,
    /// Whether each passage of the former text has the same words here, at the same level for a
    /// title.
    same: Vec<bool>,
    /// Those of the former text that have the same words at another place.
    moved: BTreeSet<usize>,
    /// What each passage of this text is with: several when it is one of the former text that was
    /// split.
    run: Vec<Range<usize>>,
    /// Those that are only the rest of a split one, and its main part.
    rest: BTreeMap<usize, usize>,
}

/// What the user wrote, for the match of the agent's text: the words it took from them are theirs.
struct Written<'a> {
    ours: &'a Tree<'a>,
    mine: &'a Match,
    /// The agent's passages that are ones the user added, by the agent's.
    adopted: BTreeMap<usize, usize>,
}

struct Matching<'a> {
    from: &'a Tree<'a>,
    into: &'a Tree<'a>,
    found: Match,
    written: Option<Written<'a>>,
}

/// `into` against `from`, title by title: a passage is the same one under the same title first,
/// and elsewhere only when its words tell it.
fn matched(from: &Tree, into: &Tree) -> Match {
    let mut matching = Matching::new(from, into, None);
    matching.all();
    matching.found
}

impl<'a> Matching<'a> {
    fn new(from: &'a Tree<'a>, into: &'a Tree<'a>, written: Option<Written<'a>>) -> Matching<'a> {
        Matching {
            from,
            into,
            found: Match {
                to: vec![None; from.list.len()],
                of: vec![None; into.list.len()],
                same: vec![false; from.list.len()],
                moved: BTreeSet::new(),
                run: (0..into.list.len()).map(|j| j..j + 1).collect(),
                rest: BTreeMap::new(),
            },
            written,
        }
    }

    fn link(&mut self, i: usize, j: usize) {
        self.found.to[i] = Some(j);
        self.found.of[j] = Some(i);
        self.found.same[i] = self.from.list[i].wording() == self.into.list[j].wording();
    }

    /// Whether nothing is known of the passage `j` of the new text yet.
    fn free(&self, j: usize) -> bool {
        self.found.of[j].is_none()
            && !self.found.rest.contains_key(&j)
            && !self
                .written
                .as_ref()
                .is_some_and(|written| written.adopted.contains_key(&j))
    }

    fn all(&mut self) {
        self.held(self.from.root(), self.into.root());
        // What was moved to another title: a section with what it holds, then a passage alone.
        for titles in [true, false] {
            if !titles {
                self.titles_alone();
            }
            for i in 0..self.from.list.len() {
                if self.found.to[i].is_some() || self.from.title(i) != titles {
                    continue;
                }
                let key = &self.from.list[i].key;
                let same = |j: &usize| self.free(*j) && self.into.list[*j].key == *key;
                let mut all = (0..self.into.list.len()).filter(|j| self.free(*j));
                let found = match self.from.list[i].kind {
                    Kind::Heading => all.find(|j| same(j) && self.same_under(i, *j)),
                    // A table is known by its rows, whatever its columns are called.
                    Kind::Head => all.find(|j| {
                        self.into.list[*j].kind == Kind::Head
                            && self.from.all_words(i).len() >= TELLING
                            && self.same_under(i, *j)
                    }),
                    _ if words(&self.from.list[i]).len() < TELLING => None,
                    _ => all.find(same),
                };
                if let Some(j) = found {
                    self.link(i, j);
                    self.found.moved.insert(i);
                    self.held(i, j);
                }
            }
        }
        self.adopt_elsewhere();
    }

    /// Whether most of what the passage `i` of the former text is and holds is in `j` of the new.
    fn same_under(&self, i: usize, j: usize) -> bool {
        let (all, there) = (self.from.all_words(i), self.into.all_words(j));
        shared(&all, &there) * 2 >= all.len() + there.len()
    }

    /// A title taken out alone leaves what it held to the one before: the same passages, all of
    /// them, whatever their length.
    fn titles_alone(&mut self) {
        let (from, into) = (self.from, self.into);
        for i in 0..from.list.len() {
            if self.found.to[i].is_some() || !from.title(i) || from.children[i].is_empty() {
                continue;
            }
            // The user deleted it with what it held: what the agent has since is no part of it.
            let deleted = self.written.as_ref().is_some_and(|written| {
                let mine = written.mine;
                mine.to[i].is_none() && from.children[i].iter().all(|k| mine.to[*k].is_none())
            });
            if deleted {
                continue;
            }
            let before = (0..i).rev().find_map(|k| self.found.to[k]);
            let holder = match before {
                Some(j) if into.title(j) => j,
                Some(mut j) => {
                    while j != into.root() && !into.title(j) {
                        j = into.parent[j];
                    }
                    j
                }
                None => into.root(),
            };
            let held: Vec<usize> = from.children[i]
                .iter()
                .copied()
                .filter(|k| self.found.to[*k].is_none())
                .collect();
            let there: Vec<usize> = into.children[holder]
                .iter()
                .copied()
                .filter(|j| self.free(*j))
                .collect();
            if let Some(pairs) = self.all_there(from, &held, &there) {
                self.stood(pairs.iter().map(|(i, j)| (Some(*i), None, *j)).collect());
                for (i, j) in pairs {
                    self.held(i, j);
                }
            }
        }
    }

    /// Each of the passages `list` of `tree` with one of `there` that says the same, in order; none
    /// when one is missing.
    fn all_there(
        &self,
        tree: &Tree,
        list: &[usize],
        there: &[usize],
    ) -> Option<Vec<(usize, usize)>> {
        let mut left: Vec<usize> = there.to_vec();
        let pairs = list
            .iter()
            .map(|k| {
                let passage = &tree.list[*k];
                let at = left.iter().position(|j| {
                    let other = &self.into.list[*j];
                    let table = passage.kind == Kind::Head && other.kind == Kind::Head;
                    other.key == passage.key
                        || (table && {
                            let (rows, here) = (tree.all_words(*k), self.into.all_words(*j));
                            shared(&rows, &here) * 2 >= rows.len() + here.len()
                        })
                })?;
                Some((*k, left.remove(at)))
            })
            .collect::<Option<Vec<_>>>()?;
        (!pairs.is_empty()).then_some(pairs)
    }

    /// Keeps passages that stand where they did, but for a title over them: of the former text, of
    /// the user's, and where each is in the new one.
    fn stood(&mut self, all: Vec<(Option<usize>, Option<usize>, usize)>) {
        for (i, w, j) in all {
            match (i, w) {
                (Some(i), _) => self.link(i, j),
                (None, Some(w)) => self.adopted(w, j),
                (None, None) => {}
            }
        }
    }

    /// Titles new to the text over what stood there before: those passages, all of them, are the
    /// same whatever their length. For the agent's text, as the user has them first: it may have
    /// read theirs.
    fn titled(&mut self, a: &[usize], q: usize, there: Option<usize>) {
        let into = self.into;
        let siblings = &into.children[q];
        let new = |of: &Self, j: usize| into.title(j) && of.free(j);
        let mut at = 0;
        while at < siblings.len() {
            if !new(self, siblings[at]) {
                at += 1;
                continue;
            }
            let start = at;
            while at < siblings.len() && new(self, siblings[at]) {
                at += 1;
            }
            // What the new titles hold, and what is known beside them.
            let mut under = Vec::new();
            let mut rest: Vec<usize> = siblings[start..at].iter().rev().copied().collect();
            while let Some(j) = rest.pop() {
                match into.title(j) {
                    true => rest.extend(into.children[j].iter().rev()),
                    false if self.free(j) => under.push(j),
                    false => {}
                }
            }
            let known = |j: &&usize| !self.free(**j);
            let before = siblings[..start].iter().rev().find(known).copied();
            let after = siblings[at..].iter().find(known).copied();
            // The passages of `list` between the two, each not known yet.
            let between = |list: &[usize], is: &dyn Fn(usize) -> Option<usize>| -> Vec<usize> {
                let place =
                    |j: Option<usize>| j.and_then(|j| list.iter().position(|k| is(*k) == Some(j)));
                let from = place(before).map_or(0, |at| at + 1);
                let to = place(after).unwrap_or(list.len()).max(from);
                list[from..to]
                    .iter()
                    .copied()
                    .filter(|k| is(*k).is_none())
                    .collect()
            };
            let mut stood = None;
            if let (Some(written), Some(there)) = (&self.written, there) {
                let (ours, mine) = (written.ours, written.mine);
                let is = |w: usize| match mine.of[w] {
                    Some(i) => self.found.to[i],
                    None => written
                        .adopted
                        .iter()
                        .find(|(_, known)| **known == w)
                        .map(|(t, _)| *t),
                };
                let mut list = between(&ours.children[there], &is);
                list.retain(|w| !ours.title(*w) && !mine.rest.contains_key(w));
                stood = self.all_there(ours, &list, &under).map(|pairs| {
                    let all = pairs.into_iter();
                    all.map(|(w, j)| (mine.of[w], Some(w), j))
                        .collect::<Vec<_>>()
                });
            }
            if stood.is_none() {
                let mut list = between(a, &|i| self.found.to[i]);
                list.retain(|i| !self.from.title(*i));
                stood = self
                    .all_there(self.from, &list, &under)
                    .map(|pairs| pairs.into_iter().map(|(i, j)| (Some(i), None, j)).collect());
            }
            if let Some(stood) = stood {
                let linked: Vec<(usize, usize)> = stood
                    .iter()
                    .filter_map(|(i, _, j)| Some(((*i)?, *j)))
                    .collect();
                self.stood(stood);
                for (i, j) in linked {
                    self.held(i, j);
                }
            }
        }
    }

    /// Matches what `p` holds in the former text with what `q`, the same one, holds in the new.
    fn held(&mut self, p: usize, q: usize) {
        let there = self.written.as_ref().and_then(|written| {
            let root = p == self.from.root();
            if root {
                Some(written.ours.root())
            } else {
                written.mine.to[p]
            }
        });
        let from = self.from;
        self.lists(&from.children[p], q, there);
    }

    /// Matches the passages `a` of the former text with what `q` holds in the new. `there`: what
    /// holds the same in the user's text.
    fn lists(&mut self, a: &[usize], q: usize, there: Option<usize>) {
        let (from, into) = (self.from, self.into);
        let whole = a;
        // A title the user put first: the lines it is over are those under it, not others that say
        // the same.
        let known = |j: &usize| {
            let same =
                |i: &usize| self.found.to[*i].is_none() && from.list[*i].key == into.list[*j].key;
            into.title(*j) && !whole.iter().any(same)
        };
        let titles: Vec<usize> = into.children[q].iter().copied().filter(known).collect();
        self.adopt(there, &titles);
        let a: Vec<usize> = whole
            .iter()
            .copied()
            .filter(|i| self.found.to[*i].is_none())
            .collect();
        let b: Vec<usize> = into.children[q]
            .iter()
            .copied()
            .filter(|j| self.free(*j))
            .collect();
        let passages = |list: &[usize], of: &'a [Passage]| -> Vec<&'a Passage> {
            list.iter().map(|i| &of[*i]).collect()
        };
        let kept = common(&passages(&a, from.list), &passages(&b, into.list));
        for (x, y) in &kept {
            self.link(a[*x], b[*y]);
        }
        self.adopt(there, &b);
        let kept: Vec<(usize, usize)> = kept
            .into_iter()
            .filter(|(x, y)| self.found.to[a[*x]] == Some(b[*y]))
            .collect();
        // The same words at another place under the same title.
        for i in &a {
            if self.found.to[*i].is_none()
                && let Some(j) = b
                    .iter()
                    .find(|j| self.free(**j) && into.list[**j].key == from.list[*i].key)
            {
                self.link(*i, *j);
                self.found.moved.insert(*i);
            }
        }
        self.titled(whole, q, there);
        let (mut at, mut other) = (0, 0);
        for (x, y) in kept.into_iter().chain([(a.len(), b.len())]) {
            let former: Vec<usize> = a[at..x]
                .iter()
                .copied()
                .filter(|i| self.found.to[*i].is_none() && !self.is_elsewhere(*i))
                .collect();
            let new: Vec<usize> = b[other..y]
                .iter()
                .copied()
                .filter(|j| self.free(*j) && !self.is_the_users(*j) && !self.was_elsewhere(*j))
                .collect();
            // A title the user took out is written again only by its own words: what is over the
            // same lines since is another.
            let taken_out = |i: usize| {
                let mine = self.written.as_ref().map(|written| written.mine);
                from.title(i) && mine.is_some_and(|mine| mine.to[i].is_none())
            };
            for (i, j) in rewritten(from, &former, into, &new, &taken_out) {
                self.link(i, j);
            }
            (at, other) = (x + 1, y + 1);
        }
        for i in &a {
            if let Some(j) = self.found.to[*i] {
                if !self.found.same[*i] {
                    self.split(*i, j);
                }
                self.held(*i, j);
            }
        }
    }

    /// The passages beside `j` that hold the words of `i` it no longer does: the user or the agent
    /// split it.
    fn split(&mut self, i: usize, j: usize) {
        let (from, into) = (self.from, self.into);
        if from.title(i) || !into.children[j].is_empty() {
            return;
        }
        let mut left = without(words(&from.list[i]), &words(&into.list[j]));
        let mut half = |x: usize| {
            let passage = &into.list[x];
            let own = words(passage);
            // Three words of five, of `shared`'s two for each.
            let half = self.free(x)
                && into.parent[x] == into.parent[j]
                && into.children[x].is_empty()
                && (passage.kind == from.list[i].kind || passage.kind == Kind::Paragraph)
                && !own.is_empty()
                && shared(&own, &left) * 5 >= own.len() * 6;
            if half {
                left = without(std::mem::take(&mut left), &own);
            }
            half
        };
        let (mut start, mut end) = (j, j + 1);
        while end < into.list.len() && half(end) {
            end += 1;
        }
        while start > 0 && half(start - 1) {
            start -= 1;
        }
        for x in (start..end).filter(|x| *x != j) {
            self.found.rest.insert(x, j);
        }
        self.found.run[j] = start..end;
    }

    /// Those of `b`, what the agent has where the user has what `there` holds, that say what the
    /// user wrote there: theirs, never the agent's own, unless it still says what they wrote
    /// over.
    fn adopt(&mut self, there: Option<usize>, b: &[usize]) {
        let (Some(written), Some(there)) = (&self.written, there) else {
            return;
        };
        let (ours, mine) = (written.ours, written.mine);
        let place = |tree: &Tree, k: usize| {
            let beside = &tree.children[tree.parent[k]];
            let at = beside.iter().position(|other| *other == k).unwrap_or(0);
            (at, beside.len() - at)
        };
        let theirs = |w: usize, t: usize| {
            if written.adopted.values().any(|known| *known == w) {
                return false;
            }
            let Some(i) = mine.of[w] else {
                return !mine.rest.contains_key(&w);
            };
            if mine.same[i] || self.found.to[i].is_none() {
                return !mine.same[i];
            }
            // What they wrote over is still said: these words are the agent's own, unless they are
            // where the user has them, or tell that they are theirs and answer nothing else there.
            let (at, here) = (place(ours, w), place(self.into, t));
            let whole = || {
                let beside = &self.from.children[self.from.parent[i]];
                beside.iter().all(|i| self.found.to[*i].is_some())
            };
            at.0 == here.0 || at.1 == here.1 || (words(&ours.list[w]).len() >= TELLING && whole())
        };
        let mut pairs: Vec<(usize, usize, usize)> = Vec::new();
        let mut seen: BTreeSet<usize> = BTreeSet::new();
        for w in &ours.children[there] {
            let title = ours.title(*w);
            for t in b {
                let same = ours.list[*w].key == self.into.list[*t].key;
                if !same || !self.free(*t) || seen.contains(t) || !theirs(*w, *t) {
                    continue;
                }
                if !title {
                    seen.insert(*t);
                    pairs.push((0, *w, *t));
                    break;
                }
                // Of several titles that say the same, the one with the most of the same under.
                let alike = shared(&ours.all_words(*w), &self.into.all_words(*t));
                pairs.push((alike, *w, *t));
            }
        }
        pairs.sort_by_key(|(alike, ..)| std::cmp::Reverse(*alike));
        let mut taken: BTreeSet<usize> = BTreeSet::new();
        for (_, w, t) in pairs {
            if taken.contains(&w) || !self.free(t) {
                continue;
            }
            taken.insert(w);
            match mine.of[w] {
                Some(i) => {
                    // What it says again of those words is another passage.
                    if let Some(before) = self.found.to[i] {
                        self.found.of[before] = None;
                    }
                    self.link(i, t);
                }
                None => self.adopted(w, t),
            }
        }
    }

    /// Whether the passage `i` of the former text is, by its words, in the new one under another
    /// title: moved, never another one written again.
    fn is_elsewhere(&self, i: usize) -> bool {
        let key = &self.from.list[i].key;
        !self.from.title(i)
            && words(&self.from.list[i]).len() >= TELLING
            && (0..self.into.list.len()).any(|j| self.into.list[j].key == *key && self.free(j))
    }

    /// The reverse: whether the passage `j` of the new text was in the former one elsewhere; a
    /// title, with most of what it holds.
    fn was_elsewhere(&self, j: usize) -> bool {
        let key = &self.into.list[j].key;
        let title = self.into.title(j);
        (title || words(&self.into.list[j]).len() >= TELLING)
            && (0..self.from.list.len()).any(|i| {
                self.from.list[i].key == *key
                    && self.found.to[i].is_none()
                    && (!title || self.same_under(i, j))
            })
    }

    /// Whether the title `j` of the agent's is one the user added, with what they wrote under it.
    fn is_the_users(&self, j: usize) -> bool {
        let Some(written) = self.written.as_ref().filter(|_| self.into.title(j)) else {
            return false;
        };
        let (ours, mine) = (written.ours, written.mine);
        (0..ours.list.len()).any(|w| {
            mine.of[w].is_none() && ours.list[w].key == self.into.list[j].key && self.alike(w, j)
        })
    }

    /// Whether the user's `w` is the agent's `t`, said word for word: its own words when they tell
    /// it; for a title, most of what it holds, some of which tells it.
    fn alike(&self, w: usize, t: usize) -> bool {
        let Some(written) = &self.written else {
            return false;
        };
        let ours = written.ours;
        if !ours.title(w) {
            return words(&ours.list[w]).len() >= TELLING;
        }
        let held = ours.holds(w);
        let mut there = self.into.holds(t);
        let same: Vec<usize> = held
            .iter()
            .copied()
            .filter(|w| {
                let at = there
                    .iter()
                    .position(|t| self.into.list[*t].key == ours.list[*w].key);
                at.map(|at| there.remove(at)).is_some()
            })
            .collect();
        let telling = |w: &usize| words(&ours.list[*w]).len() >= TELLING;
        same.len() * 2 >= held.len() && (same.len() > 1 || same.iter().any(telling))
    }

    /// What the user wrote that the agent has under another title, and not where they wrote it: its
    /// words tell that the agent moved it. A short answer is the same under a title of the same
    /// words alone.
    fn adopt_elsewhere(&mut self) {
        let Some(written) = &self.written else {
            return;
        };
        let (ours, mine) = (written.ours, written.mine);
        for (i, to) in mine.to.iter().enumerate() {
            let Some(w) = to.filter(|_| !mine.same[i] && self.found.to[i].is_none()) else {
                continue;
            };
            let found = (0..self.into.list.len()).find(|t| {
                self.free(*t) && self.into.list[*t].key == ours.list[w].key && self.alike(w, *t)
            });
            if let Some(t) = found {
                self.link(i, t);
            }
        }
        for w in 0..ours.list.len() {
            let known = self
                .written
                .as_ref()
                .is_some_and(|written| written.adopted.values().any(|known| *known == w));
            if known || mine.of[w].is_some() || mine.rest.contains_key(&w) {
                continue;
            }
            let under = ours.under(w);
            let same = |t: &usize| self.free(*t) && self.into.list[*t].key == ours.list[w].key;
            let mut all = (0..self.into.list.len()).filter(same);
            let here = |t: &usize| !under.is_empty() && self.into.under(*t) == under;
            let found = all
                .clone()
                .find(|t| here(t) && (!ours.title(w) || self.alike(w, *t)))
                .or_else(|| all.find(|t| self.alike(w, *t)));
            if let Some(t) = found {
                self.adopted(w, t);
            }
        }
    }

    /// The agent's `t` is the user's `w`, a new one: and so what each holds that is the same.
    fn adopted(&mut self, w: usize, t: usize) {
        let Some(written) = &mut self.written else {
            return;
        };
        written.adopted.insert(t, w);
        // What stood there before the user put it under theirs is what the agent has under it.
        let (ours, mine) = (written.ours, written.mine);
        let was: Vec<usize> = ours.children[w]
            .iter()
            .filter_map(|w| mine.of[*w])
            .collect();
        self.lists(&was, t, Some(w));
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

/// The passages of the same words in both lists, in the same order: the longest such list.
fn common(from: &[&Passage], to: &[&Passage]) -> Vec<(usize, usize)> {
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

/// Which of the passages `to` of a text are those `from` of another written again, none of either
/// being the same: pairs of one kind, in order, the ones that share the most words. `alone`: one known
/// by its own words, not by what it holds.
fn rewritten(
    from: &Tree,
    old: &[usize],
    into: &Tree,
    new: &[usize],
    alone: &dyn Fn(usize) -> bool,
) -> Vec<(usize, usize)> {
    if old.is_empty() || new.is_empty() {
        return Vec::new();
    }
    // Two that share no word are not one written over the other; a title is known by what is under
    // it too, and a table by its rows, when most of that is the same.
    let alike = |one: &[String], other: &[String]| {
        (100 * shared(one, other)).div_ceil((one.len() + other.len()).max(1))
    };
    let read = |tree: &Tree, list: &[usize]| -> Vec<(Vec<String>, Vec<String>)> {
        list.iter()
            .map(|k| {
                let whole = match matches!(tree.list[*k].kind, Kind::Heading | Kind::Head) {
                    true => tree.all_words(*k),
                    false => Vec::new(),
                };
                (words(&tree.list[*k]), whole)
            })
            .collect()
    };
    let (former, now) = (read(from, old), read(into, new));
    // As far from its place as the bound allows, and as many as were added or taken out before it.
    let reach = MAX_WEIGHED / old.len().min(new.len());
    let less = old.len().saturating_sub(new.len()) + reach;
    let more = new.len().saturating_sub(old.len()) + reach;
    let near = |i: usize, j: usize| i <= j + less && j <= i + more;
    let weight = |i: usize, j: usize| {
        if !near(i, j) || from.list[old[i]].kind != into.list[new[j]].kind {
            return 0;
        }
        match alike(&former[i].1, &now[j].1) {
            whole if whole >= 50 && !alone(old[i]) => whole,
            _ => alike(&former[i].0, &now[j].0),
        }
    };
    let mut best = vec![vec![0usize; new.len() + 1]; old.len() + 1];
    let mut weights = vec![vec![0usize; new.len()]; old.len()];
    for i in (0..old.len()).rev() {
        for j in (0..new.len()).rev() {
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
    while i < old.len() && j < new.len() {
        if weights[i][j] > 0 && best[i][j] == weights[i][j] + best[i + 1][j + 1] {
            found.push((old[i], new[j]));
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

/// A passage of the text being made, or several that one was split in: whose words, and where they
/// were in each text, which says what goes between them and the next.
struct Put {
    text: String,
    first: Kind,
    last: Kind,
    length: usize,
    base: Option<usize>,
    ours: Option<Range<usize>>,
    theirs: Option<Range<usize>>,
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

/// Two added at the same place that say nearly the same: four words of five shared.
const NEARLY: usize = 80;

/// A passage of the text both make: what it is in each of the three.
#[derive(Clone, Copy, Debug, Default)]
struct Made {
    base: Option<usize>,
    ours: Option<usize>,
    theirs: Option<usize>,
}

/// Where a passage goes: in what holds it, in the order of its own text; or beside one that went
/// elsewhere, when what held them is no longer there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Home {
    In(usize),
    After(usize),
    Before(usize),
}

/// What of a passage is left to choose, before its place is known.
struct Left {
    node: usize,
    was: Option<usize>,
    mine: Option<String>,
    other: Option<String>,
    under: String,
}

/// The merge of three texts as trees: each passage is decided on its own, then goes in what holds
/// it, wherever that one went.
struct Merging<'a> {
    base: &'a Tree<'a>,
    ours: &'a Tree<'a>,
    theirs: &'a Tree<'a>,
    mine: Match,
    other: Match,
    nodes: Vec<Made>,
    /// The node of each passage of each text.
    of_base: Vec<usize>,
    of_ours: Vec<usize>,
    of_theirs: Vec<usize>,
    alive: Vec<bool>,
    home: Vec<Home>,
}

fn by_passage(base: &str, ours: &str, theirs: &str) -> Merged {
    let base = split(base);
    let ours = levelled(split(ours), &base);
    let theirs = levelled(levelled(split(theirs), &ours), &base);
    let (base, ours, theirs) = (Tree::of(&base), Tree::of(&ours), Tree::of(&theirs));
    let mine = matched(&base, &ours);
    let written = Written {
        ours: &ours,
        mine: &mine,
        adopted: BTreeMap::new(),
    };
    let mut matching = Matching::new(&base, &theirs, Some(written));
    matching.all();
    let adopted = matching
        .written
        .map(|written| written.adopted)
        .unwrap_or_default();
    let other = matching.found;
    let mut merging = Merging::new((&base, &ours, &theirs), mine, other, adopted);
    merging.settle();
    merging.made()
}

impl<'a> Merging<'a> {
    fn new(
        (base, ours, theirs): (&'a Tree<'a>, &'a Tree<'a>, &'a Tree<'a>),
        mine: Match,
        other: Match,
        adopted: BTreeMap<usize, usize>,
    ) -> Merging<'a> {
        let mut nodes: Vec<Made> = (0..base.list.len())
            .map(|b| Made {
                base: Some(b),
                ours: mine.to[b],
                theirs: other.to[b],
            })
            .collect();
        let mut of_ours = vec![usize::MAX; ours.list.len() + 1];
        let mut of_theirs = vec![usize::MAX; theirs.list.len() + 1];
        for (n, node) in nodes.iter().enumerate() {
            if let Some(o) = node.ours {
                of_ours[o] = n;
            }
            if let Some(t) = node.theirs {
                of_theirs[t] = n;
            }
        }
        for (o, at) in of_ours.iter_mut().enumerate().take(ours.list.len()) {
            if *at == usize::MAX && !mine.rest.contains_key(&o) {
                *at = nodes.len();
                nodes.push(Made {
                    ours: Some(o),
                    ..Made::default()
                });
            }
        }
        for (t, o) in &adopted {
            of_theirs[*t] = of_ours[*o];
            nodes[of_ours[*o]].theirs = Some(*t);
        }
        for (t, at) in of_theirs.iter_mut().enumerate().take(theirs.list.len()) {
            if *at == usize::MAX && !other.rest.contains_key(&t) {
                *at = nodes.len();
                nodes.push(Made {
                    theirs: Some(t),
                    ..Made::default()
                });
            }
        }
        for (rest, main) in &mine.rest {
            of_ours[*rest] = of_ours[*main];
        }
        for (rest, main) in &other.rest {
            of_theirs[*rest] = of_theirs[*main];
        }
        // What nothing holds is held by a node past them all.
        let root = nodes.len();
        of_ours[ours.list.len()] = root;
        of_theirs[theirs.list.len()] = root;
        let of_base = (0..base.list.len()).chain([root]).collect();
        let mut merging = Merging {
            base,
            ours,
            theirs,
            mine,
            other,
            alive: Vec::new(),
            home: vec![Home::In(root); nodes.len()],
            nodes,
            of_base,
            of_ours,
            of_theirs,
        };
        merging.nearly_the_same();
        merging
    }

    fn root(&self) -> usize {
        self.nodes.len()
    }

    /// Two each added at the same place that say nearly the same are one both wrote.
    fn nearly_the_same(&mut self) {
        let new = |node: &Made| node.base.is_none();
        let count = |of: fn(&Made) -> bool| self.nodes.iter().filter(|node| of(node)).count();
        let ours = count(|node| node.base.is_none() && node.ours.is_some());
        let theirs = count(|node| node.base.is_none() && node.ours.is_none());
        if ours * theirs > MAX_WEIGHED {
            return;
        }
        for n in 0..self.nodes.len() {
            let (None, None, Some(t)) =
                (self.nodes[n].base, self.nodes[n].ours, self.nodes[n].theirs)
            else {
                continue;
            };
            if self.theirs.title(t) || !self.theirs.children[t].is_empty() {
                continue;
            }
            let Some(holder) = self.holder_of_theirs(t) else {
                continue;
            };
            // The nearest before it that is not new: where it was added.
            let before = |list: &[usize], of: &[usize], at: usize| {
                list.iter()
                    .take_while(|k| **k != at)
                    .map(|k| of[*k])
                    .filter(|n| !new(&self.nodes[*n]))
                    .last()
            };
            let place = before(
                &self.theirs.children[self.theirs.parent[t]],
                &self.of_theirs,
                t,
            );
            let said = words(&self.theirs.list[t]);
            if said.is_empty() {
                continue;
            }
            let found = self.ours.children[holder].iter().copied().find(|o| {
                let node = &self.nodes[self.of_ours[*o]];
                let nearly = || {
                    let own = words(&self.ours.list[*o]);
                    100 * shared(&said, &own) >= NEARLY * (said.len() + own.len())
                };
                new(node)
                    && node.theirs.is_none()
                    && self.ours.children[*o].is_empty()
                    && self.ours.list[*o].kind == self.theirs.list[t].kind
                    && nearly()
                    && before(&self.ours.children[holder], &self.of_ours, *o) == place
            });
            if let Some(o) = found {
                let one = self.of_ours[o];
                self.nodes[one].theirs = Some(t);
                self.nodes[n].theirs = None;
                self.of_theirs[t] = one;
            }
        }
    }

    /// What holds, in the user's text, what holds the agent's passage `t` in its own.
    fn holder_of_theirs(&self, t: usize) -> Option<usize> {
        let node = self.of_theirs[self.theirs.parent[t]];
        match node == self.root() {
            true => Some(self.ours.root()),
            false => self.nodes[node].ours,
        }
    }

    /// Whether the user wrote the passage: added it, or changed its words.
    fn written(&self, node: &Made) -> bool {
        node.ours.is_some() && node.base.is_none_or(|b| !self.mine.same[b])
    }

    /// What may hold the node, the first that is there: where the user put it when they moved it,
    /// else where the agent has it, the user's words too. One left by a title they took out was not
    /// moved.
    fn holders(&self, node: &Made) -> Vec<usize> {
        let ours = node.ours.map(|o| self.of_ours[self.ours.parent[o]]);
        let theirs = node.theirs.map(|t| self.of_theirs[self.theirs.parent[t]]);
        let base = node.base.map(|b| self.of_base[self.base.parent[b]]);
        let stands = node.base.is_some_and(|b| {
            let holder = self.base.parent[b];
            holder == self.base.root() || self.mine.to[holder].is_some()
        });
        match stands && ours != base {
            true => ours.into_iter().chain(theirs).collect(),
            false => theirs.into_iter().chain(ours).collect(),
        }
    }

    /// Decides what is there, and where each goes. A passage the agent took out stays when the user
    /// wrote it, and so does the title of what they wrote; one the agent added to what the user
    /// deleted has no place.
    fn settle(&mut self) {
        self.alive = self
            .nodes
            .iter()
            .map(|node| match (node.ours, node.theirs) {
                (Some(_), None) => self.written(node),
                (None, Some(_)) => node.base.is_none(),
                (Some(_), Some(_)) => true,
                (None, None) => false,
            })
            .collect();
        let root = self.root();
        loop {
            let mut changed = false;
            for n in 0..self.nodes.len() {
                if !self.alive[n] {
                    continue;
                }
                let node = self.nodes[n];
                let holders = self.holders(&node);
                let is_there = |p: &usize| *p == root || self.alive[*p];
                let holder = holders
                    .iter()
                    .copied()
                    .find(is_there)
                    .filter(|_| node.ours.is_some() || !self.in_nothing(node));
                let home = match holder {
                    Some(holder) => Some(Home::In(holder)),
                    None => self.beside(node),
                };
                match home {
                    Some(home) => self.home[n] = home,
                    None => {
                        changed = true;
                        match node.ours {
                            Some(o) => self.alive[self.of_ours[self.ours.parent[o]]] = true,
                            None => self.alive[n] = false,
                        }
                    }
                }
            }
            if !changed {
                break;
            }
        }
        // One put each in the other: where the user has it.
        for n in 0..self.nodes.len() {
            if !self.alive[n] || !self.holds_itself(n) {
                continue;
            }
            let there = self.nodes[n]
                .ours
                .map(|o| self.of_ours[self.ours.parent[o]]);
            let there = there.filter(|p| *p == root || self.alive[*p]);
            self.home[n] = Home::In(there.unwrap_or(root));
            if self.holds_itself(n) {
                self.home[n] = Home::In(root);
            }
        }
    }

    /// Whether the agent added the node to a text or a list of which the user left nothing.
    fn in_nothing(&self, node: Made) -> bool {
        let Some(t) = node.theirs else {
            return false;
        };
        if self.ours.list.is_empty() {
            return true;
        }
        if self.theirs.list[t].kind != Kind::Item {
            return false;
        }
        let items = &self.theirs.children[self.theirs.parent[t]];
        let at = items.iter().position(|k| *k == t).unwrap_or(0);
        let item = |k: &&usize| self.theirs.list[**k].kind == Kind::Item;
        let mut others = items[..at]
            .iter()
            .rev()
            .take_while(item)
            .chain(items[at + 1..].iter().take_while(item))
            .map(|k| self.of_theirs[*k])
            .filter(|n| self.nodes[*n].base.is_some())
            .peekable();
        others.peek().is_some() && others.all(|n| !self.alive[n])
    }

    /// Beside which passage of its own text the node goes once nothing that held them is there:
    /// the nearest one before it that found its place, else after it.
    fn beside(&self, node: Made) -> Option<Home> {
        let (tree, of, at) = match (node.ours, node.theirs) {
            (Some(o), _) => (self.ours, &self.of_ours, o),
            (None, Some(t)) => (self.theirs, &self.of_theirs, t),
            (None, None) => return None,
        };
        let list = &tree.children[tree.parent[at]];
        let placed = |k: &usize| {
            let n = of[*k];
            let there = |p: usize| p == self.root() || self.alive[p];
            // A title goes its own way: nothing goes beside it.
            (self.alive[n]
                && !tree.title(*k)
                && self.holders(&self.nodes[n]).into_iter().any(there))
            .then_some(n)
        };
        let position = list.iter().position(|k| *k == at)?;
        let before = list[..position].iter().rev().find_map(placed);
        let after = || list[position + 1..].iter().find_map(placed);
        before
            .map(Home::After)
            .or_else(|| after().map(Home::Before))
    }

    fn holder(&self, n: usize) -> usize {
        let mut at = n;
        for _ in 0..=self.nodes.len() {
            match self.home[at] {
                Home::In(holder) => return holder,
                Home::After(beside) | Home::Before(beside) => at = beside,
            }
        }
        self.root()
    }

    fn holds_itself(&self, n: usize) -> bool {
        let mut at = self.holder(n);
        for _ in 0..=self.nodes.len() {
            if at == self.root() {
                return false;
            }
            if at == n {
                return true;
            }
            at = self.holder(at);
        }
        true
    }

    /// What `holder` holds, in order: what both have as the agent ordered it, unless the user did,
    /// then what the user wrote where they wrote it, then what the agent added where it did.
    fn ordered(&self, holder: usize) -> Vec<usize> {
        let is_in = |n: usize| self.alive[n] && self.home[n] == Home::In(holder);
        let members = |tree: &Tree, of: &[usize], at: Option<usize>| -> Vec<usize> {
            let list = at.map_or(&[][..], |at| tree.children[at].as_slice());
            let mut found: Vec<usize> = Vec::new();
            for n in list.iter().map(|k| of[*k]).filter(|n| is_in(*n)) {
                if !found.contains(&n) {
                    found.push(n);
                }
            }
            found
        };
        let (at_ours, at_theirs) = match holder == self.root() {
            true => (Some(self.ours.root()), Some(self.theirs.root())),
            false => (self.nodes[holder].ours, self.nodes[holder].theirs),
        };
        let ours = members(self.ours, &self.of_ours, at_ours);
        let theirs = members(self.theirs, &self.of_theirs, at_theirs);
        let (own, others): (BTreeSet<usize>, BTreeSet<usize>) = (
            ours.iter().copied().collect(),
            theirs.iter().copied().collect(),
        );
        let both = |n: &usize| own.contains(n) && others.contains(n);
        let as_ours: Vec<usize> = ours.iter().copied().filter(both).collect();
        let was = as_ours.iter().filter_map(|n| self.nodes[*n].base);
        let mut placed: Vec<usize> = match was.is_sorted() {
            true => theirs.iter().copied().filter(both).collect(),
            false => as_ours,
        };
        let put = |placed: &mut Vec<usize>, list: &[usize], past: &dyn Fn(usize) -> bool| {
            let mut before: Option<usize> = None;
            for n in list {
                if !placed.contains(n) {
                    let at = before
                        .and_then(|before| placed.iter().position(|n| *n == before))
                        .map_or(0, |at| at + 1);
                    let more = placed[at..].iter().take_while(|n| past(**n)).count();
                    placed.insert(at + more, *n);
                }
                before = Some(*n);
            }
        };
        put(&mut placed, &ours, &|_| false);
        put(&mut placed, &theirs, &|n| !others.contains(&n));
        // What goes beside one of them, each after those that did before it.
        for n in 0..self.nodes.len() {
            let (beside, after) = match self.home[n] {
                Home::After(beside) => (beside, true),
                Home::Before(beside) => (beside, false),
                Home::In(_) => continue,
            };
            if self.alive[n]
                && let Some(at) = placed.iter().position(|placed| *placed == beside)
            {
                let same = |n: &&usize| self.home[**n] == Home::After(beside);
                let at = match after {
                    true => at + 1 + placed[at + 1..].iter().take_while(same).count(),
                    false => at,
                };
                placed.insert(at, n);
            }
        }
        // A title holds all that follows it: what is under none comes first, then the deeper ones.
        let titles = holder == self.root() || self.level(holder) > 0;
        if titles {
            placed.sort_by_key(|n| match self.level(*n) {
                0 => 0,
                level => 7usize.saturating_sub(level),
            });
        }
        placed
    }

    /// The level of a title; 0 for anything else.
    fn level(&self, n: usize) -> usize {
        let node = &self.nodes[n];
        let passage = match (self.written(node), node.ours, node.theirs) {
            (true, Some(o), _) | (_, Some(o), None) => &self.ours.list[o],
            (_, _, Some(t)) => &self.theirs.list[t],
            (_, None, None) => return 0,
        };
        match passage.kind {
            Kind::Heading => passage.depth,
            _ => 0,
        }
    }

    /// The text, and what is left to choose of it.
    fn made(&self) -> Merged {
        let mut order = Vec::new();
        let mut rest: Vec<usize> = self.ordered(self.root()).into_iter().rev().collect();
        while let Some(n) = rest.pop() {
            order.push(n);
            rest.extend(self.ordered(n).into_iter().rev());
        }
        let mut left: Vec<Left> = Vec::new();
        let mut put: Vec<Put> = Vec::new();
        // Where each starts and ends among the passages of the text.
        let mut span: BTreeMap<usize, Range<usize>> = BTreeMap::new();
        let mut at = 0;
        for n in order {
            let (one, choice) = self.decided(n);
            let length = one.length;
            put.push(one);
            left.extend(choice);
            span.insert(n, at..at + length);
            at += length;
        }
        for (n, node) in self.nodes.iter().enumerate() {
            let Some(t) = node.theirs else {
                continue;
            };
            // Added with no place, or written again while the user deleted it.
            let shown = node.base.is_none_or(|b| !self.other.same[b]);
            if !self.alive[n] && shown {
                left.push(Left {
                    node: n,
                    was: node.base,
                    mine: None,
                    other: Some(said(self.theirs.list, self.other.run[t].clone())),
                    under: self.theirs.under_as_written(t),
                });
            }
        }
        let mut found: Vec<(usize, usize, Left)> = left
            .into_iter()
            .map(|left| {
                let there = self.nodes[left.node].theirs;
                let at = match (span.get(&left.node), there) {
                    (Some(span), _) => span.start,
                    // Where it was in the agent's text: after the nearest before it that is there.
                    (None, Some(t)) => (0..t)
                        .rev()
                        .find_map(|k| span.get(&self.of_theirs[k]))
                        .map_or(0, |span| span.end),
                    (None, None) => 0,
                };
                (at, there.unwrap_or(0), left)
            })
            .collect();
        found.sort_by_key(|(at, there, _)| (*at, *there));
        let mut merged = Merged {
            text: joined(&put, self.base.list, self.ours.list, self.theirs.list),
            choices: Vec::new(),
            former: Vec::new(),
        };
        for (at, _, left) in found {
            merged.choices.push(Choice {
                id: merged.choices.len() as u64 + 1,
                at,
                mine: left.mine,
                other: left.other,
                by: By::Agent,
                under: left.under,
            });
            let was = left.was.map(|b| self.base.list[b].body.clone());
            merged.former.push(was);
        }
        merged
    }

    /// Whose words a passage of the text has, and what is left to choose of it.
    fn decided(&self, n: usize) -> (Put, Option<Left>) {
        let node = self.nodes[n];
        let ours = node.ours.map(|o| self.mine.run[o].clone());
        let theirs = node.theirs.map(|t| self.other.run[t].clone());
        let as_ours = |run: &Range<usize>| said(self.ours.list, run.clone());
        let as_theirs = |run: &Range<usize>| said(self.theirs.list, run.clone());
        let left = |mine: String, other: Option<String>, under: String| {
            Some(Left {
                node: n,
                was: node.base,
                mine: Some(mine),
                other,
                under,
            })
        };
        let put = |text: String, list: &[Passage], run: &Range<usize>| Put {
            text,
            first: list[run.start].kind,
            last: list[run.end - 1].kind,
            length: run.len(),
            base: node.base,
            ours: ours.clone(),
            theirs: theirs.clone(),
        };
        match (&ours, &theirs) {
            (Some(mine), Some(other)) => {
                let same_here = node.base.is_some_and(|b| self.mine.same[b]);
                let same_there = node.base.is_some_and(|b| self.other.same[b]);
                let was = node.base.map(|b| &self.base.list[b]);
                let agree = {
                    let mine = self.ours.list[mine.clone()].iter().map(Passage::wording);
                    mine.eq(self.theirs.list[other.clone()].iter().map(Passage::wording))
                };
                // The same words: wrapped, aligned or numbered as the one who changed that.
                let untouched = same_here && was.is_some_and(|was| as_ours(mine) == was.body);
                if (same_here && !same_there) || (agree && untouched) {
                    return (put(as_theirs(other), self.theirs.list, other), None);
                }
                let choice = match agree || same_there {
                    true => None,
                    false => left(
                        as_ours(mine),
                        Some(as_theirs(other)),
                        node.theirs
                            .map_or_else(String::new, |t| self.theirs.under_as_written(t)),
                    ),
                };
                (put(as_ours(mine), self.ours.list, mine), choice)
            }
            (Some(mine), None) => {
                let choice = match (node.base, node.ours) {
                    (Some(_), Some(o)) => left(as_ours(mine), None, self.ours.under(o)),
                    _ => None,
                };
                (put(as_ours(mine), self.ours.list, mine), choice)
            }
            (None, Some(other)) => (put(as_theirs(other), self.theirs.list, other), None),
            (None, None) => unreachable!("a passage is in one of the texts"),
        }
    }
}

/// The passages as one text, each followed by the blank it had before the same next one, or by
/// the one Markdown needs.
fn joined(put: &[Put], base: &[Passage], ours: &[Passage], theirs: &[Passage]) -> String {
    fn between<'a>(
        list: &'a [Passage],
        one: &Option<Range<usize>>,
        next: &Option<Range<usize>>,
    ) -> Option<&'a str> {
        let (one, next) = (one.as_ref()?, next.as_ref()?);
        (next.start == one.end).then(|| list[one.end - 1].gap.as_str())
    }
    let alone = |b: Option<usize>| b.map(|b| b..b + 1);
    let mut text = String::new();
    for (at, one) in put.iter().enumerate() {
        text.push_str(&one.text);
        let Some(next) = put.get(at + 1) else {
            text.push('\n');
            break;
        };
        let was = between(base, &alone(one.base), &alone(next.base));
        let gap = match (
            between(ours, &one.ours, &next.ours),
            between(theirs, &one.theirs, &next.theirs),
        ) {
            (Some(mine), Some(other)) if Some(mine) == was => other,
            (Some(mine), _) => mine,
            (None, Some(other)) => other,
            (None, None) => needed(one.last, next.first),
        };
        text.push_str(gap);
    }
    text
}

fn needed(one: Kind, next: Kind) -> &'static str {
    match (one, next) {
        (Kind::Item, Kind::Item) | (Kind::Head | Kind::Row, Kind::Row) => "\n",
        _ => "\n\n",
    }
}

/// A change, and where it is in the new text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placed {
    pub change: Changed,
    /// The passage of the new text it is; for one taken out, the one it stood before.
    pub at: usize,
    /// How many passages of the new text it is: several for one that was split, none for one
    /// taken out.
    pub passages: usize,
}

impl Placed {
    pub fn to_json(&self) -> Value {
        let mut said = self.change.to_json();
        said["at"] = json!(self.at);
        said["passages"] = json!(self.passages);
        said
    }
}

/// What changed from one text to another, in the order of the new one.
pub fn changes(before: &str, after: &str) -> Vec<Changed> {
    placed(before, after)
        .into_iter()
        .map(|placed| placed.change)
        .collect()
}

/// [`changes`], each with its place in the new text.
pub fn placed(before: &str, after: &str) -> Vec<Placed> {
    let from = split(&normal(before));
    let to = levelled(split(&normal(after)), &from);
    let side = matched(&Tree::of(&from), &Tree::of(&to));
    // Each with its place: what is gone comes after what was before it.
    let mut found: Vec<((usize, usize), Placed)> = Vec::new();
    let of = |change: Changed, run: Range<usize>| Placed {
        change,
        at: run.start,
        passages: run.len(),
    };
    let mut last = 0;
    for (i, passage) in from.iter().enumerate() {
        let Some(j) = side.to[i] else {
            let gone = Changed::Removed(passage.body.clone());
            found.push(((last, i + 1), of(gone, last..last)));
            continue;
        };
        let run = side.run[j].clone();
        last = run.end;
        if !side.same[i] {
            let changed = Changed::Changed(passage.body.clone(), said(&to, run.clone()));
            found.push(((j + 1, 0), of(changed, run)));
        } else if side.moved.contains(&i) {
            let moved = Changed::Moved(passage.body.clone());
            found.push(((j + 1, 0), of(moved, run)));
        }
    }
    for (j, passage) in to.iter().enumerate() {
        if side.of[j].is_none() && !side.rest.contains_key(&j) {
            let added = Changed::Added(passage.body.clone());
            found.push(((j + 1, 0), of(added, j..j + 1)));
        }
    }
    found.sort_by_key(|(at, _)| *at);
    found.into_iter().map(|(_, placed)| placed).collect()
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
    let from = split(before);
    let to = levelled(split(after), &from);
    let (was, now) = (Tree::of(&from), Tree::of(&to));
    let side = matched(&was, &now);
    // Where what stood before the passage `at` now ends.
    let end = |at: usize| {
        (0..at)
            .rev()
            .find_map(|i| side.to[i])
            .map_or(0, |j| side.run[j].end)
    };
    choices
        .iter()
        .filter_map(|choice| {
            let stood = choice.at.min(from.len());
            let mut choice = choice.clone();
            let run = place(&from, &choice).and_then(|run| {
                let all: Vec<Range<usize>> = run
                    .filter_map(|i| side.to[i].map(|j| side.run[j].clone()))
                    .collect();
                let start = all.iter().map(|run| run.start).min()?;
                Some(start..all.iter().map(|run| run.end).max()?)
            });
            choice.at = match &run {
                Some(run) => run.start,
                None => end(stood),
            };
            choice.mine = run.clone().map(|run| said(&to, run));
            let settled = match choice.other.as_deref().map(str::trim_end) {
                Some(other) => {
                    // Written there by hand: under the title the choice is under, and not before.
                    let says = |tree: &Tree, at: usize| {
                        let place = match at.checked_sub(1) {
                            Some(k) if tree.title(k) => {
                                format!("{}\n{}", tree.under(k), tree.list[k].key)
                            }
                            Some(k) => format!("{}\n", tree.under(k)),
                            None => String::new(),
                        };
                        let place = place.trim_matches('\n').to_owned();
                        runs(tree.list, other).any(|run| tree.under(run.start) == place)
                    };
                    let here = run
                        .as_ref()
                        .is_some_and(|run| said(&to, run.clone()) == other);
                    here || (says(&now, choice.at) && !says(&was, stood))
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
    let tree = Tree::of(&theirs);
    let titles: BTreeSet<String> = (0..theirs.len()).map(|k| tree.under(k)).collect();
    // Under the title it was, when it is still there: a short answer is written under many.
    let says = |text: &str, under: &String| {
        runs(&theirs, text).any(|run| {
            !titles.contains(under)
                || tree.under(run.start) == *under
                || words(&theirs[run.start]).len() >= TELLING
        })
    };
    choices
        .iter()
        .filter(|choice| match (&choice.other, &choice.mine) {
            _ if choice.by == By::User => true,
            (Some(other), _) => says(other, &choice.under),
            (None, Some(mine)) => !says(mine, &choice.under),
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
        level: 0,
        body: body.trim_end().to_owned(),
        gap: String::new(),
        key: String::new(),
    });
    let own = |i: usize| Put {
        text: ours[i].body.clone(),
        first: ours[i].kind,
        last: ours[i].kind,
        length: 1,
        base: None,
        ours: Some(i..i + 1),
        theirs: None,
    };
    let mut put: Vec<Put> = (0..run.start).map(own).collect();
    put.extend(other.map(|passage| Put {
        text: passage.body,
        first: passage.kind,
        last: passage.kind,
        length: 1,
        base: None,
        // Put over the user's, it has the blanks theirs had.
        ours: (!run.is_empty()).then(|| run.clone()),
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

    /// What the user wrote of it with `method` and `params` and waits, as its machine will make it. A
    /// version restored is on that machine alone: it reads as it did until then.
    pub fn written(mut self, method: &str, params: &Value) -> Both {
        let text = |key: &str| params[key].as_str();
        match (method, params["choice"].as_u64()) {
            ("document.edit", _) => match (text("from"), text("text")) {
                (Some(from), Some(text)) => self.corrected(from, text),
                _ => self,
            },
            ("document.choose", Some(choice)) if params["take"] == true => {
                self.took(choice).unwrap_or(self)
            }
            ("document.choose", Some(choice)) => {
                self.choices.retain(|left| left.id != choice);
                self
            }
            _ => self,
        }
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
        let open = rest
            .iter()
            .filter_map(|other| {
                // Several with no passage at one place stay in the order they were written in.
                if choice.mine.is_some() || other.mine.is_some() {
                    return followed(std::slice::from_ref(other), &self.text, &text).pop();
                }
                let after = (other.at, other.id) > (choice.at, choice.id);
                Some(Choice {
                    at: other.at + usize::from(after),
                    ..other.clone()
                })
            })
            .collect();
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
        Kind::Head | Kind::Row => body.starts_with('|'),
        Kind::Item => body.starts_with(['-', '*', '+']) || body.starts_with(char::is_numeric),
        _ => false,
    };
    match near.find(written_as) {
        Some(Kind::Head) => Kind::Row,
        near => near.unwrap_or(Kind::Other),
    }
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
            text: "Beta is two.\n\nGamma is three.\n\nAlpha is mine.\n",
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
            text: "# Plan\n\nOne is there.\n\nMine.\n",
            choices: &[],
        },
        Case {
            name: "corrected by the user, taken over by the agent at another place",
            base: "One is here.\n\nTwo.\n\nThree.\n",
            ours: "One is mine.\n\nTwo.\n\nThree.\n",
            theirs: "Two.\n\nThree.\n\nOne is mine.\n",
            text: "Two.\n\nThree.\n\nOne is mine.\n",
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
            base: "# A\n\nOne.\n\n# B\n\nTwo is here.\n",
            ours: "# A\n\nOne.\n\nTwo is here.\n",
            theirs: "# A\n\nOne.\n\n# B\n\nTwo is here.\n\nThree.\n",
            text: "# A\n\nOne.\n\nTwo is here.\n\nThree.\n",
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
            name: "two under one title, each answered by one with the same words",
            base: "# Risks\n\nTo write.\n\nTo decide.\n",
            ours: "# Risks\n\nWrite none.\n\nTo decide.\n",
            theirs: "# Risks\n\nTo write.\n\nWrite none.\n",
            text: "# Risks\n\nWrite none.\n\nWrite none.\n",
            choices: &[],
        },
        Case {
            name: "corrected by the user, put under a new title by the agent",
            base: "# Risks\n\nAlpha is one here.\n",
            ours: "# Risks\n\nAlpha is mine now here.\n",
            theirs: "# Risks\n\n## First\n\nAlpha is mine now here.\n",
            text: "# Risks\n\n## First\n\nAlpha is mine now here.\n",
            choices: &[],
        },
        Case {
            name: "added by the user, with a new title after it by the agent",
            base: "# Risks\n\nAlpha is one here.\n",
            ours: "# Risks\n\nAlpha is one here.\n\nBeta is not known yet.\n",
            theirs: "# Risks\n\nAlpha is one here, its.\n\nBeta is not known yet.\n\n## Later\n",
            text: "# Risks\n\nAlpha is one here, its.\n\nBeta is not known yet.\n\n## Later\n",
            choices: &[],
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
            text: "# A\n\nEnd.\n\n# B\n\nTwo.\n\nAlpha is one, its.\n",
            choices: &[],
        },
        Case {
            name: "corrected by the user, put under titles by the agent with the rest",
            base: "P1\n\nP2\n\nP3\n\nP4\n\nP5\n",
            ours: "P1\n\nP2 corrected\n\nP3\n\nP4\n\nP5\n",
            theirs: "# A\n\nP1\n\nP2 corrected\n\n# B\n\nP3\n\nP4\n\nP5\n",
            text: "# A\n\nP1\n\nP2 corrected\n\n# B\n\nP3\n\nP4\n\nP5\n",
            choices: &[],
        },
        Case {
            name: "put under titles by the agent, which had not read the correction",
            base: "P1\n\nP2\n\nP3\n",
            ours: "P1\n\nP2 corrected\n\nP3\n",
            theirs: "# A\n\nP1\n\nP2\n\n# B\n\nP3\n",
            text: "# A\n\nP1\n\nP2 corrected\n\n# B\n\nP3\n",
            choices: &[],
        },
        Case {
            name: "a sentence the user added, put elsewhere by the agent",
            base: "P1 is here.\n\nP2 is here.\n\nP3 is here.\n",
            ours: "P1 is here.\n\nP2 is here.\n\nMax is away on Monday.\n\nP3 is here.\n",
            theirs: "# A\n\nP1 is here.\n\nMax is away on Monday.\n\n# B\n\nP2 is here.\n\nP3 is here.\n",
            text: "# A\n\nP1 is here.\n\nMax is away on Monday.\n\n# B\n\nP2 is here.\n\nP3 is here.\n",
            choices: &[],
        },
        Case {
            name: "a title the user adds over short lines, one changed by the agent",
            base: "- eggs\n- milk\n",
            ours: "# Shopping\n\n- eggs\n- milk\n",
            theirs: "# Shopping\n\n- eggs\n- oat milk\n",
            text: "# Shopping\n\n- eggs\n- oat milk\n",
            choices: &[],
        },
        Case {
            name: "a title the user adds over short lines the agent has under none",
            base: "- eggs\n- milk\n",
            ours: "# Shopping\n\n- eggs\n- milk\n",
            theirs: "- eggs\n- oat milk\n",
            text: "# Shopping\n\n- eggs\n- oat milk\n",
            choices: &[],
        },
        Case {
            name: "a title the agent adds over short lines, one corrected and one added",
            base: "- eggs\n- milk\n",
            ours: "- eggs\n- bread\n- oat milk\n",
            theirs: "# Shopping\n\n- eggs\n- bread\n- oat milk\n",
            text: "# Shopping\n\n- eggs\n- bread\n- oat milk\n",
            choices: &[],
        },
        Case {
            name: "a title the user takes out over short lines, one changed by the agent",
            base: "# Shopping\n\n- eggs\n- milk\n",
            ours: "- eggs\n- milk\n",
            theirs: "# Shopping\n\n- eggs\n- oat milk\n",
            text: "- eggs\n- oat milk\n",
            choices: &[],
        },
        Case {
            name: "a title the agent adds over a table the user corrected",
            base: "| who | days |\n|---|---|\n| Ada | 2 |\n| Max | 3 |\n",
            ours: "| who | days |\n|---|---|\n| Ada | 2 |\n| Max | 4 |\n",
            theirs: "# Days\n\n| who | days |\n|---|---|\n| Ada | 2 |\n| Max | 4 |\n",
            text: "# Days\n\n| who | days |\n|---|---|\n| Ada | 2 |\n| Max | 4 |\n",
            choices: &[],
        },
        Case {
            name: "a title the user adds over a table the agent changes",
            base: "| who | days |\n|---|---|\n| Ada | 2 |\n| Max | 3 |\n",
            ours: "# Days\n\n| who | days |\n|---|---|\n| Ada | 2 |\n| Max | 3 |\n",
            theirs: "| who | days |\n|---|---|\n| Ada | 5 |\n| Max | 3 |\n",
            text: "# Days\n\n| who | days |\n|---|---|\n| Ada | 5 |\n| Max | 3 |\n",
            choices: &[],
        },
        Case {
            name: "a table whose columns the agent renames, a row corrected by the user",
            base: "| who | days |\n|---|---|\n| Ada | 2 |\n| Max | 3 |\n",
            ours: "| who | days |\n|---|---|\n| Ada | 2 |\n| Max | 4 |\n",
            theirs: "| name | leave |\n|---|---|\n| Ada | 2 |\n| Max | 3 |\n",
            text: "| name | leave |\n|---|---|\n| Ada | 2 |\n| Max | 4 |\n",
            choices: &[],
        },
        Case {
            name: "line ends of another system",
            base: "One.\r\n\r\nTwo.\r\n",
            ours: "One, mine.\r\n\r\nTwo.\r\n",
            theirs: "One.\n\nTwo, its.\n",
            text: "One, mine.\n\nTwo, its.\n",
            choices: &[],
        },
        Case {
            name: "a title whose level changes is the same title",
            base: "# Plan\n\n## Risks\n\nNone.\n\n## Costs\n\nTen days.\n",
            ours: "# Plan\n\n## Risks\n\nNone.\n\n### Costs\n\nTen days.\n",
            theirs: "# Plan\n\n## Risks\n\nNone.\n\n## Costs\n\nTen days.\n\nAnd a week.\n",
            text: "# Plan\n\n## Risks\n\nNone.\n\n### Costs\n\nTen days.\n\nAnd a week.\n",
            choices: &[],
        },
        Case {
            name: "a title the agent puts a level up over the next one, written under by the user",
            base: "# Plan\n\n## Costs\n\nTen days.\n\n## Time\n\nTwo weeks of work in May.\n",
            ours: "# Plan\n\n## Costs\n\nTen days.\n\nAnd a week.\n\n## Time\n\nTwo weeks of work in May.\n",
            theirs: "# Plan\n\n# Costs\n\nTen days.\n\n## Time\n\nTwo weeks of work in May.\n",
            text: "# Plan\n\n# Costs\n\nTen days.\n\nAnd a week.\n\n## Time\n\nTwo weeks of work in May.\n",
            choices: &[],
        },
        Case {
            name: "a title the user puts a level down under a new one, written under by the agent",
            base: "# Plan\n\n## Costs\n\nTen days.\n",
            ours: "# Plan\n\n## Budget\n\n### Costs\n\nTen days.\n",
            theirs: "# Plan\n\n## Costs\n\nTen days.\n\nAnd a week.\n",
            text: "# Plan\n\n## Budget\n\n### Costs\n\nTen days.\n\nAnd a week.\n",
            choices: &[],
        },
        Case {
            name: "a title whose level one changes and whose words the other does",
            base: "# Plan\n\n## Costs\n\nTen days.\n",
            ours: "# Plan\n\n### Costs\n\nTen days.\n",
            theirs: "# Plan\n\n## Costs and fees\n\nTen days.\n",
            text: "# Plan\n\n### Costs\n\nTen days.\n",
            choices: &[("### Costs", "## Costs and fees")],
        },
        Case {
            name: "an item added last follows the one the user moved",
            base: "- apples\n- pears\n- plums\n",
            ours: "- plums\n- apples\n- pears\n",
            theirs: "- apples\n- pears\n- plums\n- figs\n",
            text: "- plums\n- figs\n- apples\n- pears\n",
            choices: &[],
        },
        Case {
            name: "an item added last follows the one the user moved, what they added after it too",
            base: "Buy:\n\n- apples\n- pears\n- plums\n\nEnd.\n",
            ours: "Buy:\n\n- plums\n- bread\n- apples\n- pears\n\nEnd.\n",
            theirs: "Buy:\n\n- apples\n- pears\n- plums\n- figs\n\nEnd.\n",
            text: "Buy:\n\n- plums\n- bread\n- figs\n- apples\n- pears\n\nEnd.\n",
            choices: &[],
        },
        Case {
            name: "an item added last under another follows the one the user moved",
            base: "- fruit\n  - apples\n  - pears\n  - plums\n- bread\n",
            ours: "- fruit\n  - plums\n  - apples\n  - pears\n- bread\n",
            theirs: "- fruit\n  - apples\n  - pears\n  - ripe plums\n  - figs\n- bread\n",
            text: "- fruit\n  - ripe plums\n  - figs\n  - apples\n  - pears\n- bread\n",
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
        let mut last = text.to_vec();
        last.push(format!("Something {who} thought of."));
        all.push(last);
        all
    }

    /// Whatever each does, from the same text or the agent from the user's: no passage comes out
    /// twice, in the text or beside it, none that one of them wrote is lost, and what the agent adds
    /// follows what it followed, wherever the user moved that.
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
                let text = keys(&both.text);
                let added = theirs
                    .iter()
                    .position(|passage| !base.contains(passage) && !ours.contains(passage));
                let strayed = added.is_some_and(|at| {
                    let without = [&theirs[..at], &theirs[at + 1..]].concat();
                    let before = &theirs[at - 1];
                    let there = text.iter().position(|key| *key == theirs[at]);
                    // Past what the user wrote at the same place; or it is left to choose.
                    let follows = there.is_none_or(|there| {
                        let mut over = text[..there].iter().rev();
                        over.find(|key| base.contains(key)) == Some(before)
                    });
                    without == base && text.contains(before) && !follows
                });
                let unplaced = both.choices.iter().any(|choice| {
                    choice.mine.is_some() && place(&split(&both.text), choice).is_none()
                });
                // Handed again, it changes nothing.
                let again = both.handed(&whole(theirs));
                let taken = both.choices.iter().any(|choice| {
                    let took = keys(&both.took(choice.id).expect("it can be taken").text);
                    (0..took.len()).any(|i| took[i + 1..].contains(&took[i]))
                });
                if twice || lost || strayed || unplaced || again != both || taken {
                    wrong.push(format!(
                        "twice {twice} lost {lost} strayed {strayed} unplaced {unplaced} again {} taken {taken}\n\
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
    fn done_with_the_same_words(text: &[&str], who: &str) -> Vec<(String, Vec<String>)> {
        let own: Vec<String> = text.iter().map(|passage| (*passage).to_owned()).collect();
        let titles: Vec<usize> = (0..own.len())
            .filter(|i| own[*i].starts_with("##"))
            .collect();
        let mut all: Vec<(String, Vec<String>)> = Vec::new();
        let mut did = |what: &str, i: usize, text: Vec<String>| {
            let at = own
                .get(i)
                .map_or("the end", |one| one.lines().next().unwrap_or(""));
            all.push((format!("{what} at {at:?}"), text));
        };
        for i in 0..own.len() {
            for title in ["## Days", &format!("## Title of {who}")] {
                let mut more = own.clone();
                more.insert(i, title.to_owned());
                did(&format!("puts {title}"), i, more);
            }
            for added in [
                vec!["None.".to_owned()],
                vec!["Done.".to_owned()],
                vec![format!("Something {who} thought of.")],
                vec!["### Tests".to_owned(), format!("Frames for {who}.")],
            ] {
                let mut more = own.clone();
                more.splice(i + 1..i + 1, added.clone());
                did(&format!("adds {added:?} after"), i, more);
            }
            if own[i].starts_with('#') {
                continue;
            }
            if own[i].contains("| Max | 3 |") {
                let mut other = own.clone();
                other[i] = own[i].replace("| Max | 3 |", "| Max | 4 |");
                did("corrects Max", i, other);
            }
            let said = match own[i].starts_with('|') {
                true => own[i].replace("Ada", &format!("Ada of {who}")),
                false => format!("{} as {who} says.", own[i]),
            };
            for changed in ["None.", "TBD", &said] {
                let mut other = own.clone();
                other[i] = changed.to_owned();
                did(&format!("makes {changed:?}"), i, other);
            }
            let mut without = own.clone();
            let gone = without.remove(i);
            did("deletes", i, without.clone());
            without.push(gone);
            did("moves last", i, without);
        }
        for (at, start) in titles.iter().enumerate() {
            let mut without = own.clone();
            without.remove(*start);
            did("takes the title out", *start, without);
            let end = titles.get(at + 1).copied().unwrap_or(own.len());
            let mut without = own.clone();
            let section: Vec<String> = without.drain(*start..end).collect();
            did("deletes the section", *start, without.clone());
            without.extend(section);
            did("moves the section last", *start, without);
        }
        all
    }

    /// Each title of `text` a level down, then a level up.
    fn done_to_levels(text: &[&str]) -> Vec<(String, Vec<String>)> {
        let mut all = Vec::new();
        for (i, title) in text
            .iter()
            .enumerate()
            .filter(|(_, one)| one.starts_with('#'))
        {
            let up = title.strip_prefix('#').filter(|up| up.starts_with('#'));
            for other in [Some(format!("#{title}")), up.map(str::to_owned)] {
                let Some(other) = other else {
                    continue;
                };
                let mut own: Vec<String> = text.iter().map(|one| (*one).to_owned()).collect();
                own[i] = other.clone();
                all.push((format!("makes the level {other:?}"), own));
            }
        }
        all
    }

    /// `text` with the titles of `first` at the level they have there.
    fn levelled_as(first: &str, text: &str) -> String {
        let first = split(first);
        let was = |one: &Passage| {
            let mut titles = first.iter().filter(|other| other.kind == Kind::Heading);
            titles.find(|other| other.kind == one.kind && words(other) == words(one))
        };
        split(text)
            .iter()
            .map(|one| format!("{}{}", was(one).unwrap_or(one).body, one.gap))
            .collect()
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

    #[test]
    fn one_passage_added_among_many_rewritten_shifts_no_pair() {
        let text = |who: &str| -> Vec<String> {
            (0..300)
                .map(|n| format!("Passage {n} of the text{who}."))
                .collect()
        };
        let whole = |text: &[String]| format!("{}\n", text.join("\n\n"));
        let (base, ours, theirs) = (text(""), text(" the user has"), text(" the agent has"));
        let added = "Another passage of the text the agent has.".to_owned();
        let with =
            |text: &[String]| [&text[..150], std::slice::from_ref(&added), &text[150..]].concat();
        let merged = merge(&whole(&base), &whole(&ours), &whole(&with(&theirs)));
        assert_eq!(merged.text, whole(&with(&ours)));
        let pairs: Vec<(String, String)> = ours.into_iter().zip(theirs).collect();
        assert_eq!(said(&merged.choices), pairs);
    }

    /// The longest merges the bounds allow: every passage written again by both, and as many added
    /// as makes the most pairs to weigh.
    #[test]
    fn two_thousand_passages_written_again_by_both_are_merged_in_time() {
        let text = |count: usize, who: &str| -> String {
            (0..count)
                .map(|n| format!("Passage {n} of the text{who}.\n\n"))
                .collect()
        };
        for former in [MAX_PASSAGES, MAX_PASSAGES / 2] {
            let base = text(former, "");
            let ours = text(MAX_PASSAGES, " the user has");
            let theirs = text(MAX_PASSAGES, " the agent has");
            let began = std::time::Instant::now();
            let merged = merge(&base, &ours, &theirs);
            let took = began.elapsed();
            println!("{former} passages written again by both, {MAX_PASSAGES} each: {took:?}");
            assert_eq!(merged.choices.len(), former);
            assert!(took < std::time::Duration::from_secs(30), "{took:?}");
        }
    }

    /// Whatever each writes, with the same words or not: each passage of the result is under the
    /// titles it had in the text of one of them, no more often than they wrote it there, and what
    /// each wrote is under the titles it wrote it under, or left to choose.
    #[test]
    fn each_passage_is_under_the_title_it_was_written_under() {
        under_its_title(
            &[
                "# Plan",
                "## Risks",
                "Alpha is one here",
                "None.",
                "## Costs",
                "To write.",
                "Beta is two here",
                "## Time",
                "None.",
            ],
            false,
        );
    }

    const DAYS: &str = "| who | days |\n|---|---|\n| Ada | 2 |\n| Max | 3 |";

    #[test]
    fn each_passage_of_a_text_with_no_title_is_where_it_was_written() {
        under_its_title(
            &["- eggs", "- milk", "Alpha is one here", DAYS, "None."],
            false,
        );
    }

    #[test]
    fn each_line_and_table_is_under_the_title_it_was_written_under() {
        under_its_title(
            &["# Plan", "- eggs", "- milk", "## Leave", DAYS, "TBD"],
            false,
        );
    }

    #[test]
    fn each_passage_is_under_its_title_whatever_level_it_is_given() {
        under_its_title(
            &[
                "# Plan",
                "## Risks",
                "Alpha is one here",
                "None.",
                "## Costs",
                "To write.",
                "Beta is two here",
                "## Time",
                "None.",
            ],
            true,
        );
    }

    /// `levels`: one of them changes the level of a title.
    fn under_its_title(base: &[&str], levels: bool) {
        let whole = |text: &[String]| format!("{}\n", text.join("\n\n"));
        let first = format!("{}\n", base.join("\n\n"));
        let was = titled(&first);
        let known: BTreeSet<String> = split(&first).into_iter().map(|p| p.key).collect();
        let mut wrong = Vec::new();
        let mut users = done_with_the_same_words(base, "the user");
        // And some of the texts two things make.
        let twice: Vec<(String, Vec<String>)> = users
            .iter()
            .flat_map(|(did, once)| {
                let once: Vec<&str> = once.iter().map(String::as_str).collect();
                let then = done_with_the_same_words(&once, "the user, later");
                then.into_iter()
                    .map(move |(then, text)| (format!("{did}, then {then}"), text))
            })
            .step_by(211)
            .collect();
        let others = users.len();
        users.extend(match levels {
            true => done_to_levels(base),
            false => twice,
        });
        for (n, (user, ours)) in users.into_iter().enumerate() {
            let mut agents = done_with_the_same_words(base, "the agent");
            let theirs: Vec<&str> = ours.iter().map(String::as_str).collect();
            let read = done_with_the_same_words(&theirs, "the agent");
            agents.extend(
                read.into_iter()
                    .map(|(did, text)| (format!("having read it, {did}"), text)),
            );
            // Every pair in which one of them changes a level, and no other.
            if levels {
                if n < others {
                    agents.clear();
                }
                agents.extend(done_to_levels(base));
                agents.extend(done_to_levels(&theirs));
            }
            let ours = whole(&ours);
            // One pair in three, another third for each text of the user's: all of them take a minute.
            let (skipped, step) = if levels { (0, 1) } else { (n % 3, 3) };
            for (agent, theirs) in agents.into_iter().skip(skipped).step_by(step) {
                let theirs = whole(&theirs);
                let start = Both {
                    handed: first.clone(),
                    text: first.clone(),
                    choices: Vec::new(),
                    numbered: 0,
                };
                let both = start.corrected(&first, &ours).handed(&theirs);
                let of = |text: &str| titled(&levelled_as(&first, &levelled_as(&ours, text)));
                let (mine, other, out) = (of(&ours), of(&theirs), of(&both.text));
                // A title both have is at the level of the one who changed it, the user first.
                let unlevelled = split(&first).iter().any(|title| {
                    let level = |text: &str| {
                        let all = split(text).into_iter().filter(|p| p.kind == Kind::Heading);
                        all.filter(|p| words(p) == words(title))
                            .map(|p| p.depth)
                            .next()
                    };
                    let (Some(mine), Some(other)) = (level(&ours), level(&theirs)) else {
                        return false;
                    };
                    let changed = if mine == title.depth { other } else { mine };
                    title.kind == Kind::Heading && level(&both.text) != Some(changed)
                });
                let count = |list: &[(String, String)], one: &(String, String)| {
                    list.iter().filter(|passage| *passage == one).count()
                };
                // What the user wrote over and the agent still says: the same words from both are
                // then two (`Matching::adopt`).
                let still_said = |title: &String| {
                    was.iter().any(|one| {
                        one.0 == *title
                            && count(&mine, one) < count(&was, one)
                            && count(&other, one) >= count(&was, one)
                    })
                };
                // Those of a title that one of them took out are under another.
                let titles: Vec<String> = split(&both.text).into_iter().map(|p| p.key).collect();
                let out_of = |title: &String| {
                    title
                        .split(" > ")
                        .any(|title| !title.is_empty() && !titles.contains(&title.to_owned()))
                };
                let homeless = |key: &String| {
                    let of = |list: &[(String, String)]| {
                        list.iter()
                            .filter(|(title, other)| other == key && out_of(title))
                            .count()
                    };
                    of(&mine).max(of(&other))
                };
                // The words of one, where the other put the passage they are written over.
                let total = |list: &[(String, String)], key: &String| {
                    list.iter().filter(|(_, other)| other == key).count()
                };
                let where_put = |one: &(String, String)| {
                    let most = total(&mine, &one.1).max(total(&other, &one.1));
                    total(&was, &one.1) == 0
                        && total(&out, &one.1) <= most
                        && mine.iter().chain(&other).any(|(title, _)| *title == one.0)
                };
                let misplaced = out.iter().any(|one| {
                    let most = count(&mine, one).max(count(&other, one));
                    let most = most + usize::from(still_said(&one.0)) + homeless(&one.1);
                    count(&out, one) > most && !where_put(one)
                });
                let left = |one: &(String, String)| {
                    both.choices.iter().any(|choice| {
                        choice
                            .other
                            .as_deref()
                            .is_some_and(|other| split(other).iter().any(|p| p.key == one.1))
                    })
                };
                let telling = |key: &String| {
                    let words = key.split(|c: char| !c.is_alphanumeric());
                    words.filter(|word| !word.is_empty()).count() >= TELLING
                };
                // One more than there was: one moved, or put under a title, is not written.
                let wrote = |text: &str, list: &[(String, String)], one: &(String, String)| {
                    let all = |list: &[(String, String)]| {
                        list.iter().filter(|(_, key)| *key == one.1).count()
                    };
                    // A short line, once the titles are others, is under one of them.
                    let titles = |text: &str| -> Vec<String> {
                        let all = split(text).into_iter();
                        all.filter(|p| p.kind == Kind::Heading)
                            .map(|p| p.key)
                            .collect()
                    };
                    count(list, one) > count(&was, one)
                        && all(list) > all(&was)
                        && (telling(&one.1) || titles(text) == titles(&first))
                };
                // Words that tell a passage are nowhere once more than one of them wrote them, and
                // under the agent's title when it has them and the user did not move them.
                let everywhere = |list: &[(String, String)], key: &String| {
                    list.iter().filter(|(_, other)| other == key).count()
                };
                let under = |list: &[(String, String)], key: &String| {
                    let one = list.iter().find(|(_, other)| other == key);
                    one.map(|(title, _)| title.clone())
                };
                let twice = out.iter().any(|(_, key)| {
                    let most = everywhere(&mine, key).max(everywhere(&other, key));
                    telling(key) && everywhere(&out, key) > most
                });
                let strayed = out.iter().any(|(title, key)| {
                    let one = everywhere(&mine, key) == 1 && everywhere(&other, key) == 1;
                    // Not under a title they put, either.
                    let stays = match everywhere(&was, key) {
                        0 => under(&mine, key).is_some_and(|title| {
                            title.is_empty()
                                || title.split(" > ").all(|title| known.contains(title))
                        }),
                        _ => under(&was, key) == under(&mine, key),
                    };
                    let there = under(&other, key).filter(|title| !out_of(title));
                    telling(key) && one && stays && there.is_some_and(|there| there != *title)
                });
                // One only moved goes when the other took it out.
                let taken_out = |list: &[(String, String)], one: &(String, String)| {
                    everywhere(&was, &one.1) > 0 && everywhere(list, &one.1) == 0
                };
                // One under a title that is no longer there is under another.
                let title_out =
                    |one: &(String, String)| everywhere(&out, &one.1) > 0 && out_of(&one.0);
                // Or under a title the other put over it, which its own text has not.
                let placed = |own: &str, one: &(String, String)| {
                    let own: Vec<String> = split(own).into_iter().map(|p| p.key).collect();
                    let retitled = out.iter().any(|(title, key)| {
                        *key == one.1
                            && !title.is_empty()
                            && title
                                .split(" > ")
                                .any(|title| !own.iter().any(|key| key == title))
                    });
                    retitled || (telling(&one.1) && everywhere(&out, &one.1) > 0) || title_out(one)
                };
                let lost = mine
                    .iter()
                    .filter(|one| !taken_out(&other, one) && !placed(&ours, one))
                    .any(|one| wrote(&ours, &mine, one) && count(&out, one) < 1)
                    || other
                        .iter()
                        .filter(|one| !taken_out(&mine, one) && !placed(&theirs, one))
                        .any(|one| {
                            wrote(&theirs, &other, one) && count(&out, one) < 1 && !left(one)
                        });
                let again = both.handed(&theirs) != both;
                if misplaced || lost || again || twice || strayed || unlevelled {
                    wrong.push(format!(
                        "the user {user}; the agent {agent}: misplaced {misplaced} lost {lost} again {again} twice {twice} strayed \
                         {strayed} unlevelled {unlevelled}\nuser: {ours:?}\n\
                         agent: {theirs:?}\n{both:#?}"
                    ));
                }
            }
        }
        assert!(
            wrong.is_empty(),
            "{} wrong:\n{}\n\n{}",
            wrong.len(),
            wrong
                .iter()
                .step_by(wrong.len().div_ceil(16))
                .cloned()
                .collect::<Vec<_>>()
                .join("\n\n"),
            wrong
                .iter()
                .filter_map(|wrong| wrong.lines().next())
                .collect::<Vec<_>>()
                .join("\n")
        );
    }
}

//! The colours of a fenced block of code whose info string names a known language (#1806).
//!
//! The grammars are tree-sitter's official ones, each with the highlight query it ships (diff's
//! is ours: the one it ships colours an addition as a string). The kinds of token are the kit's
//! [`Syntax`], so a block is coloured in the window's palette, light or dark, and follows the
//! theme.
//!
//! The view asks for a block's colours where it draws it, on the main thread, so the highlighter
//! it is given only reads what is [`Shared`]: a block not highlighted yet is plain, and is
//! highlighted once on a background task, kept by its language and text; the pieces that showed
//! it are then drawn again, in colours. A block above [`MOST`] bytes, of a language not known, or
//! whose fence is still open in a reply still arriving stays plain. The colours fade in from the
//! block's ink over `HOVER` (at once with reduced motion) and change no glyph, so nothing moves
//! in the layout when they arrive.
//!
//! What is coloured is the block's text as shown, masked already; Copy and a selection read the
//! same text, plain.

use std::collections::{HashMap, HashSet, VecDeque};
use std::ops::Range;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use futures::StreamExt as _;
use futures::channel::mpsc::{UnboundedSender, unbounded};
use gpui_design_system::Syntax;
use gpui_design_system::color::mix;
use gpui_design_system::motion::{HOVER, Motion};
use gpui_kit::base::text::CodeBlock;
use gpui_kit::{App, EntityId, Global, HighlightStyle, Hsla};
use tree_sitter::{Parser, Query, QueryCursor, StreamingIterator as _};

/// The longest block coloured, in bytes: a longer one stays plain. Half of what an event keeps of
/// a reply's text (64 KiB), so that a reply holding a block past it arrives whole.
pub const MOST: usize = 32 * 1024;
/// How far a thought's colours go from its muted ink toward their own.
const MUTED: f32 = 0.5;
/// How many blocks keep their colours.
const KEPT: usize = 256;

/// A language a block is coloured in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lang {
    Rust,
    TypeScript,
    Tsx,
    JavaScript,
    Python,
    Go,
    Json,
    Bash,
    Toml,
    Yaml,
    Css,
    Html,
    Diff,
}

const LANGS: [Lang; 13] = [
    Lang::Rust,
    Lang::TypeScript,
    Lang::Tsx,
    Lang::JavaScript,
    Lang::Python,
    Lang::Go,
    Lang::Json,
    Lang::Bash,
    Lang::Toml,
    Lang::Yaml,
    Lang::Css,
    Lang::Html,
    Lang::Diff,
];

/// What a diff is coloured by.
const DIFF_QUERY: &str = "(addition) @inserted\n(deletion) @deleted\n(location) @function\n\
    [(old_file) (new_file)] @keyword\n(commit) @constant\n";

impl Lang {
    /// The language a fence's info string names: its first word, whatever its case, with the
    /// usual aliases.
    pub fn of(info: &str) -> Option<Self> {
        let word = info.split_whitespace().next()?.to_ascii_lowercase();
        Some(match word.as_str() {
            "rust" | "rs" => Self::Rust,
            "typescript" | "ts" | "mts" | "cts" => Self::TypeScript,
            "tsx" => Self::Tsx,
            "javascript" | "js" | "jsx" | "mjs" | "cjs" => Self::JavaScript,
            "python" | "py" => Self::Python,
            "go" | "golang" => Self::Go,
            "json" | "jsonc" => Self::Json,
            "bash" | "sh" | "shell" | "zsh" | "console" => Self::Bash,
            "toml" => Self::Toml,
            "yaml" | "yml" => Self::Yaml,
            "css" => Self::Css,
            "html" | "htm" => Self::Html,
            "diff" | "patch" => Self::Diff,
            _ => return None,
        })
    }

    fn grammar(self) -> tree_sitter::Language {
        match self {
            Self::Rust => tree_sitter_rust::LANGUAGE.into(),
            Self::TypeScript => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
            Self::Tsx => tree_sitter_typescript::LANGUAGE_TSX.into(),
            Self::JavaScript => tree_sitter_javascript::LANGUAGE.into(),
            Self::Python => tree_sitter_python::LANGUAGE.into(),
            Self::Go => tree_sitter_go::LANGUAGE.into(),
            Self::Json => tree_sitter_json::LANGUAGE.into(),
            Self::Bash => tree_sitter_bash::LANGUAGE.into(),
            Self::Toml => tree_sitter_toml_ng::LANGUAGE.into(),
            Self::Yaml => tree_sitter_yaml::LANGUAGE.into(),
            Self::Css => tree_sitter_css::LANGUAGE.into(),
            Self::Html => tree_sitter_html::LANGUAGE.into(),
            Self::Diff => tree_sitter_diff::LANGUAGE.into(),
        }
    }

    /// The highlight query: TypeScript's adds its own patterns to JavaScript's, which it extends.
    fn query(self) -> String {
        let js = || {
            format!(
                "{}\n{}",
                tree_sitter_javascript::HIGHLIGHT_QUERY,
                tree_sitter_javascript::JSX_HIGHLIGHT_QUERY
            )
        };
        match self {
            Self::Rust => tree_sitter_rust::HIGHLIGHTS_QUERY.to_owned(),
            Self::TypeScript => format!(
                "{}\n{}",
                tree_sitter_javascript::HIGHLIGHT_QUERY,
                tree_sitter_typescript::HIGHLIGHTS_QUERY
            ),
            Self::Tsx => format!("{}\n{}", js(), tree_sitter_typescript::HIGHLIGHTS_QUERY),
            Self::JavaScript => js(),
            Self::Python => tree_sitter_python::HIGHLIGHTS_QUERY.to_owned(),
            Self::Go => tree_sitter_go::HIGHLIGHTS_QUERY.to_owned(),
            Self::Json => tree_sitter_json::HIGHLIGHTS_QUERY.to_owned(),
            Self::Bash => tree_sitter_bash::HIGHLIGHT_QUERY.to_owned(),
            Self::Toml => tree_sitter_toml_ng::HIGHLIGHTS_QUERY.to_owned(),
            Self::Yaml => tree_sitter_yaml::HIGHLIGHTS_QUERY.to_owned(),
            Self::Css => tree_sitter_css::HIGHLIGHTS_QUERY.to_owned(),
            Self::Html => tree_sitter_html::HIGHLIGHTS_QUERY.to_owned(),
            Self::Diff => DIFF_QUERY.to_owned(),
        }
    }

    /// The language's query, compiled once, and the token of each of its captures. The queries
    /// are constants: compiled the same in every process.
    fn compiled(self) -> &'static (Query, Vec<Option<Token>>) {
        static COMPILED: [OnceLock<(Query, Vec<Option<Token>>)>; 13] =
            [const { OnceLock::new() }; 13];
        let at = LANGS.iter().position(|lang| *lang == self).unwrap_or(0);
        COMPILED[at].get_or_init(|| {
            let query = Query::new(&self.grammar(), &self.query())
                .unwrap_or_else(|e| panic!("the highlight query of {self:?}: {e}"));
            let tokens = query.capture_names().iter().map(|n| Token::of(n)).collect();
            (query, tokens)
        })
    }
}

/// A kind of token, drawn in its ink of [`Syntax`]. What is none of them (a name, an operator,
/// punctuation) keeps the block's ink.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Token {
    Keyword,
    String,
    Comment,
    Type,
    Number,
    Function,
    Constant,
    Inserted,
    Deleted,
}

impl Token {
    /// The token of a capture of a highlight query; `None` keeps the block's ink, and still wins
    /// over a capture of what holds it.
    fn of(capture: &str) -> Option<Self> {
        let mut parts = capture.split('.');
        let head = parts.next().unwrap_or_default();
        let next = parts.next();
        Some(match (head, next) {
            ("variable", Some("builtin")) => Self::Keyword,
            (
                "keyword" | "import" | "media" | "keyframes" | "charset" | "supports" | "include",
                _,
            ) => Self::Keyword,
            ("string", Some("special")) if capture.ends_with(".key") => Self::Function,
            ("string", _) => Self::String,
            ("comment", _) => Self::Comment,
            ("type" | "constructor" | "tag" | "namespace" | "module", _) => Self::Type,
            ("number" | "float", _) => Self::Number,
            ("function" | "property" | "attribute" | "label" | "method", _) => Self::Function,
            ("constant" | "boolean" | "escape", _) => Self::Constant,
            ("inserted", _) => Self::Inserted,
            ("deleted", _) => Self::Deleted,
            _ => return None,
        })
    }

    pub fn ink(self, s: &Syntax) -> Hsla {
        match self {
            Self::Keyword => s.keyword,
            Self::String => s.string,
            Self::Comment => s.comment,
            Self::Type => s.type_,
            Self::Number => s.number,
            Self::Function => s.function,
            Self::Constant => s.constant,
            Self::Inserted => s.inserted,
            Self::Deleted => s.deleted,
        }
    }
}

/// The tokens of `code` in `lang`, each a byte range of `code`, in order and apart. As
/// tree-sitter's highlighter reads a query: the innermost node wins, and of two captures of
/// one node, the pattern written first.
pub fn tokens(lang: Lang, code: &str) -> Vec<(Range<usize>, Token)> {
    let (query, kinds) = lang.compiled();
    let mut parser = Parser::new();
    if parser.set_language(&lang.grammar()).is_err() {
        return Vec::new();
    }
    let Some(tree) = parser.parse(code, None) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    let mut cursor = QueryCursor::new();
    let mut matches = cursor.matches(query, tree.root_node(), code.as_bytes());
    while let Some(found_match) = matches.next() {
        for (index, kind) in kinds.iter().enumerate() {
            for node in found_match.nodes_for_capture_index(index as u32) {
                found.push((node.byte_range(), found_match.pattern_index, *kind));
            }
        }
    }
    // The widest first, and of one node the last pattern first: what is painted later wins.
    found.sort_by(|(a, pa, _), (b, pb, _)| {
        (b.end - b.start, pb, b.start).cmp(&(a.end - a.start, pa, a.start))
    });
    let mut painted: Vec<Option<Token>> = vec![None; code.len()];
    for (range, _, token) in found {
        painted[range].fill(token);
    }
    let mut runs: Vec<(Range<usize>, Token)> = Vec::new();
    for (at, token) in painted.into_iter().enumerate() {
        let Some(token) = token else { continue };
        match runs.last_mut() {
            Some((range, last)) if range.end == at && *last == token => range.end = at + 1,
            _ => runs.push((at..at + 1, token)),
        }
    }
    runs
}

/// A block, as it is kept: its language and its text.
type Key = (Lang, Arc<str>);
/// The tokens of a block, made once and shared, and how far they faded in.
type Found = (Arc<Vec<(Range<usize>, Token)>>, Motion);

/// The colours made so far, shared with the highlighters the views hold.
#[derive(Default)]
struct Kept {
    done: HashMap<Key, Found>,
    pending: HashSet<Key>,
    /// The blocks from the oldest used to the last, to forget the oldest past [`KEPT`].
    order: VecDeque<Key>,
    /// The pieces that showed a block being highlighted, drawn again when it is.
    waiting: HashSet<EntityId>,
    /// How many highlights were made: a piece holding a highlighter of an older count makes a
    /// new one, whose blocks read their colours again.
    made: usize,
    /// Until when the colours last made fade in: the pieces drawn until then are drawn again on
    /// each frame.
    fading: Option<Instant>,
    /// What the highlighters last gave for each text, as drawn: what a test reads.
    #[cfg(feature = "test-support")]
    given: HashMap<String, Vec<(String, Hsla)>>,
}

type Shared = Arc<Mutex<Kept>>;

/// The window's highlights, and the way to the task that makes them.
pub struct Highlights {
    kept: Shared,
    jobs: UnboundedSender<Key>,
}

impl Global for Highlights {}

impl Highlights {
    fn of(cx: &mut App) -> &Self {
        if !cx.has_global::<Self>() {
            let (jobs, mut asked) = unbounded::<Key>();
            let kept = Shared::default();
            let shared = kept.clone();
            cx.spawn(async move |cx| {
                while let Some(key) = asked.next().await {
                    let (lang, text) = key.clone();
                    let found = cx
                        .background_executor()
                        .spawn(async move { tokens(lang, &text) })
                        .await;
                    let (now, reduce) =
                        cx.update(|cx| (cx.background_executor().now(), cx.reduce_motion()));
                    // The colours fade in from the block's ink, as any ink that changes.
                    let mut motion = Motion::settled(0.);
                    motion.animate(1., HOVER, now, reduce);
                    let waiting = {
                        let Ok(mut kept) = shared.lock() else { return };
                        kept.pending.remove(&key);
                        kept.order.push_back(key.clone());
                        kept.done.insert(key, (Arc::new(found), motion));
                        kept.made += 1;
                        kept.fading = (!reduce).then_some(now + HOVER);
                        std::mem::take(&mut kept.waiting)
                    };
                    cx.update(|cx| {
                        for view in waiting {
                            cx.notify(view);
                        }
                    });
                }
            })
            .detach();
            cx.set_global(Self { kept, jobs });
        }
        cx.global::<Self>()
    }

    /// How many blocks were highlighted so far in this window.
    pub fn made(cx: &App) -> usize {
        cx.try_global::<Self>()
            .and_then(|h| h.kept.lock().ok().map(|kept| kept.made))
            .unwrap_or(0)
    }

    /// The colours the view was last given for a block of `code`, each token with its text:
    /// empty when it is drawn plain, `None` when no view asked.
    #[cfg(feature = "test-support")]
    pub fn given(code: &str, cx: &App) -> Option<Vec<(String, Hsla)>> {
        let highlights = cx.try_global::<Self>()?;
        highlights.kept.lock().ok()?.given.get(code).cloned()
    }
}

/// The function the Markdown view asks a block's colours of.
pub type Highlighter = Arc<dyn Fn(&CodeBlock) -> Vec<(Range<usize>, HighlightStyle)> + Send + Sync>;

/// What a piece's highlighter was made for: another one is made when it changes.
#[derive(Clone, PartialEq)]
pub struct Made {
    syntax: Syntax,
    /// The block's own ink, which the colours fade in from.
    ink: Hsla,
    /// How far the colours go from that ink: half way in a thought, drawn muted.
    strength: f32,
    made: usize,
    /// The time of the frame while colours fade in, none at rest.
    now: Option<Instant>,
    /// The text of a piece still arriving, whose last fence may be open.
    arriving: Option<Arc<str>>,
}

impl Made {
    /// Colours are fading in: the piece is drawn again on the next frame.
    pub fn fading(&self) -> bool {
        self.now.is_some()
    }
}

/// What a piece's highlighter is made for now, in `syntax` over the block's `ink`; `arriving` is
/// the piece's text while its reply is still arriving. A `muted` piece (a thought) mutes them.
pub fn made(
    syntax: Syntax,
    ink: Hsla,
    muted: bool,
    arriving: Option<Arc<str>>,
    cx: &mut App,
) -> Made {
    let kept = Highlights::of(cx).kept.clone();
    let now = cx.background_executor().now();
    let (made, fading) = kept
        .lock()
        .map(|kept| (kept.made, kept.fading))
        .unwrap_or_default();
    Made {
        syntax,
        ink,
        strength: if muted { MUTED } else { 1. },
        made,
        now: fading.filter(|until| now < *until).map(|_| now),
        arriving,
    }
}

/// The highlighter of the piece `view`, for what `made` says.
pub fn highlighter(view: EntityId, made: &Made, cx: &mut App) -> Highlighter {
    let highlights = Highlights::of(cx);
    let (kept, jobs) = (highlights.kept.clone(), highlights.jobs.clone());
    let (syntax, ink, strength) = (made.syntax, made.ink, made.strength);
    let (now, arriving) = (made.now, made.arriving.clone());
    let colours = move |block: &CodeBlock| {
        let code = block.code();
        let styles = colours_of(block, &code, arriving.as_deref(), &kept, &jobs, view)
            .map(|(found, motion)| {
                let t = now.map_or(1., |now| motion.value(now)) * strength;
                found
                    .iter()
                    .map(|(range, token)| {
                        let style = HighlightStyle {
                            // Mixed all the way, a float would land beside the ink itself.
                            color: Some(match t >= 1. {
                                true => token.ink(&syntax),
                                false => mix(ink, token.ink(&syntax), t),
                            }),
                            ..Default::default()
                        };
                        (range.clone(), style)
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        #[cfg(feature = "test-support")]
        if let Ok(mut kept) = kept.lock() {
            let given = styles
                .iter()
                .filter_map(|(range, style)| {
                    Some((code.get(range.clone())?.to_owned(), style.color?))
                })
                .collect();
            kept.given.insert(code.to_string(), given);
        }
        styles
    };
    Arc::new(colours)
}

/// The colours of some lines of code `view` draws itself, over the `ink` around them; none until they
/// are made. Whether they still fade in: the view is then drawn again on the next frame.
pub(crate) fn lines(
    lang: Lang,
    code: Arc<str>,
    ink: Hsla,
    view: EntityId,
    cx: &mut App,
) -> (Vec<(Range<usize>, Hsla)>, bool) {
    if code.len() > MOST || code.trim().is_empty() {
        return (Vec::new(), false);
    }
    let (syntax, now) = (
        gpui_design_system::syntax(cx),
        cx.background_executor().now(),
    );
    let highlights = Highlights::of(cx);
    let (kept, jobs) = (highlights.kept.clone(), highlights.jobs.clone());
    let Some((tokens, motion)) = found((lang, code), &kept, &jobs, view) else {
        return (Vec::new(), false);
    };
    let t = motion.value(now);
    let colours = tokens
        .iter()
        .map(|(range, token)| (range.clone(), mix(ink, token.ink(&syntax), t)))
        .collect();
    (colours, motion.is_running(now))
}

/// The tokens of `block`, if it is coloured and they are made; asks for them otherwise.
fn colours_of(
    block: &CodeBlock,
    code: &str,
    arriving: Option<&str>,
    kept: &Shared,
    jobs: &UnboundedSender<Key>,
    view: EntityId,
) -> Option<Found> {
    let lang = Lang::of(block.lang().as_deref()?)?;
    if code.len() > MOST || code.is_empty() {
        return None;
    }
    if let (Some(text), Some(span)) = (arriving, block.span)
        && !ended(text, span.start..span.end)
    {
        return None;
    }
    found((lang, Arc::from(code)), kept, jobs, view)
}

/// The tokens of a text, if they are made; asks for them otherwise, and has `view` drawn again once
/// they are.
fn found(key: Key, kept: &Shared, jobs: &UnboundedSender<Key>, view: EntityId) -> Option<Found> {
    let mut kept = kept.lock().ok()?;
    if let Some(found) = kept.done.get(&key).cloned() {
        kept.order.retain(|k| *k != key);
        kept.order.push_back(key);
        while kept.order.len() > KEPT {
            if let Some(oldest) = kept.order.pop_front() {
                kept.done.remove(&oldest);
            }
        }
        return Some(found);
    }
    kept.waiting.insert(view);
    if kept.pending.insert(key.clone()) {
        let _ = jobs.unbounded_send(key);
    }
    None
}

/// Whether the block at `span` of a text still arriving has ended: its closing fence is written.
///
/// Only the block's own text is read. The view draws the last parse while the next runs in the
/// background, so `span` may be that of a parse older than `text`: what follows it in `text` is
/// then the block's next lines, not what ended it. A block ended by its list item or quote is
/// coloured when the reply ends.
fn ended(text: &str, span: Range<usize>) -> bool {
    text.get(span).is_some_and(crate::drawn_blocks::closed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(code: &str, lang: Lang) -> Vec<(&str, Token)> {
        tokens(lang, code)
            .into_iter()
            .map(|(range, token)| (&code[range], token))
            .collect()
    }

    #[test]
    fn every_query_compiles_against_its_grammar() {
        for lang in LANGS {
            lang.compiled();
        }
    }

    #[test]
    fn the_usual_aliases_name_their_language() {
        for (info, lang) in [
            ("ts", Lang::TypeScript),
            ("js", Lang::JavaScript),
            ("sh", Lang::Bash),
            ("shell", Lang::Bash),
            ("yml", Lang::Yaml),
            ("py", Lang::Python),
            ("rs", Lang::Rust),
            ("Rust", Lang::Rust),
            ("rust ignore", Lang::Rust),
        ] {
            assert_eq!(Lang::of(info), Some(lang), "{info}");
        }
        assert_eq!(Lang::of("brainfuck"), None);
        assert_eq!(Lang::of(""), None);
    }

    #[test]
    fn a_rust_block_has_its_keywords_strings_comments_and_numbers() {
        let found = said("// hi\nfn main() { let x = \"a\"; 42 }", Lang::Rust);
        for want in [
            ("// hi", Token::Comment),
            ("fn", Token::Keyword),
            ("let", Token::Keyword),
            ("\"a\"", Token::String),
            // Rust's query says a literal is a constant.
            ("42", Token::Constant),
            ("main", Token::Function),
        ] {
            assert!(found.contains(&want), "{want:?} in {found:?}");
        }
    }

    #[test]
    fn each_language_colours_something() {
        for (lang, code) in [
            (Lang::TypeScript, "const a: number = 1;"),
            (Lang::Tsx, "const a = <div>hi</div>;"),
            (Lang::JavaScript, "function f() { return 'a'; }"),
            (Lang::Python, "def f():\n    return 'a'\n"),
            (Lang::Go, "package main\nfunc main() {}\n"),
            (Lang::Json, "{\"a\": 1}"),
            (Lang::Bash, "echo \"hi\" # say\n"),
            (Lang::Toml, "[a]\nb = 1\n"),
            (Lang::Yaml, "a: 1\n"),
            (Lang::Css, "a { color: red; }"),
            (Lang::Html, "<p class=\"a\">hi</p>"),
            (Lang::Diff, "--- a\n+++ b\n@@ -1 +1 @@\n-old\n+new\n"),
        ] {
            assert!(!tokens(lang, code).is_empty(), "{lang:?}");
        }
        let diff = said("@@ -1 +1 @@\n-old\n+new\n", Lang::Diff);
        assert!(
            diff.iter()
                .any(|(t, k)| t.starts_with("-old") && *k == Token::Deleted),
            "{diff:?}"
        );
        assert!(
            diff.iter()
                .any(|(t, k)| t.starts_with("+new") && *k == Token::Inserted),
            "{diff:?}"
        );
    }

    #[test]
    fn a_fence_still_open_has_not_ended() {
        let text = "Look:\n\n```rust\nfn a() {}\n";
        assert!(!ended(text, 7..text.len()));
        let closed = "Look:\n\n```rust\nfn a() {}\n```";
        assert!(ended(closed, 7..closed.len()));
        // A span older than the text: the line after it is the block's next one.
        let grown = "Look:\n\n```rust\nfn a() {}\nfn b() {}\n";
        assert!(!ended(grown, 7..text.len()));
    }
}

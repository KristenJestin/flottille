//! An agent's Markdown: its pieces, its style, its code blocks with their buttons.

use crate::a11y::Told as _;
use crate::design::{Scale as _, radius};
use std::sync::Arc;

use gpui_design_system::{Button, Icon, Palette, Toast, palette, space, text_region, toast};
use gpui_kit::base::text::{TextView, TextViewState, TextViewStyle};
use gpui_kit::base::{ElementExt as _, TextSelectionScopeId};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, ImageCacheError, ImageSource,
    InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels, Render, SharedUri, Styled,
    TestSupportExt as _, WeakEntity, Window, div, px,
};

use super::SessionPage;
use crate::inline_pictures::Pictures;

/// A text drawn as Markdown on its own, in a selection scope of its own: a pull request's
/// description, a comment. It is drawn as a reply is.
pub struct MarkdownText {
    pieces: Vec<Entity<MarkdownPiece>>,
    scope: TextSelectionScopeId,
}

impl MarkdownText {
    pub fn new(text: &str, cx: &mut App) -> Self {
        Self::drawn(text, false, cx)
    }

    /// In the muted ink, as a thought is.
    pub fn quiet(text: &str, cx: &mut App) -> Self {
        Self::drawn(text, true, cx)
    }

    fn drawn(text: &str, muted: bool, cx: &mut App) -> Self {
        let scope = TextSelectionScopeId::new();
        let pieces = markdown_pieces(text)
            .into_iter()
            .map(|piece| {
                let state = cx.new(|cx| TextViewState::markdown(piece, cx));
                cx.new(|_| MarkdownPiece {
                    state,
                    muted,
                    chips: false,
                    scope,
                    arriving: false,
                    text: None,
                    highlighter: None,
                    page: None,
                    draws: false,
                    bytes: piece.len(),
                    language: language(piece),
                    pictures: None,
                    paths: None,
                    offset: 0,
                    depth: 0,
                    run: None,
                    raised: false,
                    renders: 0,
                })
            })
            .collect();
        Self { pieces, scope }
    }

    pub fn view(&self, id: impl Into<ElementId>) -> AnyElement {
        markdown_view(id.into(), &self.pieces, self.scope).into_any_element()
    }
}

/// A reply or a thought, its Markdown pieces one under the other, in one text-cursor region: the
/// pointer keeps the I-beam from its first line to its last, gaps between the pieces included. A
/// press in a gap begins the selection in this message too.
pub(super) fn markdown_view(
    id: ElementId,
    pieces: &[Entity<MarkdownPiece>],
    scope: TextSelectionScopeId,
) -> impl IntoElement {
    text_region(id)
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            crate::text_scope::press(scope, window, cx)
        })
        .flex()
        .flex_col()
        .gap(TextViewStyle::default().paragraph_gap())
        .children(pieces.iter().cloned())
        .test_support()
}

/// One piece of a reply's or a thought's Markdown, its own view: a piece streamed draws the last
/// one again, and the others as they were.
///
/// A selection stays in the message it begins in, the scope of its row: the kit orders the text
/// views of a selection by the order they painted in the last frame, and a retained view that did
/// not paint keeps the order of an older one, so a selection across two messages saw its ends
/// swap from one frame to the next and its highlight jump between them, which blinked. Within
/// one message there is one view, or a few in their order.
pub struct MarkdownPiece {
    pub(super) state: Entity<TextViewState>,
    /// A thought's, in the muted ink.
    pub(super) muted: bool,
    /// Its inline code is the commands of a message the user typed: the accent's chip.
    pub(super) chips: bool,
    pub(super) scope: TextSelectionScopeId,
    /// It is the end of a reply still arriving: a block it draws whose fence is open waits.
    pub(super) arriving: bool,
    /// Its text while it arrives: a block of code whose fence is still open stays plain.
    pub(super) text: Option<Arc<str>>,
    /// What colours its blocks of code, and what it was made for (`crate::highlight`).
    pub(super) highlighter: Option<(crate::highlight::Made, crate::highlight::Highlighter)>,
    /// The page of the conversation it is in, whose picture viewer opens a block it draws larger.
    /// A text outside a conversation (a pull request's description, a comment) draws no block.
    pub(crate) page: Option<WeakEntity<SessionPage>>,
    /// Its text may hold a block the window draws: only then is it given the plugin, so that the
    /// others are never parsed again for it.
    pub(super) draws: bool,
    /// The length of the text it was last given, to tell a piece that grew from one that did not.
    pub(super) bytes: usize,
    /// How long the name of the language of its blocks of code is, the longest of them: their first
    /// line leaves it room.
    pub(super) language: usize,
    /// The pictures of the conversation, when it is a piece of the agent's reply: a paragraph
    /// made of one picture is drawn as it (`crate::inline_pictures`).
    pub(super) pictures: Option<Pictures>,
    /// The paths of the conversation the daemon said, when its text writes one as a link: drawn
    /// by their plugin (`crate::inline_paths`).
    pub(super) paths: Option<crate::inline_paths::Paths>,
    /// Where it starts in its text: what tells its blocks from those of the other pieces.
    pub(super) offset: usize,
    /// How many lists deep it is in the reply it was cut from.
    pub(super) depth: usize,
    /// It is a shell block of an agent's reply, which the user may run (#2140).
    pub(crate) run: Option<crate::run_block::RunBlock>,
    /// How many times it was drawn.
    /// Its page is on a raised ground: a session's panel.
    pub(super) raised: bool,
    pub(super) renders: usize,
}

impl MarkdownPiece {
    /// It is the shell block `block` of the message `seq`, or none.
    pub(super) fn set_block(
        &mut self,
        seq: u64,
        block: Option<crate::run_block::ShellBlock>,
        cx: &mut Context<Self>,
    ) {
        let changed = match (&mut self.run, block) {
            (Some(run), Some(block)) => run.set_block(block),
            (None, None) => false,
            (run, block) => {
                *run = block.map(|block| crate::run_block::RunBlock::new(seq, block));
                true
            }
        };
        if changed {
            cx.notify();
        }
    }

    /// Whether it is given the parser of pictures: only a piece of a reply that writes one.
    pub fn draws_pictures(&self) -> bool {
        self.pictures.is_some()
    }

    /// Whether it is given the plugin of paths: only a piece of a reply that writes one the
    /// daemon said.
    pub fn draws_paths(&self) -> bool {
        self.paths.is_some()
    }

    /// Its highlighter, made again only when the colours, the highlights made or its text while
    /// it arrives change: the view reads a block's colours again only from a new one.
    fn highlighter(
        &mut self,
        ink: gpui_kit::Hsla,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> crate::highlight::Highlighter {
        let syntax = gpui_design_system::syntax(cx);
        let made = crate::highlight::made(syntax, ink, self.muted, self.text.clone(), cx);
        if made.fading() {
            window.request_animation_frame();
        }
        if let Some((kept, highlighter)) = &self.highlighter
            && *kept == made
        {
            return highlighter.clone();
        }
        let highlighter = crate::highlight::highlighter(cx.entity_id(), &made, cx);
        self.highlighter = Some((made, highlighter.clone()));
        highlighter
    }
}

impl Render for MarkdownPiece {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.renders += 1;
        crate::timings::built::<Self>(cx);
        let scope = self.scope;
        // The scope is set where the view paints: a piece drawn again alone paints without its
        // row around it.
        let p = match self.raised {
            true => crate::design::on_raised(palette(cx)),
            false => palette(cx),
        };
        let ink = if self.muted { p.mute } else { p.text };
        let highlighter = self.highlighter(ink, window, cx);
        let mut style = markdown_style(&p, self.muted);
        if self.language > 0 {
            let room = CODE_ACTIONS_ROOM + LANGUAGE_GAPS + LANGUAGE_LETTER * self.language as f32;
            style = style.with_code_block(code_ground(&p, room));
        }
        let (offset, arriving) = (self.offset, self.arriving);
        let (mut highlighter, mut corner, mut foot) = (highlighter, None, None);
        if self.run.is_some() {
            // Its ground and its frame are the foot's too, around both.
            let room = code_block_style(CODE_ACTIONS_ROOM + RUN_ROOM).border_0();
            style = style
                .with_code_background(gpui_kit::transparent_black())
                .with_code_block(room);
        }
        if let Some(run) = &mut self.run {
            // A command still arriving may be cut: it is read once the reply ended.
            if !arriving && run.unread() {
                let piece = cx.weak_entity();
                cx.defer(move |cx| {
                    piece.update(cx, |piece, cx| piece.check_run(cx)).ok();
                });
            }
            highlighter = run.dimmed(highlighter, (ink, p.card), window, cx);
            corner = Some(run.corner(offset, arriving, cx.weak_entity()));
            foot = Some((run.foot(offset, &p, window, cx), run.seen()));
        }
        if self.chips {
            style = style.with_inline_code(gpui_kit::HighlightStyle {
                color: Some(p.acc_ink()),
                background_color: Some(p.acc_ink().opacity(0.14)),
                font_weight: Some(gpui_kit::FontWeight::MEDIUM),
                ..Default::default()
            });
        }
        let text = div()
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                crate::text_scope::press(scope, window, cx)
            })
            .child({
                let mut view = TextView::new(&self.state)
                    .style(style)
                    .shared_code_block_highlighter(highlighter);
                // Each plugin behind its own gate: a piece of the conversation holding a mermaid
                // fence draws it, a piece of a reply writing a picture shows it. A piece given
                // neither is never parsed again for them.
                let drawn = match (self.draws, self.page.clone()) {
                    (true, Some(page)) => Some(crate::drawn_blocks::DrawnBlocks::extensions(
                        self.arriving,
                        page,
                    )),
                    _ => None,
                };
                let drawn = match (drawn, self.paths.clone()) {
                    (drawn, Some(paths)) => Some(
                        drawn
                            .unwrap_or_default()
                            .plugin(crate::inline_paths::PathLinks(paths)),
                    ),
                    (drawn, None) => drawn,
                };
                if let Some(drawn) = drawn {
                    view = view.markdown_extensions(drawn);
                }
                let view = view
                    .image_source(no_image)
                    .on_link_click(|url, _, _, cx| crate::tunnels::open_markdown_link(url, cx))
                    .code_block_actions(move |block, window, cx| match &corner {
                        Some(corner) => crate::run_block::corner(corner.clone(), window, cx),
                        None => code_actions(block, offset, &p).into_any_element(),
                    });
                match self.pictures.clone() {
                    Some(pictures) => {
                        let machine = pictures.machine();
                        view.markdown_block_parser(crate::inline_pictures::figure_of)
                            .markdown_block_renderer(
                                crate::inline_pictures::FIGURE,
                                move |node, _, cx| pictures.draw(node, machine.as_deref(), cx),
                            )
                    }
                    None => view,
                }
            });
        let depth = self.depth;
        let text = match foot {
            Some((foot, seen)) => crate::run_block::ground(depth, &p, window)
                .child(seen)
                .child(text)
                .child(foot),
            None if depth > 0 => {
                let body = window.text_style().font_size.to_pixels(window.rem_size());
                div().pl(crate::run_block::indent(depth, body)).child(text)
            }
            None => text,
        };
        // In its scope only while a text of another message is being selected (`text_scope.rs`).
        match crate::text_scope::scoped(scope, cx) {
            true => text.text_selection_scope(scope).into_any_element(),
            false => text.into_any_element(),
        }
    }
}

/// How a reply's Markdown is drawn, in Flottille's palette alone: a thought (`muted`) in the muted
/// ink. A table's frame, header and cells are set here too, or the view draws them on its own
/// theme's surface, white.
pub fn markdown_style(p: &Palette, muted: bool) -> TextViewStyle {
    let ink = if muted { p.mute } else { p.text };
    TextViewStyle::default()
        .with_foreground(ink)
        .with_muted_foreground(p.mute)
        .with_link(p.acc_ink())
        .with_selection(p.sel)
        .with_code_background(p.card2)
        .with_code_block(code_ground(p, CODE_ACTIONS_ROOM))
        .with_inline_code(gpui_kit::HighlightStyle {
            color: Some(p.text),
            // On the page and on a bubble, whose fill is the code's otherwise.
            background_color: Some(p.text.opacity(0.08)),
            ..Default::default()
        })
        .with_table(gpui_kit::StyleRefinement::default().bg(p.card))
        .with_table_cell(gpui_kit::StyleRefinement::default().text_color(ink))
        .with_border(p.line)
        .with_dark(p.bg.l < 0.5)
}

/// What the corner of a code block keeps free on the right: the Copy button, 32 px, and its margin.
const CODE_ACTIONS_ROOM: Pixels = px(48.);
/// What the name of its language takes beside Copy: the gaps around it, and a letter of it.
const LANGUAGE_GAPS: Pixels = px(20.);
const LANGUAGE_LETTER: Pixels = px(8.);
/// What Run takes beside Copy: its 32 px and the gap between them.
const RUN_ROOM: Pixels = px(40.);

/// A code block's text: its right edge is the room of its buttons, which sit in the corner over it.
fn code_block_style(room: Pixels) -> gpui_kit::StyleRefinement {
    gpui_kit::StyleRefinement::default()
        .mono_code()
        .rounded(radius::CARD)
        .pr(room)
}

/// A code block on its ground, which is its frame, as a shell block's is.
fn code_ground(p: &Palette, room: Pixels) -> gpui_kit::StyleRefinement {
    code_block_style(room).bg(p.card).border_color(p.card)
}

/// How many letters the longest name of a language has among the blocks of code of `text`.
pub(super) fn language(text: &str) -> usize {
    let fences = text.lines().filter_map(|line| {
        let line = line.trim_start();
        line.strip_prefix("```")
            .or_else(|| line.strip_prefix("~~~"))
    });
    fences
        .filter_map(|info| {
            info.trim_start_matches(['`', '~'])
                .split_whitespace()
                .next()
        })
        .map(|name| name.chars().count())
        .max()
        .unwrap_or(0)
}

/// The corner of a fenced code block: its language, which the view stops drawing once it is given
/// actions, and Copy, which puts the block's text, as it is shown (masked already), on the
/// clipboard and says it in a toast; a shell block of an agent's reply has its own
/// (`run_block.rs`). The ids carry where the block starts in its text, whose piece is at `offset`.
fn code_actions(
    block: &gpui_kit::base::text::CodeBlock,
    offset: usize,
    p: &Palette,
) -> impl IntoElement + use<> {
    let at = offset + block.span.map_or(0, |span| span.start);
    let code = block.code().to_string();
    div()
        .flex()
        .items_center()
        .gap(space::SM)
        .children(block.lang().filter(|lang| !lang.is_empty()).map(|lang| {
            div()
                .id(ElementId::Name(format!("code-language-{at}").into()))
                .text_small()
                .text_color(p.faint)
                .reads(lang.clone())
                .child(lang)
                .test_support()
        }))
        .child(
            Button::icon(
                ElementId::Name(format!("copy-code-{at}").into()),
                Icon::Copy,
                "Copy",
            )
            .on_click(move |_, _, cx| {
                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(code.clone()));
                toast(Toast::success(COPIED), cx);
            }),
        )
}

/// Past this many bytes, a reply is cut into another Markdown piece where a block starts.
const MARKDOWN_PIECE: usize = 4096;

/// A reply cut into pieces that parse alone as they would together: each cut, once the piece
/// before it holds [`MARKDOWN_PIECE`] bytes, is before a line at the left margin that starts a
/// block (after a blank line, or a list item after a list item), never inside a fenced code
/// block. The parser reads again the last block of what it shows on every piece streamed, and
/// keeps the others by copying them all: in one piece, a long reply would cost more on each.
pub fn markdown_pieces(text: &str) -> Vec<&str> {
    let item = |line: &str| {
        let numbered = line.trim_start_matches(|c: char| c.is_ascii_digit());
        ["- ", "* ", "+ "].iter().any(|m| line.starts_with(m))
            || (numbered.len() < line.len() && numbered.starts_with(". "))
    };
    let (mut pieces, mut start, mut at) = (Vec::new(), 0, 0);
    let mut fences = crate::stream_markdown::Fences::default();
    let mut previous: Option<&str> = None;
    for line in text.split_inclusive('\n') {
        let margin = line.starts_with(|c: char| !c.is_whitespace());
        let starts_block = previous.is_some_and(|p| p.trim().is_empty() || (item(p) && item(line)));
        if !fences.open() && margin && starts_block && at - start >= MARKDOWN_PIECE {
            pieces.push(&text[start..at]);
            start = at;
        }
        fences.read(line);
        previous = Some(line);
        at += line.len();
    }
    pieces.push(&text[start..]);
    pieces
}

/// An image of a reply is never loaded: its address, which the agent wrote, would reach what the
/// gate does not see.
pub fn no_image(_: &SharedUri) -> ImageSource {
    ImageSource::Custom(Arc::new(|_, _| {
        Some(Err(ImageCacheError::Asset("images are not loaded".into())))
    }))
}

/// What Copy puts on the clipboard, and the toast says.
pub const COPIED: &str = "Copied";

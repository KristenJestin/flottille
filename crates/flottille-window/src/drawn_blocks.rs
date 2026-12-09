//! The fenced blocks of a reply that the window draws instead of showing their text: a
//! ` ```mermaid ` fence is a diagram (#1731). Each is drawn in the kit's `DrawnBlock`, its source
//! one click away. A kind of block is one arm of [`Kind`]: a chart (#1732) is another beside it,
//! with its own faces and its own drawing.
//!
//! The block is text in the message: every machine that shows the session draws it from that
//! text, and nothing else crosses between machines. It is parsed and drawn on the Markdown
//! view's background parser, never on the main thread.

use std::hash::{Hash, Hasher};
use std::sync::Arc;

use gpui_design_system::theme::target_palette;
use gpui_design_system::{DrawnBlock, Toast, toast};
use gpui_kit::base::text::{
    MarkdownExtensions, MarkdownNode, MarkdownParseContext, MarkdownPlugin, markdown_ast,
};
use gpui_kit::{
    App, ClipboardItem, Image, ImageFormat, IntoElement, ObjectFit, Styled, StyledImage as _,
    WeakEntity, Window, img, px,
};

use crate::diagram::{self, Colours};
use crate::session::{COPIED, SessionPage};

/// The name of the nodes the plugin makes.
const NAME: &str = "drawn-block";
/// What a block still arriving says under its source.
pub const ARRIVING: &str = "Drawn when complete";
/// The tallest a diagram is drawn in the conversation; Open larger shows it whole.
const TALLEST: f32 = 480.;

/// A kind of fenced block the window draws.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Diagram,
}

impl Kind {
    fn of(lang: &str) -> Option<Self> {
        match lang {
            "mermaid" => Some(Self::Diagram),
            _ => None,
        }
    }
}

/// What came of drawing a block.
enum Drawing {
    /// Its fence is still open in a reply still arriving.
    Arriving,
    Diagram {
        image: Arc<Image>,
        width: f32,
        height: f32,
        kind: &'static str,
    },
    Failed(String),
}

/// A block, as the parser made it.
struct Drawn {
    kind: Kind,
    source: String,
    drawing: Drawing,
}

/// The plugin of one Markdown piece: the colours its blocks are drawn in, whether its end is still
/// arriving, and the page whose picture viewer Open larger opens (none outside a conversation).
pub struct DrawnBlocks {
    colours: Colours,
    arriving: bool,
    page: Option<WeakEntity<SessionPage>>,
}

impl DrawnBlocks {
    /// The extensions of a Markdown piece. What the parser reads (the colours, whether it is still
    /// arriving) is its revision: a theme that changes or a reply that ends draws its blocks again,
    /// and nothing else does.
    pub fn extensions(
        arriving: bool,
        page: Option<WeakEntity<SessionPage>>,
        cx: &App,
    ) -> MarkdownExtensions {
        let colours = Colours::of(&target_palette(cx));
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        (&colours, arriving).hash(&mut hasher);
        // 0 is the revision of a view with no extension.
        let revision = hasher.finish().max(1);
        MarkdownExtensions::default()
            .parser_revision(revision)
            .plugin(Self {
                colours,
                arriving,
                page,
            })
    }
}

/// Whether the fence of `code`, as written in `source`, is closed: its last line is a run of the
/// opening's mark, at least as long.
fn closed(source: &str) -> bool {
    let unquoted = |line: &str| line.trim().trim_start_matches(['>', ' ']).trim().to_owned();
    let mut lines = source.lines();
    let opening = lines.next().map(unquoted).unwrap_or_default();
    let Some(mark) = opening.chars().next().filter(|c| *c == '`' || *c == '~') else {
        return true;
    };
    let length = opening.chars().take_while(|c| *c == mark).count();
    lines
        .next_back()
        .map(unquoted)
        .is_some_and(|last| last.chars().count() >= length && last.chars().all(|c| c == mark))
}

impl MarkdownPlugin for DrawnBlocks {
    fn is_block(&self) -> bool {
        true
    }

    fn name(&self) -> &str {
        NAME
    }

    fn parse(
        &self,
        node: &markdown_ast::Node,
        cx: &MarkdownParseContext<'_>,
    ) -> Option<MarkdownNode> {
        let markdown_ast::Node::Code(code) = node else {
            return None;
        };
        let kind = Kind::of(code.lang.as_deref()?.trim())?;
        let written = cx.node_source(node).unwrap_or_default();
        // A fence a finished reply never closed ends with the reply: it is drawn as it is.
        let drawing = if self.arriving && !closed(written) {
            Drawing::Arriving
        } else {
            match kind {
                Kind::Diagram => match diagram::draw(&code.value, &self.colours) {
                    Ok(drawn) => Drawing::Diagram {
                        image: Arc::new(Image::from_bytes(ImageFormat::Svg, drawn.svg)),
                        width: drawn.width,
                        height: drawn.height,
                        kind: drawn.kind,
                    },
                    Err(why) => Drawing::Failed(format!("This diagram could not be drawn: {why}.")),
                },
            }
        };
        let drawn = Drawn {
            kind,
            source: code.value.clone(),
            drawing,
        };
        Some(
            MarkdownNode::new(NAME, drawn)
                .text(code.value.clone())
                .markdown(written.to_owned()),
        )
    }

    fn render(&self, node: &MarkdownNode, _: &mut Window, _: &mut App) -> impl IntoElement {
        let at = node.source_range().map_or(0, |range| range.start);
        let Some(drawn) = node.data::<Drawn>() else {
            return gpui_kit::div().into_any_element();
        };
        let source = drawn.source.clone();
        let (id, title, meta) = match drawn.kind {
            Kind::Diagram => {
                let kind = match &drawn.drawing {
                    Drawing::Diagram { kind, .. } => Some(*kind),
                    _ => None,
                };
                (
                    format!("diagram-{at}"),
                    "Diagram",
                    match kind {
                        Some(kind) => format!("mermaid · {kind}"),
                        None => "mermaid".to_owned(),
                    },
                )
            }
        };
        let copied = source.clone();
        let mut block = DrawnBlock::new(id.clone(), title, source.clone())
            .meta(meta)
            .faces(("diagram", "Diagram"), ("source", "Source"))
            .on_copy(move |_, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
                toast(Toast::success(COPIED), cx);
            });
        match &drawn.drawing {
            Drawing::Arriving => block = block.arriving(ARRIVING),
            Drawing::Failed(why) => block = block.failed(why.clone()),
            Drawing::Diagram {
                image,
                width,
                height,
                ..
            } => {
                let scale = (TALLEST / height).min(1.);
                let picture = img(image.clone())
                    .w(px(width * scale))
                    .max_w_full()
                    .h(px(height * scale))
                    .object_fit(ObjectFit::Contain);
                let face = DrawnBlock::source_face(id.clone(), source);
                block = block.drawn(picture, face);
                if let Some(page) = self.page.clone() {
                    let image = image.clone();
                    block = block.on_open(move |_, cx| {
                        if let Some(page) = page.upgrade() {
                            let viewer = page.read(cx).picture_viewer().clone();
                            viewer.update(cx, |viewer, cx| viewer.show(vec![image.clone()], 0, cx));
                        }
                    });
                }
            }
        }
        block.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::closed;

    #[test]
    fn a_fence_is_closed_by_a_run_of_its_mark_at_least_as_long() {
        assert!(closed("```mermaid\nflowchart LR\n```"));
        assert!(closed("````mermaid\nA\n`````"));
        assert!(closed("> ```mermaid\n> A\n> ```"));
        assert!(!closed("```mermaid\nflowchart LR\n  A --> B"));
        assert!(!closed("````mermaid\nA\n```"));
        assert!(!closed("```mermaid"));
        assert!(!closed("~~~mermaid\nA\n```"));
    }
}

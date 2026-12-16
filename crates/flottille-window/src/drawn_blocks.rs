//! The fenced blocks of a reply that the window draws instead of showing their text: a
//! ` ```mermaid ` fence is a diagram (#1731), a ` ```chart ` fence a chart (#1732). Each is drawn
//! in the kit's `DrawnBlock`: a diagram with its source one click away, a chart with its table. A
//! kind of block is one arm of [`Kind`], with its own faces and its own drawing.
//!
//! The block is text in the message: every machine that shows the session draws it from that
//! text, and nothing else crosses between machines.
//!
//! The Markdown view parses a small piece on the main thread, so the parser only notes the block
//! (its kind, its source, whether its fence ended). A diagram is drawn where the block is
//! drawn, on a background task, and kept by source and colours in [`Diagrams`]: a piece parsed
//! again, a reply that ends or a frame drawn again reads it, and only a new source or a theme
//! that changes draws again. The parser reads nothing that changes, so a theme or the end of a
//! reply parses nothing again.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use gpui_design_system::theme::target_palette;
use gpui_design_system::{Chart, ChartTable, DrawnBlock, Toast, toast};
use gpui_kit::base::text::{
    MarkdownExtensions, MarkdownNode, MarkdownParseContext, MarkdownPlugin, markdown_ast,
};
use gpui_kit::{
    App, AppContext as _, ClipboardItem, EntityId, Global, Image, ImageFormat, InteractiveElement,
    IntoElement, ObjectFit, ParentElement, StatefulInteractiveElement as _, Styled,
    StyledImage as _, TestSupportExt as _, WeakEntity, Window, img, px,
};

use crate::chart::{self, Type};
use crate::diagram::{self, Colours};
use crate::session::{COPIED, SessionPage};

/// The name of the nodes the plugin makes.
const NAME: &str = "drawn-block";
/// What a block still arriving, or still being drawn, says under its source.
pub const ARRIVING: &str = "Drawn when complete";
/// The tallest a diagram's card is in the conversation; a taller diagram scrolls in it, and Open
/// larger shows it whole.
pub const TALLEST: f32 = 480.;
/// The smallest part of its own size a diagram is drawn at in the conversation: its text (13 px,
/// `diagram::Colours::site_config`) no smaller than the code text of the message (12 px,
/// `session::markdown_style`).
pub const READABLE: f32 = 12. / 13.;
/// How many sources [`Diagrams`] keeps the drawing of.
const KEPT: usize = 64;

/// A kind of fenced block the window draws.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Diagram,
    Chart,
}

impl Kind {
    fn of(lang: &str) -> Option<Self> {
        if lang.eq_ignore_ascii_case("mermaid") {
            return Some(Self::Diagram);
        }
        lang.eq_ignore_ascii_case("chart").then_some(Self::Chart)
    }
}

/// Whether `text` may hold a block the window draws: the plugin is given only to such a piece,
/// so that the others are never parsed again for it.
pub fn may_draw(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    ["```mermaid", "~~~mermaid", "```chart", "~~~chart"]
        .iter()
        .any(|fence| lower.contains(fence))
}

/// A block, as the parser noted it.
struct Noted {
    kind: Kind,
    source: String,
    /// Its fence ended: closed by its marks, or by the end of its list item or quote.
    ended: bool,
}

/// The plugin of one Markdown piece of the conversation: whether its end is still arriving, and
/// the page whose picture viewer Open larger opens.
pub struct DrawnBlocks {
    arriving: bool,
    page: WeakEntity<SessionPage>,
}

impl DrawnBlocks {
    /// The extensions of a Markdown piece of the conversation. The parser reads nothing of the
    /// plugin, so its revision never changes: equal extensions given on each frame parse nothing
    /// again.
    pub fn extensions(arriving: bool, page: WeakEntity<SessionPage>) -> MarkdownExtensions {
        MarkdownExtensions::default()
            .parser_revision(1)
            .plugin(Self { arriving, page })
    }
}

/// Whether a fence, as written in `source`, ends with a run of its opening's mark at least as
/// long.
pub(crate) fn closed(source: &str) -> bool {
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
        // Text after the block ended it, whatever ended it: its marks, or its list item or quote.
        let followed = node.position().is_some_and(|at| {
            cx.source()
                .get(at.end.offset..)
                .is_some_and(|rest| !rest.trim().is_empty())
        });
        let noted = Noted {
            kind,
            source: code.value.clone(),
            ended: followed || closed(written),
        };
        Some(
            MarkdownNode::new(NAME, noted)
                .text(code.value.clone())
                .markdown(written.to_owned()),
        )
    }

    fn render(&self, node: &MarkdownNode, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let at = node.source_range().map_or(0, |range| range.start);
        let Some(noted) = node.data::<Noted>() else {
            return gpui_kit::div().into_any_element();
        };
        // A fence still open in a reply still arriving waits; a fence a finished reply never
        // closed ends with the reply, and is drawn as it is.
        let waits = self.arriving && !noted.ended;
        if noted.kind == Kind::Chart {
            return chart_block(at, &noted.source, waits).into_any_element();
        }
        let looked = match waits {
            true => Looked::Pending,
            false => look_up(&noted.source, Some(window.current_view()), cx),
        };
        let source = noted.source.clone();
        let id = format!("diagram-{at}");
        let meta = match &looked {
            Looked::Drawn(drawn) => format!("mermaid · {}", drawn.kind),
            _ => "mermaid".to_owned(),
        };
        let copied = source.clone();
        let block = DrawnBlock::new(id.clone(), "Diagram", source.clone())
            .meta(meta)
            .faces(("diagram", "Diagram"), ("source", "Source"))
            .on_copy(move |_, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
                toast(Toast::success(COPIED), cx);
            });
        match looked {
            Looked::Pending => block.arriving(ARRIVING),
            Looked::Failed(why) => block.failed(format!("This diagram could not be drawn: {why}.")),
            Looked::Drawn(drawn) => {
                // Its width fits the card down to the readable scale, its height follows; past
                // that, and past the card's most, it scrolls in the card as a long code block does.
                let picture = gpui_kit::div()
                    .id(format!("{id}-view"))
                    .max_w_full()
                    .max_h(px(TALLEST))
                    .overflow_scroll()
                    .child(
                        gpui_kit::div()
                            .id(format!("{id}-picture"))
                            .w(px(drawn.width))
                            .max_w_full()
                            .min_w(px(drawn.width * READABLE))
                            .aspect_ratio(drawn.width / drawn.height)
                            .child(
                                img(drawn.image.clone())
                                    .size_full()
                                    .object_fit(ObjectFit::Contain),
                            )
                            .test_support(),
                    )
                    .test_support();
                let face = DrawnBlock::source_face(id.clone(), source);
                let page = self.page.clone();
                let image = drawn.image.clone();
                block.drawn(picture, face).on_open(move |_, cx| {
                    if let Some(page) = page.upgrade() {
                        let viewer = page.read(cx).picture_viewer().clone();
                        viewer.update(cx, |viewer, cx| viewer.show(vec![image.clone()], 0, cx));
                    }
                })
            }
        }
        .into_any_element()
    }
}

/// The card of a chart fence: read where it is drawn, since reading it is cheap, and drawn by the
/// kit.
fn chart_block(at: usize, source: &str, waits: bool) -> DrawnBlock {
    let id = format!("chart-{at}");
    let read = (!waits).then(|| chart::read(source));
    let (title, meta) = match &read {
        Some(Ok(chart)) => (
            chart.title.clone().unwrap_or_else(|| "Chart".to_owned()),
            format!("chart · {}", chart.kind.name()),
        ),
        _ => ("Chart".to_owned(), "chart".to_owned()),
    };
    // Drawn, the table is what is copied; otherwise the source shown.
    let copied = match &read {
        Some(Ok(chart)) => chart.data.text(),
        _ => source.to_owned(),
    };
    let block = DrawnBlock::new(id.clone(), title, source.to_owned())
        .meta(meta)
        .faces(("chart", "Chart"), ("table", "Table"))
        .on_copy(move |_, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
            toast(Toast::success(COPIED), cx);
        });
    match read {
        None => block.arriving(ARRIVING),
        Some(Err(why)) => block.failed(format!("This chart could not be drawn: {why}.")),
        Some(Ok(chart)) => {
            let drawing = match chart.kind {
                Type::Bar => Chart::bar(id.clone(), chart.data.clone()),
                Type::Line => Chart::line(id.clone(), chart.data.clone()),
            };
            block
                .copies("Copy the table")
                .drawn(drawing, ChartTable::new(id, chart.data))
        }
    }
}

/// A diagram drawn, ready to show.
pub struct Drawn {
    image: Arc<Image>,
    width: f32,
    height: f32,
    kind: &'static str,
}

/// What [`look_up`] found for a source.
pub enum Looked {
    /// Being drawn: it shows its source until then.
    Pending,
    Drawn(Arc<Drawn>),
    Failed(String),
}

/// The drawing of one source, in the colours it was drawn in.
struct Entry {
    drawn: Option<(Colours, Result<Arc<Drawn>, String>)>,
    /// The colours a drawing is being made in.
    pending: Option<Colours>,
    /// The views that showed it while it was being drawn, told when it is.
    waiting: Vec<EntityId>,
}

/// The diagrams of the window, by source, each in the last colours it was drawn in: a frame, a
/// parse or a session opened again reads them, and only a new source or new colours draw one.
#[derive(Default)]
pub struct Diagrams {
    entries: HashMap<String, Entry>,
    /// The sources from the oldest used to the last, to forget the oldest past [`KEPT`].
    order: VecDeque<String>,
    /// How many drawings were made.
    renders: usize,
    /// The window's face, read once from its text system, which the drawings measure text with.
    face: Option<Arc<diagram::Face>>,
}

impl Global for Diagrams {}

impl Diagrams {
    /// How many drawings were made so far in this window.
    pub fn renders(cx: &App) -> usize {
        cx.try_global::<Self>()
            .map_or(0, |diagrams| diagrams.renders)
    }

    /// The size in points `source` was drawn at, once it is.
    pub fn size_of(source: &str, cx: &App) -> Option<(f32, f32)> {
        let entry = cx.try_global::<Self>()?.entries.get(source)?;
        match &entry.drawn {
            Some((_, Ok(drawn))) => Some((drawn.width, drawn.height)),
            _ => None,
        }
    }
}

/// The diagram of `source` in the window's colours. Not drawn yet in them, it is drawn on a
/// background task, and `view` is told when it is; meanwhile it is the drawing in the colours
/// before, if there is one (a theme that changes keeps the diagram in sight), or [`Looked::Pending`].
pub fn look_up(source: &str, view: Option<EntityId>, cx: &mut App) -> Looked {
    let colours = Colours::of(&target_palette(cx));
    if cx.default_global::<Diagrams>().face.is_none() {
        let face = Arc::new(diagram::Face::of_window(cx));
        cx.global_mut::<Diagrams>().face = Some(face);
    }
    let diagrams = cx.global_mut::<Diagrams>();
    let face = diagrams.face.clone();
    diagrams.order.retain(|kept| kept != source);
    diagrams.order.push_back(source.to_owned());
    while diagrams.order.len() > KEPT {
        if let Some(oldest) = diagrams.order.pop_front() {
            diagrams.entries.remove(&oldest);
        }
    }
    let entry = diagrams
        .entries
        .entry(source.to_owned())
        .or_insert_with(|| Entry {
            drawn: None,
            pending: None,
            waiting: Vec::new(),
        });
    let current = entry.drawn.as_ref().filter(|(drawn, _)| *drawn == colours);
    let start = current.is_none() && entry.pending.as_ref() != Some(&colours);
    if current.is_none() {
        entry.waiting.extend(view);
    }
    let looked = match &entry.drawn {
        Some((_, Ok(drawn))) => Looked::Drawn(drawn.clone()),
        Some((_, Err(why))) if current.is_some() => Looked::Failed(why.clone()),
        _ => Looked::Pending,
    };
    if start {
        entry.pending = Some(colours.clone());
        let source = source.to_owned();
        let task = cx.background_spawn({
            let (source, colours) = (source.clone(), colours.clone());
            async move { diagram::draw_within(&source, &colours, face, diagram::MOST_TIME) }
        });
        cx.spawn(async move |cx| {
            let result = task.await;
            cx.update(|cx| finish(source, colours, result, cx));
        })
        .detach();
    }
    looked
}

/// A drawing made: kept, and the views that waited for it told.
fn finish(
    source: String,
    colours: Colours,
    result: Result<diagram::Diagram, String>,
    cx: &mut App,
) {
    let diagrams = cx.default_global::<Diagrams>();
    let Some(entry) = diagrams.entries.get_mut(&source) else {
        return;
    };
    // The colours changed again while it was drawn: the drawing in the new ones is on its way.
    if entry.pending.as_ref() != Some(&colours) {
        return;
    }
    entry.pending = None;
    let drawn = result.map(|drawn| {
        Arc::new(Drawn {
            image: Arc::new(Image::from_bytes(ImageFormat::Svg, drawn.svg)),
            width: drawn.width,
            height: drawn.height,
            kind: drawn.kind,
        })
    });
    entry.drawn = Some((colours, drawn));
    let waiting = std::mem::take(&mut entry.waiting);
    diagrams.renders += 1;
    for view in waiting {
        cx.notify(view);
    }
}

#[cfg(test)]
mod tests {
    use super::{Kind, closed, may_draw};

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

    #[test]
    fn mermaid_is_known_whatever_its_case() {
        assert_eq!(Kind::of("Mermaid"), Some(Kind::Diagram));
        assert_eq!(Kind::of("MERMAID"), Some(Kind::Diagram));
        assert_eq!(Kind::of("mermaidx"), None);
        assert!(may_draw("Here:\n\n```Mermaid\nA\n```"));
        assert!(!may_draw("```rust\nfn main() {}\n```"));
    }

    #[test]
    fn chart_is_known_whatever_its_case() {
        assert_eq!(Kind::of("chart"), Some(Kind::Chart));
        assert_eq!(Kind::of("Chart"), Some(Kind::Chart));
        assert_eq!(Kind::of("charts"), None);
        assert!(may_draw("Here:\n\n```CHART\n{}\n```"));
        assert!(may_draw("~~~chart\n{}\n~~~"));
    }
}

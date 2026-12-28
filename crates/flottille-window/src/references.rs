//! The links of a document to a ticket or a pull request (`#12`, `site#31`): their words in the
//! fixed-width face, underlined, as the prototype of the documents draws them.

use flottille_core::document::reading;
use gpui_design_system::color::mix;
use gpui_design_system::{Type as _, hoverable, palette};
use gpui_kit::base::markdown_ast as mdast;
use gpui_kit::base::{InlineElement, InlineRenderContext, MarkdownNode, MarkdownParseContext};
use gpui_kit::{
    App, InteractiveElement as _, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use crate::a11y::Told as _;

/// The name of the Markdown node of a reference.
const REFERENCE: &str = "flottille-reference";

/// A reference, as the Markdown view parsed it.
#[derive(Clone)]
struct Reference {
    words: SharedString,
    url: String,
    /// Where it is written in its block, which keys it.
    at: usize,
}

/// The Markdown plugin that draws the references.
pub struct References;

impl gpui_kit::base::MarkdownPlugin for References {
    fn name(&self) -> &str {
        REFERENCE
    }

    fn parse(&self, node: &mdast::Node, _: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        let mdast::Node::Link(link) = node else {
            return None;
        };
        let [mdast::Node::Text(words)] = link.children.as_slice() else {
            return None;
        };
        if !reading::is_reference(&words.value) {
            return None;
        }
        let reference = Reference {
            words: words.value.clone().into(),
            url: link.url.clone(),
            at: link.position.as_ref().map_or(0, |at| at.start.offset),
        };
        let written = format!("[{}]({})", words.value, link.url);
        Some(
            MarkdownNode::new(REFERENCE, reference)
                .text(words.value.clone())
                .markdown(written),
        )
    }

    fn render_inline(
        &self,
        node: &MarkdownNode,
        context: &InlineRenderContext,
        _: &mut Window,
        cx: &mut App,
    ) -> Option<InlineElement> {
        let reference = node.data::<Reference>()?.clone();
        let p = palette(cx);
        let size = f32::from(context.font_size()) * 0.88;
        let url = reference.url;
        let drawn = hoverable(
            div()
                .id(SharedString::from(format!("reference-{}", reference.at)))
                .mono(size)
                // On the line of the words around it: its own box stands lower.
                .relative()
                .top(px(size * -0.2))
                .border_b_1()
                .cursor_pointer()
                .aria_label(format!("Open {}", reference.words))
                .presses(move |_, _, cx| crate::tunnels::open_markdown_link(&url, cx))
                .child(reference.words),
            move |d, t| {
                d.text_color(mix(p.text, p.run, t))
                    .border_color(mix(p.faint, p.run, t))
            },
        );
        Some(InlineElement::new(drawn))
    }
}

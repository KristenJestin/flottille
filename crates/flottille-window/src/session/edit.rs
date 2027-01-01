//! The lines of an edit, as its step and the change beside the talk draw them: what is removed and
//! what is added, built only where it is in sight.

use crate::a11y::Told as _;
use crate::design::{self, Scale as _};
use std::ops::Range;
use std::sync::Arc;

use gpui_design_system::{TextStep, palette, space, tipped_when_cut};
use gpui_kit::{
    App, ElementId, HighlightStyle, InteractiveElement as _, IntoElement, ParentElement as _,
    RenderOnce, SharedString, Styled as _, StyledText, TestSupportExt as _, Window, div, px,
};

use crate::conversation::{DiffLine, counts};
use crate::highlight::{self, Lang};
use crate::sight::in_sight;

/// How many lines are built together: a longer edit is built by pieces, those in sight alone.
const PIECE: usize = 40;

/// How long the sign of a line is, the space after it included.
const SIGN: usize = 2;

/// An edit ready to be drawn: its text is made once, not each time its row is.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Edit {
    lines: Arc<[DiffLine]>,
    /// What its file is written in, when it is a language that is coloured.
    lang: Option<Lang>,
    /// Each line after its sign, for who reads it whole.
    text: SharedString,
    pub(super) added: usize,
    pub(super) removed: usize,
}

impl Edit {
    /// An edit of the file at `path`.
    pub(super) fn new(lines: Arc<[DiffLine]>, path: &str) -> Self {
        let (added, removed) = counts(&lines);
        let text = lines.iter().map(signed).collect::<Vec<_>>().join("\n");
        let lang = path.rsplit_once('.').and_then(|(_, end)| Lang::of(end));
        Self {
            lines,
            lang,
            text: text.into(),
            added,
            removed,
        }
    }

    /// Its lines: the block is `<id>-lines`, each line `<id>-line-<n>`.
    pub(super) fn drawn(&self, id: &str) -> impl IntoElement + use<> {
        let count = self.lines.len();
        let piece = |range: Range<usize>| Piece {
            id: id.to_owned(),
            lines: self.lines.clone(),
            lang: self.lang,
            range,
        };
        let block = div()
            .id(ElementId::Name(format!("{id}-lines").into()))
            .reads(self.text.clone())
            .w_full()
            .py(space::SM);
        match count <= PIECE {
            true => block.child(piece(0..count)),
            false => block.children((0..count).step_by(PIECE).map(|from| {
                let range = from..count.min(from + PIECE);
                let tall = px(design::line_of(TextStep::Code)) * range.len() as f32;
                in_sight(
                    ElementId::Name(format!("{id}-piece-{from}").into()),
                    piece(range),
                )
                .tall(tall)
            })),
        }
        .test_support()
    }
}

/// A line of an edit after its sign.
fn signed(line: &DiffLine) -> String {
    match line {
        DiffLine::Removed(text) => format!("- {text}"),
        DiffLine::Added(text) => format!("+ {text}"),
    }
}

/// Some lines of an edit, built as they are laid out.
#[derive(IntoElement)]
struct Piece {
    id: String,
    lines: Arc<[DiffLine]>,
    lang: Option<Lang>,
    range: Range<usize>,
}

impl RenderOnce for Piece {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = palette(cx);
        let Self {
            id,
            lines,
            lang,
            range,
        } = self;
        let from = range.start;
        // Its code, without the signs: where each line starts in it says which colours are its own.
        let code = lines[range.clone()]
            .iter()
            .map(|line| match line {
                DiffLine::Removed(text) | DiffLine::Added(text) => text.as_str(),
            })
            .collect::<Vec<_>>()
            .join("\n");
        let (colours, fading) = match lang {
            Some(lang) => highlight::lines(lang, code.into(), p.text, window.current_view(), cx),
            None => (Vec::new(), false),
        };
        if fading {
            window.request_animation_frame();
        }
        let mut start = 0;
        let rows: Vec<_> = lines[range]
            .iter()
            .enumerate()
            .map(|(n, line)| {
                let (ground, sign) = match line {
                    DiffLine::Removed(_) => (p.del, p.fail),
                    DiffLine::Added(_) => (p.add, p.ok),
                };
                let text = SharedString::from(signed(line));
                let ink = |ink| HighlightStyle {
                    color: Some(ink),
                    ..Default::default()
                };
                let end = start + text.len() - SIGN;
                // A text over several lines colours each of them.
                let inside = (colours.iter()).filter_map(|(range, colour)| {
                    let (first, last) = (range.start.max(start), range.end.min(end));
                    (first < last)
                        .then(|| (first - start + SIGN..last - start + SIGN, ink(*colour)))
                });
                let inks: Vec<_> = std::iter::once((0..1, ink(sign))).chain(inside).collect();
                start = end + 1;
                tipped_when_cut(
                    div()
                        .id(ElementId::Name(format!("{id}-line-{}", from + n).into()))
                        .h(px(design::line_of(TextStep::Code)))
                        .px(space::LG)
                        .bg(ground)
                        .text_color(p.text)
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(StyledText::new(text.clone()).with_highlights(inks)),
                    text,
                    window,
                    cx,
                )
            })
            .collect();
        div().w_full().mono_code().children(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_edit_is_read_whole_with_its_signs_and_its_counts() {
        let edit = Edit::new(
            [
                DiffLine::Removed("a".into()),
                DiffLine::Added("b".into()),
                DiffLine::Added("c".into()),
            ]
            .into(),
            "src/a.rs",
        );
        assert_eq!(edit.lang, Some(Lang::Rust));
        assert_eq!(edit.text, "- a\n+ b\n+ c");
        assert_eq!((edit.added, edit.removed), (2, 1));
    }
}

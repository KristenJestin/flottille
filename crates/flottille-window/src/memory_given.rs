//! What an agent was given of the memory, drawn under its line in a conversation: the list is
//! every client's ([`flottille_protocol::memory_given`]).

use crate::design::Scale as _;
use gpui_design_system::{Palette, Type as _, space};
use gpui_kit::{
    HighlightStyle, IntoElement, ParentElement as _, SharedString, Styled as _, StyledText, div,
};

pub use flottille_protocol::memory_given::{Line, OF_A_BOT, lines, plain};

/// The list drawn: each part's heading, its memories under it, their kind and date in grey.
pub fn drawn(lines: Vec<Line>, p: Palette) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(space::XS)
        .text_interface()
        .whitespace_normal()
        .children(lines.into_iter().map(|line| {
            match line {
                Line::Part(text) => div()
                    .pt(space::XS)
                    .semibold()
                    .text_color(p.mute)
                    .child(SharedString::from(text)),
                Line::More(text) => div()
                    .pl(space::LG)
                    .text_color(p.faint)
                    .child(SharedString::from(text)),
                Line::Memory { text, about } => {
                    let start = text.len();
                    let whole = match about.is_empty() {
                        true => text,
                        false => format!("{text}  {about}"),
                    };
                    let grey = HighlightStyle {
                        color: Some(p.faint),
                        ..Default::default()
                    };
                    let end = whole.len();
                    div()
                        .flex()
                        .gap(space::SM)
                        .text_color(p.text)
                        .child(div().flex_none().text_color(p.faint).child("•"))
                        .child(
                            div().flex_1().min_w_0().child(
                                StyledText::new(whole)
                                    .with_highlights((start < end).then_some((start..end, grey))),
                            ),
                        )
                }
            }
        }))
}

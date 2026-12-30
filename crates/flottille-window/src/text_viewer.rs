//! A pasted text of the conversation read (#848): the file a large paste became, opened by the
//! click on its chip in the large modal, read-only, in the mono face, line by line.
//!
//! One viewer is held by the session's page and drawn once, at the end of it: the modal takes no
//! room where it is drawn. A chip's click calls [`TextViewer::show`].

use gpui_design_system::{Button, palette, space};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, ElementId, InteractiveElement, IntoElement, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt as _, Window, div, px,
};

use crate::a11y::Told as _;
use crate::design::{Scale as _, radius};

/// The lines drawn: a text of a million lines is not a million rows. What follows is counted.
const MAX_LINES: usize = 2_000;
/// The bytes drawn, whatever the lines: a single line of a mebibyte is not laid out whole. Each
/// "Show more" draws as many lines and bytes again.
const MAX_BYTES: usize = 256 * 1024;

pub struct TextViewer {
    name: String,
    text: String,
    /// Its window is as tall as the text, up to the page's.
    fits: bool,
    /// How many times what is drawn at first is drawn now.
    parts: usize,
    lines: Vec<SharedString>,
    /// How many lines the text has, those not drawn included.
    total: usize,
    /// Lines were cut at [`MAX_BYTES`].
    cut: bool,
    bytes: usize,
    open: bool,
}

impl TextViewer {
    pub fn new() -> Self {
        Self {
            name: String::new(),
            text: String::new(),
            fits: false,
            parts: 1,
            lines: Vec::new(),
            total: 0,
            cut: false,
            bytes: 0,
            open: false,
        }
    }

    /// Opens `text`. What it showed last stays in it while it fades out.
    pub fn show(&mut self, name: &str, text: &str, cx: &mut Context<Self>) {
        self.fits = false;
        self.parts = 1;
        self.read(name, text);
        self.open = true;
        cx.notify();
    }

    /// [`TextViewer::show`], in a window as tall as `text`.
    pub fn show_fitting(&mut self, name: &str, text: &str, cx: &mut Context<Self>) {
        self.show(name, text, cx);
        self.fits = true;
    }

    /// Draws as much again of a text longer than what is drawn.
    pub fn show_more(&mut self, cx: &mut Context<Self>) {
        self.parts += 1;
        let (name, text) = (self.name.clone(), std::mem::take(&mut self.text));
        self.read(&name, &text);
        cx.notify();
    }

    /// Whether its text holds `words`, drawn or not.
    pub fn holds(&self, words: &str) -> bool {
        self.text.contains(words)
    }

    /// Whether some of the text is not drawn.
    pub fn has_more(&self) -> bool {
        self.cut || self.total > self.lines.len()
    }

    fn read(&mut self, name: &str, text: &str) {
        self.name = name.to_owned();
        self.text = text.to_owned();
        self.bytes = text.len();
        self.total = text.lines().count();
        // An empty line keeps its height: a row with no text has none.
        let mut room = MAX_BYTES * self.parts;
        self.cut = false;
        self.lines = Vec::new();
        for line in text.lines().take(MAX_LINES * self.parts) {
            if room == 0 {
                self.cut = true;
                break;
            }
            let mut end = line.len().min(room);
            while !line.is_char_boundary(end) {
                end -= 1;
            }
            // No whole character fits: the cut is reached, and the rest is not drawn as empty rows.
            if end == 0 && !line.is_empty() {
                self.cut = true;
                break;
            }
            self.cut |= end < line.len();
            room -= end;
            let line = &line[..end];
            self.lines.push(SharedString::from(
                if line.is_empty() { " " } else { line }.to_owned(),
            ));
            // A line cut short ends the text drawn: a line after it would not follow it.
            if self.cut {
                break;
            }
        }
    }

    /// The modal's sentence: how long the text is, and what of it is not drawn.
    fn sentence(&self) -> String {
        let mut sentence = format!(
            "{} line{} · {}",
            self.total,
            if self.total == 1 { "" } else { "s" },
            crate::tokens::size(self.bytes)
        );
        if self.cut {
            sentence.push_str(&format!(
                " · the first {} are shown",
                crate::tokens::size(MAX_BYTES * self.parts)
            ));
        } else if self.total > self.lines.len() {
            sentence.push_str(&format!(" · the first {} are shown", self.lines.len()));
        }
        sentence
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.open = false;
        cx.notify();
    }

    /// Whether it is open.
    pub fn is_open(&self) -> bool {
        self.open
    }
}

impl Default for TextViewer {
    fn default() -> Self {
        Self::new()
    }
}

impl Render for TextViewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let viewer = cx.entity().downgrade();
        let sentence = self.sentence();
        let more = self.has_more().then(|| {
            let viewer = viewer.clone();
            Button::quiet("pasted-text-more", "Show more").on_click(move |_, _, cx| {
                viewer.update(cx, |viewer, cx| viewer.show_more(cx)).ok();
            })
        });
        let modal = crate::dialogs::modal(
            "pasted-text-modal",
            SharedString::from(self.name.clone()),
            self.open,
            cx,
        )
        .sentence(sentence)
        .map(|modal| match self.fits {
            true => modal.fitting(),
            false => modal.large(),
        })
        .takes_focus()
        .on_close(move |_, cx| {
            viewer.update(cx, |viewer, cx| viewer.close(cx)).ok();
        });
        if self.lines.is_empty() {
            return modal;
        }
        modal.child(
            div()
                .id("pasted-text-body")
                .map(|d| match self.fits {
                    // What the window leaves under the header, less the modal's own margins.
                    true => d
                        .min_w(px(560.))
                        .max_h(window.viewport_size().height - px(200.)),
                    false => d.flex_1().min_h_0(),
                })
                .overflow_y_scroll()
                .py(space::SM)
                .px(space::MD)
                .rounded(radius::CONTROL)
                .bg(p.field)
                .border_1()
                .border_color(p.field_line)
                .children(self.lines.iter().enumerate().map(|(n, line)| {
                    div()
                        .id(ElementId::Name(format!("pasted-text-line-{n}").into()))
                        .mono_code()
                        .text_color(p.text)
                        .reads(line.clone())
                        .child(line.clone())
                        .test_support()
                }))
                .children(more),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_single_line_of_a_mebibyte_is_drawn_cut_and_the_sentence_says_so() {
        let mut viewer = TextViewer::new();
        viewer.read("pasted-text.txt", &"x".repeat(1024 * 1024));
        let drawn: usize = viewer.lines.iter().map(|line| line.len()).sum();
        assert!(drawn <= 256 * 1024, "{drawn} characters drawn");
        assert!(drawn > 0);
        assert_eq!(
            viewer.sentence(),
            "1 line · 1.0 MiB · the first 256 KiB are shown"
        );
    }

    #[test]
    fn a_cut_one_to_three_bytes_before_a_multi_byte_character_draws_no_empty_row() {
        for character in ["é", "€", "🙂"] {
            for room in 1..character.len() {
                let mut viewer = TextViewer::new();
                let text = format!("{}\n{character}b\nz\nz\n", "a".repeat(MAX_BYTES - room));
                viewer.read("pasted-text.txt", &text);
                assert_eq!(
                    viewer.lines.len(),
                    1,
                    "{room} byte(s) left before {character:?}: the rows drawn"
                );
                assert!(viewer.cut);
            }
        }
    }

    #[test]
    fn a_line_cut_by_the_cap_is_the_last_line_drawn() {
        let mut viewer = TextViewer::new();
        viewer.read(
            "pasted-text.txt",
            &format!("{}\nshort\n", "a".repeat(MAX_BYTES + 10)),
        );
        assert_eq!(viewer.lines.len(), 1);
        assert!(viewer.cut);
    }

    #[test]
    fn a_line_cut_inside_a_character_is_the_last_line_drawn() {
        let mut viewer = TextViewer::new();
        let text = format!("{}é tail\nshort\n", "a".repeat(MAX_BYTES - 1));
        viewer.read("pasted-text.txt", &text);
        assert_eq!(viewer.lines.len(), 1, "the rows drawn after a cut line");
        assert!(viewer.cut);
    }

    #[test]
    fn show_more_draws_the_rest() {
        let mut viewer = TextViewer::new();
        let text = "line\n".repeat(MAX_LINES + 5);
        viewer.read("request", &text);
        assert!(viewer.has_more());
        viewer.parts = 2;
        viewer.read("request", &text);
        assert_eq!(viewer.lines.len(), MAX_LINES + 5);
        assert!(!viewer.has_more());
    }

    #[test]
    fn a_text_drawn_whole_says_its_size_only() {
        let mut viewer = TextViewer::new();
        viewer.read("pasted-text.txt", "one\ntwo\n");
        assert_eq!(viewer.lines.len(), 2);
        assert_eq!(viewer.sentence(), "2 lines · 8 B");
    }
}

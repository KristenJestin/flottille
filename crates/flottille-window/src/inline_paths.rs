//! The paths of files an agent writes in its message (`docs/tools.md`, "A path in the message"),
//! made links where they are written. The daemon checks each one when the message ends and says
//! those that lead to a file or a folder of the session's place (`agent.path_shown`); the window
//! finds them again with the same reading of the same text (`flottille_core::written_paths`) and
//! draws each one it said as a link, nothing else. A click opens it with the system's default
//! handler as a link opens: a file of this machine where it is, a folder in the file manager, a
//! file of another machine through the copy that machine sends (`crate::shown_files`), the very
//! way a picture of it opens, a folder of another machine in that machine's folder picker. A path
//! the daemon did not say stays text.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use gpui_design_system::color::mix;
use gpui_design_system::{Type as _, palette, pressable, selectable, space};
use gpui_kit::base::markdown_ast as mdast;
use gpui_kit::base::{InlineElement, InlineRenderContext, MarkdownNode, MarkdownParseContext};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement,
    Styled, Window, div, px,
};

use crate::conversation::ShownPath;

/// The name of the Markdown node of a path made a link.
pub const LINK: &str = "flottille-path";
/// Where the links the window makes of the paths lead, followed by where the path is written in
/// the piece, whether the agent wrote a Markdown link (`l`) or a path alone (`p`), and the path:
/// only its own plugin reads it.
const DESTINATION: &str = "flottille-path:";

/// The paths of one conversation the daemon said, shared by its page, which learns them, and the
/// Markdown views of its replies, which draw them.
#[derive(Clone, Default)]
pub struct Paths(Arc<Mutex<Held>>);

#[derive(Default)]
struct Held {
    said: HashMap<String, ShownPath>,
    /// The files of another machine whose copy is being fetched, by the event that said them.
    fetching: HashSet<u64>,
}

impl Paths {
    /// The paths the conversation said: the sources said since the last look, whose replies are
    /// drawn again with them.
    pub fn said(&self, paths: &HashMap<String, ShownPath>) -> Vec<String> {
        let mut held = self.0.lock().unwrap();
        let new: Vec<String> = paths
            .iter()
            .filter(|(src, path)| held.said.get(*src) != Some(path))
            .map(|(src, _)| src.clone())
            .collect();
        for src in &new {
            held.said.insert(src.clone(), paths[src].clone());
        }
        new
    }

    fn get(&self, src: &str) -> Option<ShownPath> {
        self.0.lock().unwrap().said.get(src).cloned()
    }

    fn fetching(&self, seq: u64) -> bool {
        self.0.lock().unwrap().fetching.contains(&seq)
    }

    /// `piece` with each path the daemon said written as a link the plugin draws; none when it
    /// writes none.
    pub fn linked(&self, piece: &str) -> Option<String> {
        if !piece.contains(['/', '~']) {
            return None;
        }
        let held = self.0.lock().unwrap();
        if held.said.is_empty() {
            return None;
        }
        let found: Vec<_> = flottille_core::written_paths::written(piece)
            .into_iter()
            .filter(|written| held.said.contains_key(&written.source))
            .collect();
        if found.is_empty() {
            return None;
        }
        let mut linked = piece.to_owned();
        for written in found.iter().rev() {
            let (inner, kind) = match (&written.label, written.code) {
                (Some(label), _) => (piece[label.clone()].to_owned(), 'l'),
                (None, true) => (piece[written.range.clone()].to_owned(), 'p'),
                (None, false) => (escaped(&written.source), 'p'),
            };
            linked.replace_range(
                written.range.clone(),
                &format!(
                    "[{inner}](<{DESTINATION}{}:{kind}:{}>)",
                    written.range.start,
                    encoded(&written.source)
                ),
            );
        }
        Some(linked)
    }
}

/// `text` as the text of a Markdown link that reads as it: its punctuation escaped, but for what
/// a path holds anywhere.
fn escaped(text: &str) -> String {
    text.chars().fold(String::new(), |mut out, c| {
        if c.is_ascii_punctuation() && !matches!(c, '/' | '.' | '-' | ':') {
            out.push('\\');
        }
        out.push(c);
        out
    })
}

/// What a destination between `<` and `>` may not hold as it is, or would read otherwise: written
/// `%xx`, and read back by [`decoded`].
const KEPT: &[char] = &['%', '<', '>', '\\', '&', '\n', '\r'];

fn encoded(source: &str) -> String {
    source.chars().fold(String::new(), |mut out, c| {
        match KEPT.contains(&c) {
            true => out.push_str(&format!("%{:02X}", c as u32)),
            false => out.push(c),
        }
        out
    })
}

fn decoded(text: &str) -> Option<String> {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('%') {
        out.push_str(&rest[..at]);
        let code = u8::from_str_radix(rest.get(at + 1..at + 3)?, 16).ok()?;
        out.push(char::from(code));
        rest = &rest[at + 3..];
    }
    out.push_str(rest);
    Some(out)
}

/// A path made a link, as the Markdown view parsed it.
#[derive(Clone)]
struct Written {
    /// The path as the message wrote it: what the daemon said it by.
    src: String,
    /// What the link reads: the path, or a Markdown link's label.
    text: String,
    code: bool,
    /// Where it is written in the piece as the agent wrote it: what keys its link.
    at: usize,
}

/// The Markdown plugin that draws the paths made links (`Paths::linked`).
pub struct PathLinks(pub Paths);

impl gpui_kit::base::MarkdownPlugin for PathLinks {
    fn name(&self) -> &str {
        LINK
    }

    fn parse(&self, node: &mdast::Node, _: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        let mdast::Node::Link(link) = node else {
            return None;
        };
        let (at, rest) = link.url.strip_prefix(DESTINATION)?.split_once(':')?;
        let at = at.parse().ok()?;
        let (kind, src) = rest.split_once(':')?;
        let src = decoded(src)?;
        let is_link = kind == "l";
        fn text_of(nodes: &[mdast::Node]) -> String {
            nodes
                .iter()
                .map(|node| match node {
                    mdast::Node::Text(text) => text.value.clone(),
                    mdast::Node::InlineCode(code) => code.value.clone(),
                    node => node.children().map(|c| text_of(c)).unwrap_or_default(),
                })
                .collect()
        }
        let code = matches!(link.children.as_slice(), [mdast::Node::InlineCode(_)]);
        let text = match (is_link, code) {
            (false, true) => text_of(&link.children).trim().to_owned(),
            _ => text_of(&link.children),
        };
        // Copied, it gives back what the agent wrote.
        let written = match (is_link, code) {
            (true, true) => format!("[`{text}`]({src})"),
            (true, false) => format!("[{text}]({src})"),
            (false, true) => format!("`{src}`"),
            (false, false) => src.clone(),
        };
        Some(
            MarkdownNode::new(
                LINK,
                Written {
                    src,
                    text: text.clone(),
                    code,
                    at,
                },
            )
            .text(text)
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
        let written = node.data::<Written>()?.clone();
        let path = self.0.get(&written.src)?;
        Some(InlineElement::new(link(
            &self.0,
            &written,
            path,
            f32::from(context.font_size()),
            cx,
        )))
    }
}

/// The link of a path: its ink fades on hover and press (`HOVER`, `PRESS`), and to the faint ink
/// while the copy of a file of another machine is fetched (`PANEL`), back once it opens.
fn link(
    paths: &Paths,
    written: &Written,
    path: ShownPath,
    size: f32,
    cx: &App,
) -> impl IntoElement {
    let p = palette(cx);
    let id = format!("path-{}-{}", written.src, written.at);
    let fetching = paths.fetching(path.link.seq);
    let label = match (path.folder, path.program) {
        (true, _) => format!("Open the folder {}", written.src),
        (false, true) => format!("Show {} in its folder", written.src),
        (false, false) => format!("Open the file {}", written.src),
    };
    let text = SharedString::from(written.text.clone());
    let code = written.code;
    let paths = paths.clone();
    pressable(
        div()
            .id(SharedString::from(id.clone()))
            .cursor_pointer()
            .aria_label(SharedString::from(label))
            .when(code, |d| d.mono(size * 0.92).px(space::XS).rounded(px(4.)))
            .child(selectable(
                div()
                    .id(SharedString::from(format!("{id}-ink")))
                    .child(text),
                fetching,
                move |d, _, fetched| d.opacity(1.0 - 0.5 * fetched),
            ))
            .on_click(move |_, window, cx| open(&paths, &path, window, cx)),
        move |d, hover, press| {
            let ink = mix(p.acc, p.text, hover);
            d.text_color(ink)
                .when(code, |d| d.bg(mix(p.card2, p.hover, hover)))
                .opacity(1.0 - 0.2 * press)
        },
    )
}

/// Opens a path the daemon said, as a link opens: a file of this machine after the checks Open
/// makes (a program shown in its folder, never run), a folder in the file manager, a file of
/// another machine through the copy it sends, a folder of another machine, or the folder of a
/// program of it, in that machine's folder picker. A Markdown link the daemon refused says why.
pub fn open(paths: &Paths, path: &ShownPath, window: &mut Window, cx: &mut App) {
    if let Some(why) = &path.refused {
        gpui_design_system::toast(
            gpui_design_system::Toast::failure(format!("Not opened: {why}")),
            cx,
        );
        return;
    }
    match (crate::machines::shown_machine(cx), path.folder) {
        (None, false) => crate::tunnels::open_shown(&path.link.target, cx),
        (None, true) => crate::tunnels::open_folder(&path.link.target, cx),
        (Some(machine), false) if path.program => {
            let folder = std::path::Path::new(&path.link.target)
                .parent()
                .map(|parent| parent.display().to_string())
                .unwrap_or_default();
            crate::tunnels::browse_folder(&machine, &folder, window, cx)
        }
        (Some(_), false) => {
            let seq = path.link.seq;
            paths.0.lock().unwrap().fetching.insert(seq);
            cx.refresh_windows();
            let paths = paths.clone();
            crate::shown_files::open_then(&path.link, cx, move |cx| {
                paths.0.lock().unwrap().fetching.remove(&seq);
                cx.refresh_windows();
            });
        }
        (Some(machine), true) => {
            crate::tunnels::browse_folder(&machine, &path.link.target, window, cx)
        }
    }
}

//! The pictures an agent writes in its message as `![alt](src)` (`docs/tools.md`, "A picture in
//! the message"), drawn at their place in the reply. The daemon checks each one when the message
//! ends and says it (`agent.picture_shown`); the window reads a picture it said is shown with
//! `agent.file`, from the machine of the session, this one as any other, and never from a path on
//! its own disk: one path for every machine. A paragraph made of one picture is drawn as a frame,
//! with its alt text as caption and a faint line with its path and its size; a placeholder stands
//! in its place while it comes and fades into it as the height moves to the picture's own. A
//! picture that is not shown is a quiet line that says why. A click opens the picture viewer.
//!
//! A picture is never fetched from an address: the daemon refuses one, and the window draws
//! nothing it did not say.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use gpui_design_system::color::mix;
use gpui_design_system::{Icon, Skeleton, awaiting, icon, palette, pressable, space};
use gpui_kit::base::markdown_ast as mdast;
use gpui_kit::base::{MarkdownNode, MarkdownParseContext};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ElementId, Entity, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, StyledImage as _, TestSupportExt as _, div,
    px,
};

use crate::a11y::Told as _;
use crate::conversation::{PictureFile, ShownLink, ShownPicture};
use crate::design::{Scale as _, radius};
use crate::picture_viewer::PictureViewer;

/// The name of the Markdown node of a picture drawn as a frame.
pub const FIGURE: &str = "flottille-picture";
/// The widest a picture is drawn in the text, in pixels: never wider than its own.
const MOST_WIDTH: f32 = 480.;
/// The least side of a picture's frame, in pixels.
const LEAST_SIDE: f32 = 48.;
/// The height of the placeholder of a picture whose size is not known yet.
const PLACEHOLDER_HEIGHT: f32 = 120.;

/// A picture written in a message, as the Markdown view parsed it.
#[derive(Clone)]
struct Figure {
    src: String,
    alt: String,
}

/// The Markdown node of a paragraph made of one picture: drawn as a frame. A picture in a
/// sentence stays the view's own, and draws nothing. Copied, it gives back the Markdown it was
/// written with.
pub fn figure_of(node: &mdast::Node, cx: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
    let mdast::Node::Paragraph(paragraph) = node else {
        return None;
    };
    let [mdast::Node::Image(image)] = paragraph.children.as_slice() else {
        return None;
    };
    let figure = Figure {
        src: image.url.clone(),
        alt: image.alt.clone(),
    };
    Some(
        MarkdownNode::new(FIGURE, figure)
            .text(image.alt.clone())
            .markdown(written_as(image, cx.node_source(node))),
    )
}

/// The Markdown of a picture: its source as written, else the same picture written again with
/// what its alt text and its address hold escaped.
fn written_as(image: &mdast::Image, source: Option<&str>) -> String {
    if let Some(source) = source.map(str::trim).filter(|source| !source.is_empty()) {
        return source.to_owned();
    }
    let escaped = |text: &str, special: &[char]| {
        text.chars().fold(String::new(), |mut out, c| {
            if c == '\\' || special.contains(&c) {
                out.push('\\');
            }
            out.push(c);
            out
        })
    };
    format!(
        "![{}](<{}>)",
        escaped(&image.alt, &['[', ']']),
        escaped(&image.url, &['<', '>'])
    )
}

/// How far the picture of a source is read.
enum Load {
    Reading,
    Ready(Arc<gpui_kit::Image>),
    Failed(String),
}

#[derive(Default)]
struct Held {
    /// What the daemon said of each source.
    shown: HashMap<String, ShownPicture>,
    /// The pictures read, by the number of the event that said them.
    loads: HashMap<u64, Load>,
    viewer: Option<Entity<PictureViewer>>,
    /// A turn of the agent runs: a picture of its messages the daemon has not said yet may
    /// still be, and is awaited.
    waiting: bool,
    /// The machine of the session (`None`: this one).
    machine: Option<String>,
}

/// The pictures of one conversation, shared by its page, which reads them, and the Markdown views
/// of its replies, which draw them.
#[derive(Clone, Default)]
pub struct Pictures(Arc<Mutex<Held>>);

/// A picture to read: the file the daemon said, and its type.
pub struct ToRead {
    pub src: String,
    pub link: ShownLink,
    pub mime: &'static str,
}

/// The type of a picture by the extension of its path.
fn picture_type(path: &str) -> Option<&'static str> {
    match std::path::Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("png") => Some("image/png"),
        Some("jpg" | "jpeg") => Some("image/jpeg"),
        Some("gif") => Some("image/gif"),
        Some("webp") => Some("image/webp"),
        _ => None,
    }
}

impl Pictures {
    /// The conversation is one of `machine` (`None`: this one).
    pub fn of_machine(&self, machine: Option<&str>) {
        self.0.lock().unwrap().machine = machine.map(str::to_owned);
    }

    pub fn machine(&self) -> Option<String> {
        self.0.lock().unwrap().machine.clone()
    }

    /// A click on a picture opens it in `viewer`.
    pub fn view_with(&self, viewer: &Entity<PictureViewer>) {
        let mut held = self.0.lock().unwrap();
        if held.viewer.is_none() {
            held.viewer = Some(viewer.clone());
        }
    }

    /// The daemon said these: the sources said anew, and the pictures not read yet, each once,
    /// now marked as being read.
    pub fn said(&self, shown: &HashMap<String, ShownPicture>) -> (Vec<String>, Vec<ToRead>) {
        let mut held = self.0.lock().unwrap();
        let mut said = Vec::new();
        let mut to_read = Vec::new();
        for (src, picture) in shown {
            if held.shown.get(src) == Some(picture) {
                continue;
            }
            held.shown.insert(src.clone(), picture.clone());
            said.push(src.clone());
            let Ok(file) = &picture.shown else {
                continue;
            };
            if held.loads.contains_key(&file.link.seq) {
                continue;
            }
            match picture_type(&file.link.target) {
                Some(mime) => {
                    held.loads.insert(file.link.seq, Load::Reading);
                    to_read.push(ToRead {
                        src: src.clone(),
                        link: file.link.clone(),
                        mime,
                    });
                }
                None => {
                    held.loads
                        .insert(file.link.seq, Load::Failed("it is no picture".into()));
                }
            }
        }
        (said, to_read)
    }

    /// The picture of the event `seq` was read, or why not.
    pub fn read(&self, seq: u64, read: Result<Arc<gpui_kit::Image>, String>) {
        let load = match read {
            Ok(image) => Load::Ready(image),
            Err(why) => Load::Failed(why),
        };
        self.0.lock().unwrap().loads.insert(seq, load);
    }

    /// How many pictures are read and drawn.
    pub fn pictures_read(&self) -> usize {
        self.0
            .lock()
            .unwrap()
            .loads
            .values()
            .filter(|load| matches!(load, Load::Ready(_)))
            .count()
    }

    /// A turn runs, or no longer: whether that changed.
    pub fn wait(&self, waiting: bool) -> bool {
        let mut held = self.0.lock().unwrap();
        std::mem::replace(&mut held.waiting, waiting) != waiting
    }

    /// The picture of `node` at its place: while a turn runs, one the daemon has not said yet is
    /// awaited. `machine` is the machine of the session when it is not this one. Its ids hold
    /// where it is written, so that the same picture twice is two of them.
    pub fn draw(&self, node: &MarkdownNode, machine: Option<&str>, cx: &mut App) -> AnyElement {
        let Some(figure) = node.data::<Figure>() else {
            return div().into_any_element();
        };
        let at = node.source_range().map_or(0, |range| range.start);
        let id = |part: &str| ElementId::Name(format!("picture-{}-{at}-{part}", figure.src).into());
        let p = palette(cx);
        let (shown, image, failed, viewer, arriving) = {
            let held = self.0.lock().unwrap();
            let shown = held.shown.get(&figure.src).cloned();
            let load = shown
                .as_ref()
                .and_then(|shown| shown.shown.as_ref().ok())
                .and_then(|file| held.loads.get(&file.link.seq));
            let (image, failed) = match load {
                Some(Load::Ready(image)) => (Some(image.clone()), None),
                Some(Load::Failed(why)) => (None, Some(why.clone())),
                _ => (None, None),
            };
            (shown, image, failed, held.viewer.clone(), held.waiting)
        };
        let file = shown.as_ref().and_then(|shown| shown.shown.as_ref().ok());
        let why = match (&shown, &failed) {
            (
                Some(ShownPicture {
                    shown: Err(why), ..
                }),
                _,
            ) => Some(why.clone()),
            (_, Some(why)) => Some(why.clone()),
            (None, None) if !arriving => Some(format!(
                "{} was not checked when the message ended",
                figure.src
            )),
            _ => None,
        };
        let pending = why.is_none() && image.is_none();
        let size = file.map_or((MOST_WIDTH, PLACEHOLDER_HEIGHT), fitted);
        let skeleton = Skeleton::new(id("placeholder")).w(px(size.0)).h(px(size.1));
        let content = match (image, why) {
            (_, Some(why)) => {
                let said = format!("Picture not shown: {why}");
                div()
                    .id(id("refused"))
                    .flex()
                    .items_center()
                    .gap(space::SM)
                    .px(space::MD)
                    .py(space::SM)
                    .rounded(radius::SMALL)
                    .border_1()
                    .border_dashed()
                    .border_color(p.line2)
                    .text_detail()
                    .text_color(p.faint)
                    .reads(SharedString::from(said.clone()))
                    .child(icon(Icon::File).size(px(14.)).flex_none())
                    .child(div().min_w_0().child(SharedString::from(said)))
                    .test_support()
                    .into_any_element()
            }
            (Some(image), None) => {
                let file = file.expect("a picture read was said");
                let opened = image.clone();
                let name = match figure.alt.is_empty() {
                    true => file.link.whence.clone(),
                    false => figure.alt.clone(),
                };
                let frame = pressable(
                    div()
                        .id(id("frame"))
                        .w(px(size.0))
                        .h(px(size.1))
                        .rounded(radius::CONTROL)
                        .border_1()
                        .overflow_hidden()
                        .cursor_pointer()
                        .aria_label(SharedString::from(format!("Open {name}")))
                        .child(
                            gpui_kit::img(image)
                                .size_full()
                                .object_fit(gpui_kit::ObjectFit::ScaleDown),
                        )
                        .presses(move |_, _, cx| {
                            if let Some(viewer) = &viewer {
                                let opened = opened.clone();
                                viewer.update(cx, |viewer, cx| viewer.show(vec![opened], 0, cx));
                            }
                        }),
                    move |d, hover, press| {
                        d.border_color(mix(p.line, p.focus_line, hover))
                            .opacity(1.0 - 0.2 * press)
                    },
                );
                let whence = match machine {
                    Some(machine) => format!("{machine} · {}", file.link.whence),
                    None => file.link.whence.clone(),
                };
                let line = format!("{whence} · {}", crate::tokens::size(file.size as usize));
                div()
                    .id(id("figure"))
                    .flex()
                    .flex_col()
                    .gap(space::XS)
                    .reads(SharedString::from(format!("Picture: {name}, {line}")))
                    .child(frame)
                    .when(!figure.alt.is_empty(), |d| {
                        d.child(
                            div()
                                .id(id("caption"))
                                .text_interface()
                                .text_color(p.text)
                                .child(SharedString::from(figure.alt.clone()))
                                .test_support(),
                        )
                    })
                    .child(
                        div()
                            .id(id("line"))
                            .mono_code()
                            .text_color(p.faint)
                            .truncate()
                            .noted(SharedString::from(line.clone()))
                            .child(SharedString::from(line))
                            .test_support(),
                    )
                    .test_support()
                    .into_any_element()
            }
            (None, None) => div().into_any_element(),
        };
        awaiting(id("awaiting"), pending, skeleton, content).into_any_element()
    }
}

/// The size of the frame a picture is drawn in: its own, made narrower to [`MOST_WIDTH`] with its
/// proportions kept, and never smaller than [`LEAST_SIDE`] on a side, so that a tiny picture
/// still has a frame to click (it is drawn at its size in the middle).
fn fitted(file: &PictureFile) -> (f32, f32) {
    let (width, height) = (file.width.max(1) as f32, file.height.max(1) as f32);
    let scale = (MOST_WIDTH / width).min(1.0);
    (
        (width * scale).max(LEAST_SIDE),
        (height * scale).max(LEAST_SIDE),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(width: u32, height: u32) -> PictureFile {
        PictureFile {
            link: ShownLink {
                title: None,
                whence: "shot.png".into(),
                target: "/work/app/shot.png".into(),
                agent: "a1".into(),
                seq: 7,
                folder: false,
                program: false,
                fragment: None,
                machine: None,
            },
            size: 70,
            width,
            height,
        }
    }

    #[test]
    fn a_picture_copied_gives_back_markdown_that_means_the_same() {
        let image = |alt: &str, url: &str| mdast::Image {
            position: None,
            alt: alt.into(),
            url: url.into(),
            title: None,
        };
        // Its source as written, whole.
        let written = "![a [b] \\c](<my shot.png> \"T\")";
        assert_eq!(
            written_as(&image("a [b] \\c", "my shot.png"), Some(written)),
            written
        );
        // Without it, written again: what would end the alt text or the address is escaped.
        for (alt, url) in [
            ("a [b] c", "my shot.png"),
            ("back\\slash]", "a>b<c.png"),
            ("", "plain.png"),
        ] {
            let again = written_as(&image(alt, url), None);
            let parsed = markdown::to_mdast(&again, &markdown::ParseOptions::gfm()).unwrap();
            let mdast::Node::Root(root) = parsed else {
                panic!("{again}")
            };
            let Some(mdast::Node::Paragraph(paragraph)) = root.children.first() else {
                panic!("{again}")
            };
            let [mdast::Node::Image(read)] = paragraph.children.as_slice() else {
                panic!("{again}: {paragraph:?}")
            };
            assert_eq!(
                (read.alt.as_str(), read.url.as_str()),
                (alt, url),
                "{again}"
            );
        }
    }

    #[test]
    fn a_picture_is_drawn_at_its_own_size_never_wider_than_the_text_allows() {
        assert_eq!(fitted(&file(200, 100)), (200., 100.));
        assert_eq!(fitted(&file(960, 480)), (480., 240.));
        assert_eq!(fitted(&file(1, 1)), (48., 48.));
        assert_eq!(fitted(&file(400, 10)), (400., 48.));
    }

    #[test]
    fn a_picture_said_again_unchanged_is_not_read_again() {
        let pictures = Pictures::default();
        let shown = HashMap::from([(
            "shot.png".to_owned(),
            ShownPicture {
                src: "shot.png".into(),
                alt: "A shot".into(),
                shown: Ok(file(1, 1)),
            },
        )]);
        let (said, to_read) = pictures.said(&shown);
        assert_eq!(said, ["shot.png"]);
        assert_eq!(to_read.len(), 1);
        assert_eq!(to_read[0].mime, "image/png");
        let (said, to_read) = pictures.said(&shown);
        assert!(said.is_empty() && to_read.is_empty());
    }
}

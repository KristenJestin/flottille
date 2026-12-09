//! A mermaid diagram drawn from its source, as an SVG in the window's colours. The one place that
//! knows the renderer (`mermaid-rs-renderer`): swapping it for another changes this file alone.
//! It runs where the Markdown is parsed, on a background task, never on the main thread.

use std::sync::mpsc;
use std::time::Duration;

use gpui_design_system::Palette;
use gpui_kit::Hsla;
use mermaid_rs_renderer::{
    DiagramKind, LayoutConfig, Theme, compute_layout, measure_svg_dimensions, parse_mermaid_strict,
    render_svg,
};

/// The SVG is written at this many times its size: GPUI rasterises an SVG at its own size, which
/// a screen that scales would blur. It is drawn at its size, so it stays sharp.
const SHARP: f32 = 2.;

/// The window's colours as the renderer takes them, for one palette.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Colours {
    bg: String,
    card: String,
    card2: String,
    line: String,
    line2: String,
    text: String,
    mute: String,
    acc: String,
    run: String,
    ok: String,
    wait: String,
    wait_bg: String,
    fail: String,
}

impl Colours {
    pub fn of(p: &Palette) -> Self {
        Self {
            bg: css(p.bg),
            card: css(p.card),
            card2: css(p.card2),
            line: css(p.line),
            line2: css(p.line2),
            text: css(p.text),
            mute: css(p.mute),
            acc: css(p.acc),
            run: css(p.run),
            ok: css(p.ok),
            wait: css(p.wait),
            wait_bg: css(p.wait_bg),
            fail: css(p.fail),
        }
    }

    fn theme(&self) -> Theme {
        let mut theme = Theme::modern();
        theme.font_family = format!(
            "{}, {}",
            gpui_design_system::typography::UI,
            theme.font_family
        );
        theme.font_size = 13.;
        theme.background = self.bg.clone();
        theme.primary_color = self.card.clone();
        theme.secondary_color = self.card2.clone();
        theme.tertiary_color = self.card.clone();
        theme.primary_text_color = self.text.clone();
        theme.text_color = self.text.clone();
        theme.primary_border_color = self.line2.clone();
        theme.line_color = self.mute.clone();
        theme.edge_label_background = self.bg.clone();
        theme.cluster_background = self.card2.clone();
        theme.cluster_border = self.line.clone();
        theme.sequence_actor_fill = self.card.clone();
        theme.sequence_actor_border = self.line2.clone();
        theme.sequence_actor_line = self.mute.clone();
        theme.sequence_note_fill = self.wait_bg.clone();
        theme.sequence_note_border = self.wait.clone();
        theme.sequence_activation_fill = self.card2.clone();
        theme.sequence_activation_border = self.line2.clone();
        let slices = [
            &self.acc, &self.run, &self.ok, &self.wait, &self.fail, &self.mute,
        ];
        theme.pie_colors = std::array::from_fn(|n| slices[n % slices.len()].clone());
        theme.pie_title_text_color = self.text.clone();
        theme.pie_section_text_color = self.text.clone();
        theme.pie_legend_text_color = self.text.clone();
        theme.pie_stroke_color = self.bg.clone();
        theme.pie_outer_stroke_color = self.line.clone();
        theme.pie_title_text_size = 16.;
        theme.pie_section_text_size = 13.;
        theme.pie_legend_text_size = 13.;
        theme
    }
}

/// `#rrggbb` (or `rgba(..)` when it is see-through) for a colour of the palette.
fn css(color: Hsla) -> String {
    let rgba = color.to_rgb();
    let byte = |c: f32| (c.clamp(0., 1.) * 255.).round() as u8;
    let (r, g, b) = (byte(rgba.r), byte(rgba.g), byte(rgba.b));
    if rgba.a >= 0.999 {
        format!("#{r:02x}{g:02x}{b:02x}")
    } else {
        format!("rgba({r},{g},{b},{:.3})", rgba.a)
    }
}

/// A diagram drawn.
#[derive(Clone, Debug)]
pub struct Diagram {
    /// The SVG, at [`SHARP`] times its size.
    pub svg: Vec<u8>,
    /// Its size in points.
    pub width: f32,
    pub height: f32,
    /// Its kind as mermaid names it (`flowchart`, `sequence`, …).
    pub kind: &'static str,
}

/// The longest source drawn, in bytes: a diagram longer is no picture to read in a reply.
pub const MOST_BYTES: usize = 12 * 1024;
/// The most lines a source drawn has: one node or one edge a line, which is what the layout's
/// time grows with.
pub const MOST_LINES: usize = 400;
/// The longest a drawing may take: past it, the block stays its source. The renderer cannot be
/// stopped, so its thread finishes alone and what it draws is dropped.
pub const MOST_TIME: Duration = Duration::from_secs(3);

/// [`draw`] within the limits: a source too long, or a drawing that takes longer than `time`,
/// says why instead. It blocks the calling thread for `time` at most, never the main one.
pub fn draw_within(source: &str, colours: &Colours, time: Duration) -> Result<Diagram, String> {
    if source.len() > MOST_BYTES {
        return Err(format!("it is longer than {} KB", MOST_BYTES / 1024));
    }
    if source.lines().count() > MOST_LINES {
        return Err(format!("it has more than {MOST_LINES} lines"));
    }
    let (sender, receiver) = mpsc::channel();
    let (source, colours) = (source.to_owned(), colours.clone());
    std::thread::Builder::new()
        .name("diagram".into())
        .spawn(move || {
            let _ = sender.send(draw(&source, &colours));
        })
        .map_err(|_| "no thread could draw it".to_owned())?;
    receiver.recv_timeout(time).unwrap_or_else(|_| {
        Err(format!(
            "drawing it took longer than {} s",
            time.as_secs_f32()
        ))
    })
}

/// Draws `source` in `colours`, or says why it cannot be drawn.
pub fn draw(source: &str, colours: &Colours) -> Result<Diagram, String> {
    let theme = colours.theme();
    // The renderer is another crate's: a panic of its own on a strange source is a diagram that
    // cannot be drawn, not a window that goes down.
    std::panic::catch_unwind(|| {
        let parsed = parse_mermaid_strict(source).map_err(|error| error.to_string())?;
        let config = LayoutConfig::default();
        let layout = compute_layout(&parsed.graph, &theme, &config);
        let size = measure_svg_dimensions(&layout, &config, None);
        let svg = render_svg(&layout, &theme, &config);
        let (width, height) = (size.width, size.height);
        Ok(Diagram {
            svg: sharp(&svg, width, height).into_bytes(),
            width,
            height,
            kind: kind(parsed.graph.kind),
        })
    })
    .unwrap_or_else(|_| Err("the renderer stopped on it".to_owned()))
}

/// `svg` with its root's width and height [`SHARP`] times larger, its view box kept.
fn sharp(svg: &str, width: f32, height: f32) -> String {
    let Some(start) = svg.find("<svg") else {
        return svg.to_owned();
    };
    let Some(end) = svg[start..].find('>').map(|end| start + end) else {
        return svg.to_owned();
    };
    let root = &svg[start..end];
    let sized = |root: &str, name: &str, value: f32| {
        let key = format!(" {name}=\"");
        match root.find(&key) {
            Some(at) => {
                let from = at + key.len();
                let to = root[from..].find('"').map_or(root.len(), |to| from + to);
                format!("{}{value:.2}{}", &root[..from], &root[to..])
            }
            None => format!("{root} {name}=\"{value:.2}\""),
        }
    };
    let root = sized(root, "width", width * SHARP);
    let root = sized(&root, "height", height * SHARP);
    format!("{}{root}{}", &svg[..start], &svg[end..])
}

fn kind(kind: DiagramKind) -> &'static str {
    match kind {
        DiagramKind::Flowchart => "flowchart",
        DiagramKind::Class => "class",
        DiagramKind::State => "state",
        DiagramKind::Sequence => "sequence",
        DiagramKind::Er => "entity relationship",
        DiagramKind::Pie => "pie",
        DiagramKind::Mindmap => "mindmap",
        DiagramKind::Journey => "journey",
        DiagramKind::Timeline => "timeline",
        DiagramKind::Gantt => "gantt",
        DiagramKind::Requirement => "requirement",
        DiagramKind::GitGraph => "git graph",
        DiagramKind::C4 => "C4",
        DiagramKind::Sankey => "sankey",
        DiagramKind::Quadrant => "quadrant",
        DiagramKind::ZenUML => "ZenUML",
        DiagramKind::Block => "block",
        DiagramKind::Packet => "packet",
        DiagramKind::Kanban => "kanban",
        DiagramKind::Architecture => "architecture",
        DiagramKind::Radar => "radar",
        DiagramKind::Treemap => "treemap",
        DiagramKind::XYChart => "xy chart",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn colours() -> Colours {
        Colours::of(&Palette::light())
    }

    #[test]
    fn a_flowchart_is_drawn_in_the_window_s_colours_twice_its_size() {
        let drawn = draw("flowchart LR\n  A[Plan] --> B[Build]\n", &colours()).unwrap();
        assert_eq!(drawn.kind, "flowchart");
        let svg = String::from_utf8(drawn.svg).unwrap();
        let text = css(Palette::light().text);
        assert!(svg.contains(&text), "the text in the palette's ink {text}");
        assert!(svg.contains("Plan") && svg.contains("Build"));
        let width = format!("width=\"{:.2}\"", drawn.width * SHARP);
        assert!(svg[..svg.find('>').unwrap()].contains(&width), "{svg:.300}");
    }

    #[test]
    fn another_palette_draws_other_colours() {
        let source = "flowchart LR\n  A --> B\n";
        let light = draw(source, &Colours::of(&Palette::light())).unwrap();
        let dark = draw(source, &Colours::of(&Palette::base())).unwrap();
        assert_ne!(light.svg, dark.svg);
    }

    #[test]
    fn a_huge_source_is_not_drawn_and_says_why() {
        let long = format!("flowchart LR\n{}", "  A --> B\n".repeat(MOST_LINES));
        let error = draw_within(&long, &colours(), MOST_TIME).unwrap_err();
        assert_eq!(error, format!("it has more than {MOST_LINES} lines"));
        let wide = format!("flowchart LR\n  A[{}] --> B\n", "x".repeat(MOST_BYTES));
        let error = draw_within(&wide, &colours(), MOST_TIME).unwrap_err();
        assert_eq!(error, "it is longer than 12 KB");
    }

    #[test]
    fn a_pathological_source_is_stopped_by_the_time_limit() {
        // Every node tied to every other: within the size limits, and a layout that takes the
        // renderer about 13 s on a fast machine (12 nodes already take 2 s).
        let nodes = 27;
        let mut source = String::from("flowchart LR\n");
        for a in 0..nodes {
            for b in 0..nodes {
                if a != b && source.lines().count() < MOST_LINES {
                    source.push_str(&format!("  n{a} --> n{b}\n"));
                }
            }
        }
        assert!(source.len() <= MOST_BYTES);
        let started = std::time::Instant::now();
        let error = draw_within(&source, &colours(), MOST_TIME).unwrap_err();
        assert_eq!(error, "drawing it took longer than 3 s");
        let waited = started.elapsed();
        assert!(
            waited < MOST_TIME + Duration::from_secs(1),
            "the caller waited the limit only: {waited:?}"
        );
    }

    #[test]
    fn a_source_that_is_no_diagram_says_why() {
        let error = draw("not a diagram at all", &colours()).unwrap_err();
        assert!(!error.is_empty());
    }
}

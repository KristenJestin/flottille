//! A mermaid diagram drawn from its source, as an SVG in the window's colours. The one place that
//! knows the renderer (merman): swapping it for another changes this file alone. It runs on a
//! background task, never on the main thread.
//!
//! merman writes nothing and reads nothing outside the process: its text is measured from the
//! window's own face ([`Face`]), its limits (depth, edges, layout work) and a deadline that cancels
//! the drawing make a source it cannot draw in time one more reason the block stays its source.

use std::sync::Arc;
use std::time::Duration;

use gpui_design_system::Palette;
use gpui_kit::Hsla;
use merman::svg::{
    HostTextMeasurement, HostTextMeasurementRequest, HostTextMeasurer, MeasurementProfileId,
    RenderResourcePolicy, SvgPipeline, TextMeasurementOperation, TextMeasurementPhase,
    TextMeasurementPolicy, TextMeasurementProfileIdentity,
};
use merman::{
    MermaidEngine, OperationControl, RenderError, RenderOutput, RenderRequest, Renderer,
    SourcePresentationConfig, SvgEnvironment, SvgRequest,
};
use merman_render::text::TextMetrics;

/// The SVG is written at this many times its size: GPUI rasterises an SVG at its own size, which
/// a screen that scales would blur. It is drawn at its size, so it stays sharp.
const SHARP: f32 = 2.;

/// The longest source drawn, in bytes: a diagram longer is no picture to read in a reply.
pub const MOST_BYTES: usize = 12 * 1024;
/// The most lines a source drawn has: one node or one edge a line.
pub const MOST_LINES: usize = 400;
/// The longest a drawing may take: past it, it is cancelled and the block stays its source.
pub const MOST_TIME: Duration = Duration::from_secs(3);

/// The window's colours as the renderer takes them, for one palette.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Colours {
    dark: bool,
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
            dark: p.bg.l < 0.5,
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

    /// Mermaid's `base` theme, its variables in the window's colours and its face the kit's.
    fn site_config(&self) -> SourcePresentationConfig {
        let slices = [
            &self.acc, &self.run, &self.ok, &self.wait, &self.fail, &self.mute,
        ];
        let colour = |(name, value): (&str, &String)| (name.to_owned(), value.as_str().into());
        let mut variables: serde_json::Map<String, serde_json::Value> = [
            ("background", &self.bg),
            ("primaryColor", &self.card),
            ("primaryTextColor", &self.text),
            ("primaryBorderColor", &self.line2),
            ("secondaryColor", &self.card2),
            ("secondaryTextColor", &self.text),
            ("secondaryBorderColor", &self.line2),
            ("tertiaryColor", &self.card),
            ("tertiaryTextColor", &self.text),
            ("tertiaryBorderColor", &self.line),
            ("mainBkg", &self.card),
            ("nodeBorder", &self.line2),
            ("nodeTextColor", &self.text),
            ("textColor", &self.text),
            ("titleColor", &self.text),
            ("lineColor", &self.mute),
            ("edgeLabelBackground", &self.bg),
            ("clusterBkg", &self.card2),
            ("clusterBorder", &self.line),
            ("actorBkg", &self.card),
            ("actorBorder", &self.line2),
            ("actorTextColor", &self.text),
            ("actorLineColor", &self.mute),
            ("signalColor", &self.mute),
            ("signalTextColor", &self.text),
            ("labelBoxBkgColor", &self.card2),
            ("labelBoxBorderColor", &self.line2),
            ("labelTextColor", &self.text),
            ("loopTextColor", &self.text),
            ("noteBkgColor", &self.wait_bg),
            ("noteBorderColor", &self.wait),
            ("noteTextColor", &self.text),
            ("activationBkgColor", &self.card2),
            ("activationBorderColor", &self.line2),
            ("pieTitleTextColor", &self.text),
            ("pieSectionTextColor", &self.text),
            ("pieLegendTextColor", &self.text),
            ("pieStrokeColor", &self.bg),
            ("pieOuterStrokeColor", &self.line),
        ]
        .into_iter()
        .map(colour)
        .collect();
        variables.insert("darkMode".into(), self.dark.into());
        variables.insert("fontFamily".into(), FACE.into());
        variables.insert("fontSize".into(), 13.into());
        for n in 0..12 {
            variables.insert(
                format!("pie{}", n + 1),
                slices[n % slices.len()].as_str().into(),
            );
        }
        SourcePresentationConfig::from_value(serde_json::json!({
            "theme": "base",
            "fontFamily": FACE,
            "themeVariables": variables,
        }))
    }
}

/// The face the diagram's text is written in: the window's, which GPUI draws the SVG with.
const FACE: &str = "Geist, sans-serif";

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

/// The widths of the window's face, which the text of a diagram is measured with: the labels'
/// boxes then fit the text GPUI draws. Read from GPUI's text system on the main thread (the
/// kit's Geist is loaded there), then used on the drawing's own.
#[derive(Debug)]
pub struct Face {
    /// Per em, by character, sorted.
    advances: Vec<(char, f32)>,
    /// Per em, for a character it has no width for.
    missing: f32,
}

impl Face {
    /// The face the window writes in, from its text system.
    pub fn of_window(cx: &gpui_kit::App) -> Self {
        let text = cx.text_system();
        let id = text.resolve_font(&gpui_kit::font(gpui_design_system::typography::UI));
        let size = gpui_kit::px(100.);
        Self::from_advances(
            (' '..='~')
                .chain('\u{a0}'..='\u{17f}')
                .filter_map(|c| {
                    let width = text.advance(id, size, c).ok()?.width;
                    Some((c, f32::from(width) / f32::from(size)))
                })
                .collect(),
        )
    }

    fn from_advances(mut advances: Vec<(char, f32)>) -> Self {
        advances.sort_by_key(|(c, _)| *c);
        let missing = advances
            .iter()
            .find(|(c, _)| *c == 'n')
            .map_or(0.55, |(_, width)| *width);
        Self { advances, missing }
    }

    /// The width of one line of `text` at `size`.
    fn width(&self, text: &str, size: f64) -> f64 {
        let ems: f32 = text
            .chars()
            .map(|c| {
                self.advances
                    .binary_search_by(|(at, _)| at.cmp(&c))
                    .map_or(self.missing, |found| self.advances[found].1)
            })
            .sum();
        f64::from(ems) * size
    }
}

impl HostTextMeasurer for Face {
    fn measure(
        &self,
        request: HostTextMeasurementRequest<'_>,
    ) -> merman::svg::HostMeasurementResult {
        // Only one line, unwrapped, is measured here; anything else is the built-in profile's,
        // which the request then falls back to.
        // Only one line is measured here, as a width; a line to wrap, a height or an extent is
        // the built-in profile's, which the request then falls back to.
        if request.text.contains('\n') {
            return Ok(None);
        }
        let width = self.width(request.text, request.style.font_size);
        let line = || {
            HostTextMeasurement::Metrics(TextMetrics {
                width,
                height: request.style.font_size * 1.5,
                line_count: 1,
            })
        };
        Ok(match request.operation {
            TextMeasurementOperation::Measure | TextMeasurementOperation::Wrapped
                if request.max_width.is_none_or(|most| width <= most) =>
            {
                Some(line())
            }
            TextMeasurementOperation::ComputedLength
            | TextMeasurementOperation::CanvasMeasureTextWidth
            | TextMeasurementOperation::SimpleBBoxWidth
            | TextMeasurementOperation::RawBBoxWidth
            | TextMeasurementOperation::TspanBBoxWidth
            | TextMeasurementOperation::WrapProbeBBoxWidth => {
                Some(HostTextMeasurement::Length(width))
            }
            _ => None,
        })
    }
}

/// How the text of a diagram is measured: by `face` when there is one, the built-in profile for
/// what it declines and without it.
fn measurement(face: Option<Arc<Face>>) -> TextMeasurementPolicy {
    match face {
        Some(face) => TextMeasurementPolicy::host_display(
            TextMeasurementProfileIdentity::new(
                MeasurementProfileId::new("window-face").expect("a name"),
                "1",
            )
            .expect("a valid identity"),
            face,
            TextMeasurementPhase::ALL,
        ),
        None => TextMeasurementPolicy::deterministic(),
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
    /// Its kind (`flowchart`, `sequence`, …).
    pub kind: &'static str,
}

/// Draws `source` in `colours`, or says why it cannot be drawn: a source too long, a drawing that
/// takes longer than `time` (cancelled), a source merman cannot read or that passes its limits.
pub fn draw_within(
    source: &str,
    colours: &Colours,
    face: Option<Arc<Face>>,
    time: Duration,
) -> Result<Diagram, String> {
    if source.len() > MOST_BYTES {
        return Err(format!("it is longer than {} KB", MOST_BYTES / 1024));
    }
    if source.lines().count() > MOST_LINES {
        return Err(format!("it has more than {MOST_LINES} lines"));
    }
    let renderer = Renderer::new()
        .with_presentation_engine(MermaidEngine::new().with_site_config(colours.site_config()));
    let request = SvgRequest {
        environment: SvgEnvironment::deterministic()
            .with_resource_policy(RenderResourcePolicy::interactive())
            .with_text_measurement_policy(measurement(face)),
        pipeline: Some(SvgPipeline::resvg_safe()),
        ..SvgRequest::default()
    };
    let control = OperationControl::new().with_deadline(time);
    let svg = match renderer.render(RenderRequest::svg(source, control, request)) {
        Ok(RenderOutput::Svg(Some(svg))) => svg,
        Ok(_) | Err(RenderError::NoDiagram) => return Err("it is no diagram mermaid knows".into()),
        Err(RenderError::Cancelled(_)) => {
            return Err(format!(
                "drawing it took longer than {} s",
                time.as_secs_f32()
            ));
        }
        Err(error) => return Err(first_line(&error.to_string())),
    };
    let kind = kind(svg.evidence().family_id().as_str());
    let (svg, _) = svg.into_parts();
    let (width, height) = size(&svg).ok_or("it was drawn with no size")?;
    Ok(Diagram {
        svg: sharp(&svg, width, height).into_bytes(),
        width,
        height,
        kind,
    })
}

/// [`draw_within`] the usual time, measured with the built-in profile.
pub fn draw(source: &str, colours: &Colours) -> Result<Diagram, String> {
    draw_within(source, colours, None, MOST_TIME)
}

fn first_line(text: &str) -> String {
    text.lines().next().unwrap_or_default().trim().to_owned()
}

/// The root element of `svg`: where it starts and ends.
fn root(svg: &str) -> Option<(usize, usize)> {
    let start = svg.find("<svg")?;
    let end = start + svg[start..].find('>')?;
    Some((start, end))
}

/// The value of the attribute `name` in `element`.
fn attribute<'a>(element: &'a str, name: &str) -> Option<&'a str> {
    let key = format!(" {name}=\"");
    let from = element.find(&key)? + key.len();
    let to = from + element[from..].find('"')?;
    Some(&element[from..to])
}

/// The size of the drawing, from its root's view box.
pub(crate) fn size(svg: &str) -> Option<(f32, f32)> {
    let (start, end) = root(svg)?;
    let view = attribute(&svg[start..end], "viewBox")?;
    let numbers: Vec<f32> = view
        .split([' ', ','])
        .filter(|part| !part.is_empty())
        .filter_map(|part| part.parse().ok())
        .collect();
    match numbers[..] {
        [_, _, width, height] if width > 0. && height > 0. => Some((width, height)),
        _ => None,
    }
}

/// `svg` with its root's width and height [`SHARP`] times its size, its view box kept.
fn sharp(svg: &str, width: f32, height: f32) -> String {
    let Some((start, end)) = root(svg) else {
        return svg.to_owned();
    };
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
    let root = sized(&svg[start..end], "width", width * SHARP);
    let root = sized(&root, "height", height * SHARP);
    format!("{}{root}{}", &svg[..start], &svg[end..])
}

/// A diagram's kind, as the card's header says it, from merman's family.
fn kind(family: &str) -> &'static str {
    match family {
        "flowchart-v2" | "flowchart" | "flowchart-elk" => "flowchart",
        "sequence" => "sequence",
        "stateDiagram" | "state" => "state",
        "classDiagram" | "class" => "class",
        "er" => "entity relationship",
        "pie" => "pie",
        _ => "diagram",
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
        assert!(
            !svg.contains("foreignObject"),
            "every label is text GPUI can draw"
        );
        let width = format!("width=\"{:.2}\"", drawn.width * SHARP);
        assert!(svg[..svg.find('>').unwrap()].contains(&width), "{svg:.300}");
    }

    #[test]
    fn each_kind_is_drawn_and_named() {
        let kinds = [
            ("sequenceDiagram\n  A->>B: hi\n", "sequence"),
            ("stateDiagram-v2\n  [*] --> Idle\n", "state"),
            ("classDiagram\n  Session --> Agent\n", "class"),
            (
                "erDiagram\n  PROJECT ||--o{ WORKSPACE : has\n",
                "entity relationship",
            ),
            ("pie\n  \"Build\" : 42\n  \"Tests\" : 38\n", "pie"),
        ];
        for (source, kind) in kinds {
            let drawn = draw(source, &colours()).unwrap_or_else(|why| panic!("{kind}: {why}"));
            assert_eq!(drawn.kind, kind);
        }
    }

    #[test]
    fn another_palette_draws_other_colours() {
        let source = "flowchart LR\n  A --> B\n";
        let light = draw(source, &Colours::of(&Palette::light())).unwrap();
        let dark = draw(source, &Colours::of(&Palette::base())).unwrap();
        assert_ne!(light.svg, dark.svg);
        let dark = String::from_utf8(dark.svg).unwrap();
        assert!(dark.contains(&css(Palette::base().text)));
    }

    /// How far the label of the first edge of `svg` is moved left to be centred: half its width.
    fn edge_label_half(svg: &[u8]) -> String {
        let svg = String::from_utf8_lossy(svg);
        let key = "data-id=\"L_A_B_0\" transform=\"translate(";
        let at = svg.find(key).expect("an edge label") + key.len();
        svg[at..at + svg[at..].find(',').unwrap()].to_owned()
    }

    #[test]
    fn a_label_is_measured_with_the_window_s_face() {
        let face = Face::from_advances(vec![('i', 0.25), ('m', 0.75), ('n', 0.5)]);
        assert_eq!(face.width("mi", 10.), 10.);
        // A face far broader than any: the box behind an edge's label follows it.
        let broad = Arc::new(Face::from_advances((' '..='~').map(|c| (c, 1.)).collect()));
        let source = "flowchart LR\n  A -- yes --> B\n";
        let measured = draw_within(source, &colours(), Some(broad), MOST_TIME).unwrap();
        let built_in = draw(source, &colours()).unwrap();
        let (measured, built_in) = (
            edge_label_half(&measured.svg),
            edge_label_half(&built_in.svg),
        );
        // `yes` at 13 px: 39 wide in the broad face, moved left by half of it.
        assert_eq!(measured, "-19.5", "the label is measured with the face");
        assert_ne!(measured, built_in);
    }

    #[test]
    fn a_huge_source_is_not_drawn_and_says_why() {
        let long = format!("flowchart LR\n{}", "  A --> B\n".repeat(MOST_LINES));
        let error = draw(&long, &colours()).unwrap_err();
        assert_eq!(error, format!("it has more than {MOST_LINES} lines"));
        let wide = format!("flowchart LR\n  A[{}] --> B\n", "x".repeat(MOST_BYTES));
        let error = draw(&wide, &colours()).unwrap_err();
        assert_eq!(error, "it is longer than 12 KB");
    }

    #[test]
    fn a_deeply_nested_source_says_merman_s_reason() {
        // A thousand nested subgraphs, a line each: past the window's limits.
        let nested = |depth: usize, between: &str| {
            let mut source = String::from("flowchart LR\n");
            for n in 0..depth {
                source.push_str(&format!("subgraph S{n}{between}"));
            }
            source.push_str(&format!("A --> B{between}"));
            source.push_str(&format!("end{between}").repeat(depth));
            source
        };
        let error = draw(&nested(1000, "\n"), &colours()).unwrap_err();
        assert_eq!(error, "it is longer than 12 KB");
        // Three hundred on one line: within the window's limits, past merman's depth.
        let source = nested(300, ";");
        assert!(source.len() <= MOST_BYTES && source.lines().count() <= MOST_LINES);
        let error = draw(&source, &colours()).unwrap_err();
        assert!(error.contains("nesting_depth"), "{error}");
    }

    #[test]
    fn the_time_limit_cancels_a_slow_drawing() {
        // Every node tied to every other: within the size limits, and slower than the limit here.
        let nodes = 27;
        let mut source = String::from("flowchart LR\n");
        for a in 0..nodes {
            for b in 0..nodes {
                if a != b && source.lines().count() < MOST_LINES {
                    source.push_str(&format!("  n{a} --> n{b}\n"));
                }
            }
        }
        let limit = Duration::from_millis(1);
        let error = draw_within(&source, &colours(), None, limit).unwrap_err();
        assert_eq!(error, "drawing it took longer than 0.001 s");
    }

    /// Set in the child [`nothing_is_written_outside_the_temporary_folders`] runs.
    const CHILD: &str = "FLOTTILLE_DIAGRAM_TEST_CHILD";

    #[test]
    fn nothing_is_written_outside_the_temporary_folders() {
        let sources = [
            "flowchart LR\n  A[Plan] -- yes --> B[Build]\n",
            "sequenceDiagram\n  A->>B: hi\n",
            "stateDiagram-v2\n  [*] --> Idle\n",
            "classDiagram\n  Session --> Agent\n",
            "erDiagram\n  PROJECT ||--o{ WORKSPACE : has\n",
            "pie\n  \"Build\" : 42\n",
        ];
        let face = Arc::new(Face::from_advances(vec![('a', 0.5)]));
        if std::env::var_os(CHILD).is_some() {
            for source in sources {
                draw_within(source, &colours(), Some(face.clone()), MOST_TIME).unwrap();
            }
            return;
        }
        // The drawing runs again in a process of its own whose home and XDG folders are empty
        // temporary ones: an environment this process's other tests share is never changed.
        let home = tempfile::tempdir().unwrap();
        let folder = |name: &str| {
            let path = home.path().join(name);
            std::fs::create_dir_all(&path).unwrap();
            path
        };
        // The test binary, as the harness started it: its path is the first argument.
        let binary = std::env::args_os().next().expect("the test binary's path");
        let status = std::process::Command::new(binary)
            .args([
                "--exact",
                "diagram::tests::nothing_is_written_outside_the_temporary_folders",
                "--test-threads=1",
            ])
            .env(CHILD, "1")
            .env("HOME", home.path())
            .env("XDG_CACHE_HOME", folder("cache"))
            .env("XDG_CONFIG_HOME", folder("config"))
            .env("XDG_DATA_HOME", folder("data"))
            .env("XDG_STATE_HOME", folder("state"))
            .env("XDG_RUNTIME_DIR", folder("runtime"))
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success(), "the six kinds were drawn");
        let mut written = Vec::new();
        let mut folders = vec![home.path().to_owned()];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                match path.is_dir() {
                    true => folders.push(path),
                    false => written.push(path),
                }
            }
        }
        assert!(written.is_empty(), "written: {written:?}");
    }

    #[test]
    fn a_source_that_is_no_diagram_says_why() {
        let error = draw("not a diagram at all", &colours()).unwrap_err();
        assert!(!error.is_empty());
    }
}

//! The phone draws this face too (`apps/android/app/src/main/java/org/flottille/app/face`, #2027).
//! Both are held to one fixture, [`FIXTURE`]: every number of the model (its constants, its tables
//! of heads, eyes, expressions, sizes and change lengths, the outlines they give), and scenarios
//! whose drawings the window makes here, frame by frame, through each expression's entry beat and
//! idle life. This test holds the window to it; the phone's `FaceFixtureTest` holds the phone to
//! the same file. CI runs both when either face or the fixture changes (`.github/workflows/ci.yml`,
//! `.github/scripts/pr-tests.sh`).
//!
//! A change of the model is a change of the fixture: `FLOTTILLE_FACE_FIXTURE=write cargo test -p
//! flottille-window --lib face::phone` writes it again, then the phone follows.

use std::fmt::Write as _;

use super::life::{Life, seed_of};
use super::model::{self, Eye, HeadKind, Idle, glint, timing::*};
use super::{Expression, FaceSize, Head};

/// The fixture, beside this file.
const FIXTURE: &str = "src/face/phone.txt";

const EYES: [(Eye, &str); 8] = [
    (Eye::Round, "round"),
    (Eye::Wide, "wide"),
    (Eye::Soft, "soft"),
    (Eye::Focus, "focus"),
    (Eye::Sad, "sad"),
    (Eye::Angry, "angry"),
    (Eye::Happy, "happy"),
    (Eye::Sleep, "sleep"),
];

const SIZES: [(FaceSize, &str); 5] = [
    (FaceSize::Mini, "mini"),
    (FaceSize::Tiny, "tiny"),
    (FaceSize::Small, "small"),
    (FaceSize::Medium, "medium"),
    (FaceSize::Large, "large"),
];

const IDLES: [Idle; 10] = [
    Idle::Breathe,
    Idle::Ponder,
    Idle::Scan,
    Idle::Ask,
    Idle::None,
    Idle::Wave,
    Idle::Sway,
    Idle::Tremble,
    Idle::Fume,
    Idle::Glance,
];

/// The head's colour the scenarios start with, and the one some change to.
const TEAL: [f64; 3] = [57.0, 197.0, 187.0];

/// The scenarios: a face of `seed`, `from` on `head` at `size`, alive or still, drawn every 0.2 s
/// `pre` times, then changed to `to` (and to `head2`, `colour2` when given), then drawn `fine`
/// times every 0.05 s and `coarse` times every 0.4 s, each frame noted.
const SCENARIOS: &[&str] = &[
    "s scan-to-ask seed=golden from=busy to=asking head=cloud size=large alive=1 pre=5 fine=30 coarse=30",
    "s ponder seed=ponder from=asleep to=thinking head=dome size=medium alive=1 pre=5 fine=30 coarse=30",
    "s still-glances seed=row from=asleep to=thinking head=hexagon size=small alive=0 pre=5 fine=30 coarse=60",
    "s breathe seed=breath from=thinking to=asleep head=egg size=large alive=1 pre=5 fine=40 coarse=30",
    "s hop-and-sway seed=hop from=asleep to=done head=pill size=large alive=1 pre=5 fine=40 coarse=30",
    "s shake-and-tremble seed=shake from=busy to=error head=bean size=large alive=1 pre=5 fine=30 coarse=40",
    "s fume seed=fume from=busy to=blocked head=squircle size=medium alive=0 pre=5 fine=40 coarse=40",
    "s fume-alive seed=fume2 from=thinking to=blocked head=tv size=large alive=1 pre=5 fine=40 coarse=40",
    "s loading seed=x from=asleep to=loading head=bean size=small alive=0 pre=5 fine=40 coarse=10",
    "s offline seed=off from=busy to=offline head=eared size=tiny alive=0 pre=5 fine=40 coarse=5",
    "s awake seed=bot-row-face-ada from=asleep to=awake head=dome size=small alive=0 pre=5 fine=30 coarse=60",
    "s awake-alive seed=calm from=thinking to=awake head=cloud size=large alive=1 pre=5 fine=30 coarse=40",
    "s still-breath seed=nap from=thinking to=asleep head=pill size=small alive=0 pre=5 fine=40 coarse=60",
    "s morph seed=morph from=asking to=asking head=circle size=medium alive=1 pre=5 fine=20 coarse=5 head2=cloud colour2=229,83,75",
];

fn put(out: &mut String, key: &str, values: &[f64]) {
    write!(out, "n {key}").unwrap();
    for v in values {
        write!(out, " {v}").unwrap();
    }
    out.push('\n');
}

fn flat(points: &[[f64; 2]]) -> Vec<f64> {
    points.iter().flat_map(|p| [p[0], p[1]]).collect()
}

fn opt(v: Option<f64>) -> [f64; 2] {
    v.map_or([0.0, 0.0], |v| [1.0, v])
}

fn flag(v: bool) -> f64 {
    if v { 1.0 } else { 0.0 }
}

fn expression_named(name: &str) -> Expression {
    Expression::ALL
        .into_iter()
        .find(|e| e.name() == name)
        .unwrap_or_else(|| panic!("no expression {name}"))
}

fn head_named(name: &str) -> Head {
    Head::ALL
        .into_iter()
        .find(|h| h.name() == name)
        .unwrap_or_else(|| panic!("no head {name}"))
}

/// Every number of the model, by name.
fn numbers(out: &mut String) {
    macro_rules! scalars {
        ($($name:ident),* $(,)?) => { $( put(out, stringify!($name), &[$name]); )* };
    }
    scalars!(
        CHANGE,
        TO_ASLEEP,
        TO_OFFLINE,
        FROM_SLEEP,
        TO_ERROR,
        TO_LOADING,
        POSE_C,
        SHAPE_S,
        BLINK_CLOSE,
        BLINK_HOLD,
        BLINK_OPEN,
        BLINK_DOUBLE_GAP,
        BLINK_ON_SACCADE,
        BLINK_INTERVAL_BIAS,
        SACCADE,
        SACCADE_S,
        HEAD_FOLLOW_DELAY,
        HEAD_FOLLOW,
        HOP_ANTICIPATE,
        HOP_RISE,
        HOP_FALL,
        HOP_LAND,
        HOP_SETTLE,
        HOP_HEIGHT,
        SHAKE,
        SHAKE_HZ,
        SHAKE_X,
        SHAKE_ROLL,
        SHAKE_EASE_IN,
        ALERT,
        FUME_TREMBLE_FROM,
        FUME_TREMBLE_TO,
        FUME_TREMBLE_IN,
        FUME_TREMBLE_OUT,
        FUME_YAW_HZ,
        FUME_ROLL_HZ,
        FUME_YAW,
        FUME_ROLL,
        FUME_POP_RISE,
        FUME_POP_FALL,
        FUME_POP,
        STILL_GLANCE_ROLL,
        WAKE,
        BREATH_PERIOD,
        BREATH_DRIFT,
        WAVE_PERIOD,
        WAVE_AMPLITUDE,
        WAVE_RIGHT_LAG,
        SHIMMER,
        SHIMMER_ALPHA,
        SHIMMER_WIDTH,
    );
    put(out, "FUME_EVERY", &FUME_EVERY);
    put(out, "STILL_GLANCE_EVERY", &STILL_GLANCE_EVERY);
    put(out, "STILL_GLANCE_AREA", &flat(&STILL_GLANCE_AREA));
    put(out, "STILL_BREATH_EVERY", &STILL_BREATH_EVERY);
    put(
        out,
        "COVER",
        &[gpui_design_system::motion::COVER.as_secs_f64()],
    );
    put(out, "TOP", &[model::TOP as f64]);
    put(out, "EYE_POINTS", &[model::EYE_POINTS as f64]);
    put(out, "HEAD_POINTS", &[model::HEAD_POINTS as f64]);
    put(out, "HEXAGON", &flat(&model::HEXAGON));
    put(out, "TV", &flat(&model::TV));
    let r = model::REST;
    put(
        out,
        "REST",
        &[
            r.yaw, r.pitch, r.roll, r.gx, r.gy, r.bob, r.hx, r.sx, r.sy, r.drop, r.load,
        ],
    );
    put(out, "EYE_INK", &model::EYE_INK);
    put(out, "VIEW", &model::VIEW);
    put(out, "NEUTRAL", &model::NEUTRAL);
    put(out, "CLOSED_WEIGHT", &[model::CLOSED_WEIGHT]);
    put(out, "AT", &glint::AT);
    put(out, "RADIUS", &[glint::RADIUS]);
    put(out, "OPACITY", &[glint::OPACITY]);
    put(out, "FOLLOW", &[glint::FOLLOW]);
    put(out, "LID_POWER", &[glint::LID_POWER]);
    put(out, "DIM_SIZE", &[glint::DIM_SIZE]);
    put(out, "SECOND_AT", &glint::SECOND_AT);
    put(out, "SECOND_RADIUS", &[glint::SECOND_RADIUS]);
    put(out, "SECOND_OPACITY", &[glint::SECOND_OPACITY]);
    put(out, "FIT_MARGIN", &[glint::FIT_MARGIN]);
    put(out, "FIT_STEPS", &[glint::FIT_STEPS as f64]);
    put(out, "FIT_PUSH", &[glint::FIT_PUSH]);
    put(out, "FIT_FADE_FROM", &[glint::FIT_FADE_FROM]);
    put(out, "FIT_FADE_BAND", &[glint::FIT_FADE_BAND]);

    for head in Head::ALL {
        let def = model::head_def(head);
        let mut values = match def.kind {
            HeadKind::Superellipse {
                a,
                b_top,
                b_bottom,
                n_top,
                n_bottom,
            } => vec![0.0, a, b_top, b_bottom, n_top, n_bottom],
            HeadKind::Stadium { a, r } => vec![1.0, a, r],
            HeadKind::Rounded { core, r } => {
                let mut v = vec![2.0, r];
                v.extend(flat(core));
                v
            }
            HeadKind::Egg { a, b, n, taper } => vec![3.0, a, b, n, taper],
            HeadKind::Bean {
                a,
                b,
                n,
                dent,
                dent_width,
            } => vec![4.0, a, b, n, dent, dent_width],
            HeadKind::Eared {
                a,
                b,
                n,
                ear,
                ear_y,
                ear_width,
            } => vec![5.0, a, b, n, ear, ear_y, ear_width],
            HeadKind::Cloud {
                a,
                b,
                n,
                puff,
                puffs,
            } => vec![6.0, a, b, n, puff, puffs],
        };
        values.extend([def.cx, def.cy, def.eyes_y, def.spread, def.base]);
        put(out, &format!("head.{}", head.name()), &values);
        put(
            out,
            &format!("head.{}.outline", head.name()),
            &flat(&def.outline()),
        );
    }
    for (eye, name) in EYES {
        let d = eye.def();
        let mut values = vec![d.rx, d.ry];
        values.extend(opt(d.top));
        values.push(d.top_slope);
        values.extend(opt(d.bottom));
        put(out, &format!("eye.{name}"), &values);
        for lid in [1.0, 0.85] {
            put(
                out,
                &format!("eye.{name}.outline.{lid}"),
                &flat(&eye.outline(lid)),
            );
        }
    }
    for expression in Expression::ALL {
        let e = model::expression_def(expression);
        let l = e.look;
        let mut values = vec![
            EYES.iter().position(|(eye, _)| *eye == e.eye).unwrap() as f64,
            e.weight,
            l.yaw,
            l.pitch,
            l.roll,
            l.gx,
            l.gy,
            l.bob,
            l.hx,
            l.sx,
            l.sy,
            l.drop,
            l.load,
            IDLES.iter().position(|idle| *idle == e.idle).unwrap() as f64,
        ];
        match e.blink {
            Some((between, double)) => values.extend([1.0, between[0], between[1], double]),
            None => values.extend([0.0, 0.0, 0.0, 0.0]),
        }
        values.extend([e.alpha, e.grey, e.glint, flag(e.calm)]);
        put(out, &format!("expression.{}", expression.name()), &values);
        for to in Expression::ALL {
            put(
                out,
                &format!("change.{}.{}", expression.name(), to.name()),
                &[model::change_length(expression, to)],
            );
        }
    }
    for (size, name) in SIZES {
        let d = model::detail(size);
        put(
            out,
            &format!("detail.{name}"),
            &[
                d.eye,
                d.spread,
                d.weight,
                d.gain,
                d.lid,
                d.glint,
                flag(d.glint2),
            ],
        );
    }
}

/// What one frame of a scenario is noted as: the tilt, the opacity, the blink, the colour, four
/// points of the head where it is drawn, a point of each eye, the outlines' lengths, the glints
/// and the shimmer.
pub(crate) fn frame(d: &super::life::Drawing) -> Vec<f64> {
    let mut v = vec![d.tilt(), d.alpha, d.blink, d.rgb[0], d.rgb[1], d.rgb[2]];
    for at in [0, 12, 24, 36] {
        let p = d.place(d.head[at * d.head.len() / 48]);
        v.extend(p);
    }
    for eye in &d.eyes {
        v.extend(eye[3]);
        v.extend(eye[eye.len() / 2]);
        v.push(eye.len() as f64);
    }
    v.push(d.glints.len() as f64);
    match d.glints.first() {
        Some((points, share, _)) => v.extend([points[0][0], points[0][1], *share]),
        None => v.extend([0.0, 0.0, 0.0]),
    }
    v.push(d.shimmer.len() as f64);
    match d.shimmer.first() {
        Some((points, share)) => v.extend([points[0][0], points[0][1], *share]),
        None => v.extend([0.0, 0.0, 0.0]),
    }
    v
}

/// The value of `key=value` in a scenario's line.
fn field<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    line.split(' ')
        .find_map(|word| word.strip_prefix(key)?.strip_prefix('='))
}

fn count(line: &str, key: &str) -> usize {
    field(line, key).unwrap().parse().unwrap()
}

/// The frames of a scenario, as the window draws them.
fn play(line: &str, out: &mut String) {
    let name = line.split(' ').nth(1).unwrap();
    let size = SIZES
        .iter()
        .find(|(_, n)| *n == field(line, "size").unwrap())
        .unwrap()
        .0;
    let alive = field(line, "alive") == Some("1");
    let mut life = Life::new(
        seed_of(field(line, "seed").unwrap()),
        expression_named(field(line, "from").unwrap()),
        head_named(field(line, "head").unwrap()),
        TEAL,
        size,
    );
    let (pre, fine, coarse) = (
        count(line, "pre"),
        count(line, "fine"),
        count(line, "coarse"),
    );
    for i in 0..pre {
        life.draw(i as f64 * 0.2, false, alive);
    }
    let change = pre as f64 * 0.2;
    life.set(
        expression_named(field(line, "to").unwrap()),
        change,
        alive,
        false,
    );
    if let Some(head) = field(line, "head2") {
        life.set_head(head_named(head), change, false);
    }
    if let Some(colour) = field(line, "colour2") {
        let c: Vec<f64> = colour.split(',').map(|v| v.parse().unwrap()).collect();
        life.set_colour([c[0], c[1], c[2]], change, false);
    }
    let times = (0..fine)
        .map(|i| change + i as f64 * 0.05)
        .chain((0..coarse).map(|i| change + fine as f64 * 0.05 + i as f64 * 0.4));
    for (k, t) in times.enumerate() {
        let d = life.draw(t, false, alive);
        write!(out, "d {name} {k}").unwrap();
        for v in frame(&d) {
            write!(out, " {v}").unwrap();
        }
        out.push('\n');
    }
}

/// The whole fixture, as the window makes it.
fn made() -> String {
    let mut out = String::from(
        "# The face's numbers and drawings, made by the window (`crates/flottille-window/src/face/phone.rs`),\n\
         # read by the phone (`FaceFixtureTest`). Written again by\n\
         # `FLOTTILLE_FACE_FIXTURE=write cargo test -p flottille-window --lib face::phone`.\n",
    );
    // The heads and the palette a bot's look names, the core's, in the window's shades.
    out.push('h');
    for head in flottille_core::bot::FACE_HEADS {
        write!(out, " {head}").unwrap();
    }
    out.push_str("\nc");
    for colour in flottille_core::bot::FACE_COLOURS {
        let (_, _, hex) = crate::machines::COLOURS
            .iter()
            .find(|(key, _, _)| *key == colour)
            .unwrap_or_else(|| panic!("the window has no shade of {colour}"));
        write!(out, " {colour}:{hex:06x}").unwrap();
    }
    out.push('\n');
    numbers(&mut out);
    for line in SCENARIOS {
        out.push_str(line);
        out.push('\n');
        play(line, &mut out);
    }
    out
}

fn path() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(FIXTURE)
}

/// The numbers of a line after its key, or its words for a scenario.
fn parsed(line: &str) -> (String, Vec<f64>) {
    let mut words = line.split(' ');
    let kind = words.next().unwrap_or("");
    match kind {
        "n" => {
            let key = words.next().unwrap().to_owned();
            (
                format!("n {key}"),
                words.map(|w| w.parse().unwrap()).collect(),
            )
        }
        "d" => {
            let key = format!("d {} {}", words.next().unwrap(), words.next().unwrap());
            (key, words.map(|w| w.parse().unwrap()).collect())
        }
        _ => (line.to_owned(), Vec::new()),
    }
}

#[test]
fn the_window_draws_what_the_phones_fixture_says() {
    let made = made();
    if std::env::var("FLOTTILLE_FACE_FIXTURE").as_deref() == Ok("write") {
        std::fs::write(path(), &made).unwrap();
    }
    let kept = std::fs::read_to_string(path()).unwrap_or_else(|e| panic!("{FIXTURE}: {e}"));
    let (made, kept): (Vec<&str>, Vec<&str>) = (made.lines().collect(), kept.lines().collect());
    assert_eq!(
        made.len(),
        kept.len(),
        "{FIXTURE} has {} lines, the window makes {}: write it again (see its header)",
        kept.len(),
        made.len()
    );
    for (ours, theirs) in made.iter().zip(&kept) {
        let ((key, values), (their_key, their_values)) = (parsed(ours), parsed(theirs));
        assert_eq!(key, their_key, "{FIXTURE}: write it again (see its header)");
        assert_eq!(values.len(), their_values.len(), "{key}");
        for (i, (a, b)) in values.iter().zip(&their_values).enumerate() {
            assert!(
                (a - b).abs() <= 1e-9 * a.abs().max(1.0),
                "{key}, value {i}: the window says {a}, {FIXTURE} {b}: write it again and have the phone follow"
            );
        }
    }
}

#[test]
fn the_windows_heads_are_the_cores() {
    assert_eq!(
        Head::ALL.map(Head::name),
        flottille_core::bot::FACE_HEADS,
        "the window's heads, in the core's order"
    );
}

#[test]
fn every_constant_of_the_model_is_in_the_fixture() {
    let source = include_str!("model.rs");
    let source = &source[..source.find("#[cfg(test)]\nmod tests").unwrap()];
    let made = made();
    let mut seen = 0;
    for line in source.lines() {
        let line = line.trim_start();
        let Some(rest) = line
            .strip_prefix("pub(crate) const ")
            .or_else(|| line.strip_prefix("const "))
        else {
            assert!(
                !line.contains("const ") || line.starts_with("//") || line.contains("const fn"),
                "a constant this test cannot read: {line}"
            );
            continue;
        };
        if rest.starts_with("fn ") {
            continue;
        }
        let name = rest
            .split(':')
            .next()
            .filter(|name| {
                !name.is_empty()
                    && name
                        .chars()
                        .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
            })
            .unwrap_or_else(|| panic!("a constant this test cannot read: {line}"));
        assert!(
            made.lines().any(|l| l.starts_with(&format!("n {name} "))),
            "{name} of model.rs is not in the fixture: add it to `numbers`"
        );
        seen += 1;
    }
    assert!(seen > 70, "{seen}");
}

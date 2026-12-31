//! The face's fixture, for a program outside this repository that ports the living face
//! (`docs/reference/face.md`): [`FIXTURE`], attached to every release. Every number of the model (its
//! constants, its tables of heads, eyes, expressions, sizes and change lengths, the outlines they
//! give), the acts a seed gives each expression over two minutes, and scenarios whose drawings the
//! model makes here, frame by frame, through each expression's entry beat and its acts. This test
//! holds the model to it. The phone ports nothing: it draws from this crate (#2471).
//!
//! A change of the model is a change of the fixture: `FLOTTILLE_FACE_FIXTURE=write cargo test -p
//! flottille-face phone::` writes it again.

use std::fmt::Write as _;

use super::life::{Life, seed_of};
use super::model::{self, Eye, HeadKind, MouthMotion, MouthShape, glint, timing::*};
use super::{Expression, FaceSize, Head};

/// The fixture, beside this file.
const FIXTURE: &str = "src/phone.txt";

const EYES: [(Eye, &str); 9] = [
    (Eye::Round, "round"),
    (Eye::Wide, "wide"),
    (Eye::Ease, "ease"),
    (Eye::Keen, "keen"),
    (Eye::Focus, "focus"),
    (Eye::Sad, "sad"),
    (Eye::Stuck, "stuck"),
    (Eye::Happy, "happy"),
    (Eye::Sleep, "sleep"),
];

const SIZES: [(FaceSize, &str); 6] = [
    (FaceSize::Mini, "mini"),
    (FaceSize::Tiny, "tiny"),
    (FaceSize::Small, "small"),
    (FaceSize::Row, "row"),
    (FaceSize::Medium, "medium"),
    (FaceSize::Large, "large"),
];

/// The head's colour the scenarios start with, and the one some change to.
const TEAL: [f64; 3] = [57.0, 197.0, 187.0];

/// The scenarios: a face of `seed`, `from` on `head` at `size`, with a mouth when `mouth=1`, drawn
/// every 0.2 s `pre` times, then changed to `to` (begun `age` seconds before, when given; and to
/// `head2`, `colour2`, the mouth on or off by `mouth2` when given), or reacting with `react`, then
/// drawn `fine` times every 0.05 s and `coarse` times every 0.4 s, each frame noted.
const SCENARIOS: &[&str] = &[
    "s rest seed=bot-row-face-ada from=asleep to=awake head=dome size=row mouth=1 pre=5 fine=60 coarse=60",
    "s rest-plain seed=calm from=busy to=awake head=cloud size=large pre=5 fine=30 coarse=40",
    "s doze seed=nap from=awake to=asleep head=egg size=small mouth=1 pre=5 fine=40 coarse=60",
    "s busy seed=talks from=awake to=busy head=tv size=row mouth=1 pre=5 fine=80 coarse=40",
    "s busy-large seed=scan from=waiting to=busy head=bean size=large mouth=1 pre=5 fine=80 coarse=20",
    "s waiting seed=ponder from=busy to=waiting head=circle size=row mouth=1 pre=5 fine=60 coarse=60",
    "s unread seed=mail from=busy to=unread head=squircle size=row mouth=1 pre=5 fine=80 coarse=80",
    "s unread-tired seed=mail2 from=awake to=unread age=595 head=pill size=medium mouth=1 pre=5 fine=40 coarse=80",
    "s ask seed=golden from=busy to=asking head=cloud size=large mouth=1 pre=5 fine=30 coarse=40",
    "s ask-plain seed=free from=waiting to=asking head=egg size=small pre=5 fine=20 coarse=20",
    "s error seed=shake from=busy to=error head=bean size=row mouth=1 pre=5 fine=60 coarse=40",
    "s blocked seed=fume from=busy to=blocked head=squircle size=medium mouth=1 pre=5 fine=40 coarse=60",
    "s loading seed=x from=asleep to=loading head=hexagon size=small mouth=1 pre=5 fine=60 coarse=20",
    "s offline seed=off from=busy to=offline head=eared size=tiny mouth=1 pre=5 fine=40 coarse=5",
    "s done seed=hop from=busy react=done head=pill size=row mouth=1 pre=5 fine=80 coarse=10",
    "s done-plain seed=hop2 from=waiting react=done head=dome size=large pre=5 fine=80 coarse=10",
    "s broke seed=mo3 from=unread react=error head=tv size=row mouth=1 pre=5 fine=90 coarse=10",
    "s morph seed=morph from=asking to=asking head=circle size=medium pre=5 fine=20 coarse=5 head2=cloud colour2=229,83,75",
    "s mouth-on seed=mo10 from=asking to=awake head=hexagon size=large pre=5 fine=20 coarse=10 mouth2=1",
    "s mouth-off seed=mo11 from=error to=busy head=cloud size=small mouth=1 pre=5 fine=20 coarse=10 mouth2=0",
    "s free-colour seed=free from=waiting to=asking head=egg size=large pre=5 fine=20 coarse=10 free2=12ab34",
    "s free-dark seed=free2 from=busy to=unread head=dome size=medium mouth=1 pre=5 fine=20 coarse=10 free2=1a1a2e",
];

/// The seeds each expression's acts are noted for.
const LIVES: [&str; 3] = ["ada", "grace", "row-7"];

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

fn shape(m: &MouthShape) -> [f64; 8] {
    [
        m.w, m.curve, m.tilt, m.top, m.bottom, m.wave, m.freq, m.phase,
    ]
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

fn look(l: &model::Look) -> [f64; 11] {
    [
        l.yaw, l.pitch, l.roll, l.gx, l.gy, l.bob, l.sy, l.drop, l.squint, l.eyes[0], l.eyes[1],
    ]
}

/// An act's name, as the prototype writes it.
fn act(act: super::acts::Act) -> String {
    let name = format!("{act:?}");
    name[..1].to_lowercase() + &name[1..]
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
        POSE_C,
        SHAPE_S,
        BLINK_CLOSE,
        BLINK_HOLD,
        BLINK_OPEN,
        BLINK_DOUBLE_GAP,
        BLINK_INTERVAL_BIAS,
        BLINK_LAG,
        SACCADE,
        SACCADE_S,
        HEAD_FOLLOW_DELAY,
        HEAD_FOLLOW,
        FOLLOW_ACT,
        GLANCE_MOVES,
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
        GLANCE_ROLL,
        WAKE,
        TIRED_AFTER,
        TIRED_IN,
        DONE_PLAYS,
        ERROR_PLAYS,
        VARIANT,
        MOUTH_GROW_FROM,
        MOUTH_EYES_UP,
        MOUTH_BLINK_NUDGE,
        MOUTH_BLINK_SQUASH,
    );
    put(out, "GLANCE_EVERY", &GLANCE_EVERY);
    put(out, "GLANCE_AREA", &flat(&GLANCE_AREA));
    put(out, "COVER", &[super::COVER.as_secs_f64()]);
    put(out, "TOP", &[model::TOP as f64]);
    put(out, "EYE_POINTS", &[model::EYE_POINTS as f64]);
    put(out, "HEAD_POINTS", &[model::HEAD_POINTS as f64]);
    put(out, "HEXAGON", &flat(&model::HEXAGON));
    put(out, "TV", &flat(&model::TV));
    put(out, "REST", &look(&model::REST));
    put(out, "EYE_INK", &model::EYE_INK);
    put(out, "VIEW", &model::VIEW);
    put(out, "EYE_ANGLE", &[model::EYE_ANGLE]);
    put(out, "TURN", &[model::TURN]);
    put(out, "START", &[model::START]);
    put(out, "NEUTRAL", &model::NEUTRAL);
    put(out, "FREE_LIGHTNESS", &model::FREE_LIGHTNESS);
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
    put(out, "MOUTH_BASE", &shape(&model::MOUTH_BASE));
    put(out, "SQUINT", &model::SQUINT);
    let d = model::DONE;
    put(
        out,
        "DONE",
        &[
            d.squash,
            d.puff_at,
            d.puff_for,
            d.puff_w,
            d.puff_h,
            d.squint,
            d.squint_at,
            d.squint_in,
            d.nod_at,
            d.nod_for,
            d.nod_pitch,
            d.nod_bob,
        ],
    );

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
            HeadKind::Corners { .. } => unreachable!("a head of the new faces alone"),
        };
        values.extend([
            def.cx,
            def.cy,
            def.eyes_y,
            def.spread,
            def.base,
            def.mouth_y,
        ]);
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
        let mut values = vec![
            EYES.iter().position(|(eye, _)| *eye == e.eye).unwrap() as f64,
            e.weight,
        ];
        values.extend(look(&e.look));
        match e.blink {
            Some((between, double)) => values.extend([1.0, between[0], between[1], double]),
            None => values.extend([0.0, 0.0, 0.0, 0.0]),
        }
        values.extend([e.alpha, e.grey, e.glint, flag(e.calm)]);
        put(out, &format!("expression.{}", expression.name()), &values);
        // Its acts: `<act> <weight>` pairs, their times, what opens it.
        if let Some(life) = e.life {
            write!(out, "a {}", expression.name()).unwrap();
            for v in [life.every[0], life.every[1], life.first] {
                write!(out, " {v}").unwrap();
            }
            let start = life.start.map_or("none".to_owned(), act);
            write!(out, " {start}").unwrap();
            for (name, weight) in life.acts {
                write!(out, " {}:{weight}", act(*name)).unwrap();
            }
            out.push('\n');
        }
        let m = model::mouth_def(expression);
        let mut values = shape(&m.shape).to_vec();
        values.extend([m.weight, m.alpha]);
        values.extend(match m.motion {
            MouthMotion::Still => vec![0.0],
            MouthMotion::Follow(follow) => vec![1.0, follow],
            MouthMotion::Pop { from, duration, s } => vec![2.0, from, duration, s],
            MouthMotion::Wobble(shake) => vec![3.0, shake],
            MouthMotion::Clench { jitter, hz } => vec![4.0, jitter, hz],
            MouthMotion::Settle => vec![5.0],
        });
        put(out, &format!("mouth.{}", expression.name()), &values);
        put(
            out,
            &format!("mouth.{}.outline", expression.name()),
            &flat(&m.shape.outline()),
        );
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
                d.mouth,
                d.mouth_wave,
            ],
        );
    }
}

/// What one frame of a scenario is noted as: the tilt, the opacity, the blink, the colour, four
/// points of the head where it is drawn, a point of each eye, the outlines' lengths, the glints
/// and the mouth.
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
    v.extend([d.mouth.len() as f64, d.mouth_alpha]);
    match d.mouth.len() {
        0 => v.extend([0.0; 4]),
        n => v.extend([d.mouth[0], d.mouth[n / 2]].into_iter().flatten()),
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

/// The frames of a scenario, as the model draws them.
fn play(line: &str, out: &mut String) {
    let name = line.split(' ').nth(1).unwrap();
    let size = SIZES
        .iter()
        .find(|(_, n)| *n == field(line, "size").unwrap())
        .unwrap()
        .0;
    let mut life = Life::new(
        seed_of(field(line, "seed").unwrap()),
        expression_named(field(line, "from").unwrap()),
        head_named(field(line, "head").unwrap()),
        TEAL,
        size,
    );
    if field(line, "mouth") == Some("1") {
        life.set_mouth(true, 0.0, true);
    }
    let (pre, fine, coarse) = (
        count(line, "pre"),
        count(line, "fine"),
        count(line, "coarse"),
    );
    for i in 0..pre {
        life.draw(i as f64 * 0.2, false);
    }
    let change = pre as f64 * 0.2;
    if let Some(to) = field(line, "to") {
        let age: f64 = field(line, "age").map_or(0.0, |age| age.parse().unwrap());
        life.say(expression_named(to), change - age, change, false);
    }
    if let Some(kind) = field(line, "react") {
        life.react(expression_named(kind), change, false);
    }
    if let Some(head) = field(line, "head2") {
        life.set_head(head_named(head), change, false);
    }
    if let Some(colour) = field(line, "colour2") {
        let c: Vec<f64> = colour.split(',').map(|v| v.parse().unwrap()).collect();
        life.set_colour([c[0], c[1], c[2]], change, false);
    }
    if let Some(hex) = field(line, "free2") {
        life.set_colour(model::free_shade(rgb_of_hex(hex)), change, false);
    }
    if let Some(mouth) = field(line, "mouth2") {
        life.set_mouth(mouth == "1", change, false);
    }
    let times = (0..fine)
        .map(|i| change + i as f64 * 0.05)
        .chain((0..coarse).map(|i| change + fine as f64 * 0.05 + i as f64 * 0.4));
    for (k, t) in times.enumerate() {
        life.settle(t, false);
        let d = life.draw(t, false);
        write!(out, "d {name} {k}").unwrap();
        for v in frame(&d) {
            write!(out, " {v}").unwrap();
        }
        out.push('\n');
    }
}

/// The acts of `expression` for `seed` over two minutes, looked at twenty times a second, each
/// `<when>:<act>.<way>` (no way for one written on the spot); eleven minutes for an unread message,
/// which is tired after ten.
fn lived(expression: Expression, seed: &str, out: &mut String) {
    let mut life = Life::new(seed_of(seed), expression, Head::Egg, TEAL, FaceSize::Row);
    let mut last = None;
    let seconds = match expression {
        Expression::Unread => 660,
        _ => 120,
    };
    write!(out, "l {} {seed}", expression.name()).unwrap();
    for frame in 0..seconds * 20 {
        life.sketch(f64::from(frame) / 20.0, false);
        if let Some((name, way, at)) = life.act().filter(|act| last != Some(*act)) {
            last = Some((name, way, at));
            let way = if way == 0 {
                String::new()
            } else {
                format!(".{way}")
            };
            write!(out, " {at}:{}{way}", act(name)).unwrap();
        }
    }
    out.push('\n');
}

/// The free colours the fixture holds the rule to: one in the band (its own shade), two too dark,
/// one too light, black and white.
const FREE: [&str; 6] = ["7b4fd6", "12ab34", "1a1a2e", "a0c4ff", "000000", "ffffff"];

/// `rrggbb` in 0–255 sRGB.
fn rgb_of_hex(hex: &str) -> [f64; 3] {
    let v = u32::from_str_radix(hex, 16).unwrap();
    [(v >> 16) & 0xff, (v >> 8) & 0xff, v & 0xff].map(f64::from)
}

/// The whole fixture, as the model makes it.
fn made() -> String {
    let mut out = String::from(
        "# The face's numbers and drawings, made by its crate (`crates/flottille-face/src/phone.rs`),\n\
         # for a program that ports it (`docs/reference/face.md`). Written again by\n\
         # `FLOTTILLE_FACE_FIXTURE=write cargo test -p flottille-face phone::`.\n",
    );
    // The heads and the palette a bot's look names, the core's, in the window's shades.
    out.push('h');
    for head in flottille_core::bot::FACE_HEADS {
        write!(out, " {head}").unwrap();
    }
    out.push_str("\nc");
    for colour in flottille_core::bot::FACE_COLOURS {
        let (_, hex) = crate::PALETTE
            .iter()
            .find(|(key, _)| *key == colour)
            .unwrap_or_else(|| panic!("the palette has no shade of {colour}"));
        write!(out, " {colour}:{hex:06x}").unwrap();
    }
    // The rule's shade of a few free colours.
    out.push_str("\nf");
    for hex in FREE {
        let [r, g, b] = model::free_shade(rgb_of_hex(hex));
        write!(out, " {hex}:{r},{g},{b}").unwrap();
    }
    out.push('\n');
    numbers(&mut out);
    for expression in Expression::ALL {
        if model::expression_def(expression).life.is_some() {
            for seed in LIVES {
                lived(expression, seed, &mut out);
            }
        }
    }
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
fn a_seed_gives_the_acts_the_fixture_says() {
    let kept = std::fs::read_to_string(path()).unwrap_or_else(|e| panic!("{FIXTURE}: {e}"));
    let lives: Vec<&str> = kept.lines().filter(|line| line.starts_with("l ")).collect();
    let mut made = String::new();
    for line in &lives {
        let mut words = line.split(' ').skip(1);
        let (expression, seed) = (words.next().unwrap(), words.next().unwrap());
        lived(expression_named(expression), seed, &mut made);
    }
    assert_eq!(made.lines().collect::<Vec<_>>(), lives);
    let live = Expression::ALL
        .iter()
        .filter(|e| model::expression_def(**e).life.is_some());
    assert_eq!(lives.len(), live.count() * LIVES.len());
}

#[test]
fn the_model_draws_what_the_fixture_says() {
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
    // Windows' own powers of an `f32` round otherwise than those the fixture was written with.
    let close = if cfg!(windows) { 1e-6 } else { 1e-9 };
    for (ours, theirs) in made.iter().zip(&kept) {
        let ((key, values), (their_key, their_values)) = (parsed(ours), parsed(theirs));
        assert_eq!(key, their_key, "{FIXTURE}: write it again (see its header)");
        assert_eq!(values.len(), their_values.len(), "{key}");
        for (i, (a, b)) in values.iter().zip(&their_values).enumerate() {
            assert!(
                (a - b).abs() <= close * a.abs().max(1.0),
                "{key}, value {i}: the window says {a}, {FIXTURE} {b}: write it again (see its header)"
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
            .or_else(|| line.strip_prefix("pub const "))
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
    assert!(seen > 60, "{seen}");
}

#[test]
fn the_windows_expressions_are_the_cores() {
    assert_eq!(
        Expression::ALL.map(Expression::name),
        flottille_core::bot::FACE_EXPRESSIONS,
        "the window's expressions, in the core's order"
    );
}

/// `docs/reference/face.md` says what each kind of line of the fixture is: an outside client
/// ports the face from it, against the fixture of its version.
#[test]
fn every_line_kind_of_the_fixture_is_documented() {
    let doc = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/reference/face.md");
    let doc = std::fs::read_to_string(&doc).unwrap_or_else(|e| panic!("{}: {e}", doc.display()));
    let made = made();
    let kinds: std::collections::BTreeSet<&str> = made
        .lines()
        .map(|line| line.split(' ').next().unwrap_or(""))
        .collect();
    assert!(kinds.len() >= 8, "{kinds:?}");
    for kind in kinds {
        assert!(
            doc.contains(&format!("| `{kind}` |")),
            "docs/reference/face.md does not document the lines of kind `{kind}` of {FIXTURE}"
        );
    }
}

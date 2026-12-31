//! The new faces (#2695), held to the validated prototype by what it draws at rest (`redrawn.txt`), and
//! to what every one of them must be: whole, in one piece, and read by its expression alone.

use super::geometry::{edge_distance, inside};
use super::life::{Drawing, Life, Rgb};
use super::look::{Eyes, Style, Temper, Top};
use super::model::P;
use super::pieces::NEW_PIECES;
use super::worn::bounds;
use super::{EYE_INK, Expression, FaceSize, Head, PALETTE};

const FIXTURE: &str = include_str!("redrawn.txt");
const TEAL: Rgb = [57.0, 197.0, 187.0];

fn rgb_of(hex: u32) -> Rgb {
    [(hex >> 16) & 0xff, (hex >> 8) & 0xff, hex & 0xff].map(f64::from)
}

fn pieces(family: &str) -> &'static [&'static str] {
    NEW_PIECES.iter().find(|(key, _)| *key == family).unwrap().1
}

fn face(expression: Expression, head: Head, style: Style, size: FaceSize) -> Life {
    Life::of(1, expression, (head, TEAL), true, style, size)
}

fn style(pieces: &[(&str, &str)]) -> Style {
    let mut style = Style::default();
    for (family, piece) in pieces {
        style.wear(family, piece);
    }
    style
}

/// The box of an outline and its area.
fn measured(points: &[P]) -> [f64; 5] {
    let next = points.iter().cycle().skip(1);
    let twice: f64 = (points.iter().zip(next))
        .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
        .sum();
    let [left, top, right, bottom] = bounds(points);
    [left, top, right, bottom, twice.abs() / 2.0]
}

/// The face of a `w` line at rest, and its lines but the first.
fn drawn(line: &str) -> Drawing {
    let said = |key: &str| {
        let mut words = line.split(' ').filter_map(|word| word.split_once('='));
        words.find_map(|(of, name)| (of == key).then_some(name))
    };
    let shade = PALETTE
        .iter()
        .find(|(name, _)| Some(*name) == said("colour"));
    let mut life = Life::of(
        1,
        Expression::named(said("expression").unwrap()).unwrap(),
        (
            Head::redrawn(said("head").unwrap()).unwrap(),
            rgb_of(shade.unwrap().1),
        ),
        true,
        Style::redrawn(said),
        FaceSize::of_side(said("size").unwrap().parse().unwrap()),
    );
    life.draw(0.0, true)
}

#[test]
fn each_piece_is_drawn_as_the_prototype() {
    let mut faces: Vec<(&str, Vec<&str>)> = Vec::new();
    for line in FIXTURE.lines().filter(|line| !line.starts_with('#')) {
        match line.starts_with("w ") {
            true => faces.push((line, Vec::new())),
            false => faces.last_mut().unwrap().1.push(line),
        }
    }
    for (family, names) in NEW_PIECES {
        for name in names {
            let word = format!(" {family}={name} ");
            assert!(faces.iter().any(|(line, _)| line.contains(&word)), "{word}");
        }
    }
    // Each expression at each size, on a dark head and on a light one.
    for expression in Expression::ALL {
        for side in [16, 22, 40, 50, 128] {
            for colour in ["red", "yellow"] {
                let (said, colour) = (
                    format!(" expression={} size={side}", expression.name()),
                    format!(" colour={colour} "),
                );
                let mut lines = faces.iter().map(|(line, _)| line);
                assert!(
                    lines.any(|line| line.ends_with(&said) && line.contains(&colour)),
                    "{said}{colour}"
                );
            }
        }
    }
    let mut wrong = Vec::new();
    for (line, due) in &faces {
        let d = drawn(line);
        let ([x, y], roll, [sx, sy]) = d.moved();
        let mut ours = vec![("at", [x, y, roll, sx, sy], [0.0; 3], 0.0)];
        // The lights are the last there.
        let (lights, layers): (Vec<_>, Vec<_>) =
            (d.layers().into_iter()).partition(|layer| layer.part == "glint");
        for layer in layers.into_iter().chain(lights) {
            let points = layer.outlines[0];
            let (kind, points) = match layer.part {
                "glint" => ("light", points),
                "eye" => {
                    let slot = usize::from(std::ptr::eq(points, &d.eyes[1][..]));
                    ("eye", &d.visible[slot][..])
                }
                "head" | "mouth" => (layer.part, points),
                _ => ("fill", points),
            };
            ours.push((kind, measured(points), layer.rgb, layer.alpha));
        }
        if ours.len() != due.len() {
            wrong.push(format!("{line}\n  {} drawn, not {}", ours.len(), due.len()));
            continue;
        }
        for (due, (kind, box_of, rgb, alpha)) in due.iter().zip(ours) {
            let words: Vec<&str> = due.split(' ').collect();
            let numbers = |from: usize| -> Vec<f64> {
                words[from..]
                    .iter()
                    .map(|word| word.parse().unwrap())
                    .collect()
            };
            let near = |a: f64, b: f64, by: f64| (a - b).abs() <= by;
            let same = kind == words[0]
                && match kind {
                    "at" => numbers(1)
                        .iter()
                        .zip(box_of)
                        .all(|(a, b)| near(*a, b, 2e-3)),
                    _ => {
                        let due_rgb = rgb_of(u32::from_str_radix(words[1], 16).unwrap());
                        let due = numbers(2);
                        // The stroke of a mouth is in ours: its middle is the same.
                        let middle = |b: &[f64]| [(b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0];
                        let boxed = match kind {
                            "mouth" => (middle(&due[1..]).into_iter())
                                .zip(middle(&box_of))
                                .all(|(a, b)| near(a, b, 0.12)),
                            _ => {
                                (due[1..5].iter().zip(box_of)).all(|(a, b)| near(*a, b, 0.12))
                                    && near(due[5], box_of[4], 0.15 + due[5] * 0.03)
                            }
                        };
                        (0..3).all(|i| near(due_rgb[i], rgb[i], 1.01))
                            && near(due[0], alpha, 0.011)
                            && boxed
                    }
                };
            if !same {
                wrong.push(format!(
                    "{line}\n  {due}\n  {kind} {rgb:.0?} {alpha:.2} {box_of:.2?}"
                ));
                break;
            }
        }
    }
    let most: Vec<&String> = wrong.iter().take(16).collect();
    assert!(
        wrong.is_empty(),
        "{} of {} wrong: {most:#?}",
        wrong.len(),
        faces.len()
    );
}

/// Every top on every head, the other families in turn over them.
fn looks() -> impl Iterator<Item = (Head, Style)> {
    let tops = pieces("top").iter().enumerate();
    tops.flat_map(|(i, top)| {
        Head::REDRAWN.into_iter().enumerate().map(move |(j, head)| {
            let mut style = Style::default();
            for (nth, family) in ["hair", "outfit", "beard", "glasses", "mark", "eyes"]
                .into_iter()
                .enumerate()
            {
                let names = pieces(family);
                style.wear(family, names[(i * (nth + 1) + j) % names.len()]);
            }
            style.wear("top", top);
            (head, style)
        })
    })
}

/// Whether two outlines touch, or are less than half a unit apart, as a leaf is from its stem.
fn touch(a: &[P], b: &[P]) -> bool {
    let near = |a: &[P], b: &[P]| {
        a.iter()
            .step_by(2)
            .any(|p| inside(*p, b) || edge_distance(b, *p).0 > -0.5)
    };
    let ([l, t, r, u], [m, v, s, w]) = (bounds(a), bounds(b));
    l <= s + 0.5 && m <= r + 0.5 && t <= w + 0.5 && v <= u + 0.5 && (near(a, b) || near(b, a))
}

#[test]
fn every_piece_on_every_head_neither_floats_nor_is_cut() {
    for (head, look) in looks() {
        for expression in Expression::ALL {
            // Those that sink and rise the most.
            let own = matches!(expression, Expression::Awake | Expression::Busy);
            let tempers = [Temper::Shy, Temper::Proud, Temper::Dreamy, Temper::Gloomy];
            let tempers = tempers.into_iter().filter(|_| own).map(Some);
            for temper in tempers.chain([None]) {
                let style = Style { temper, ..look };
                for size in [FaceSize::Small, FaceSize::Large] {
                    let d = face(expression, head, style, size).draw(0.0, true);
                    let past = d.past();
                    assert!(
                        past.iter().all(|past| *past <= 1e-6),
                        "{style:?} on {head:?}, {expression:?}, {size:?}: cut, {past:.2?}"
                    );
                }
            }
        }
        let d = face(Expression::Awake, head, look, FaceSize::Large).draw(0.0, true);
        let layers = d.layers();
        let worn = layers.iter().filter(|layer| layer.part != "glint");
        let mut apart: Vec<&[P]> = worn.map(|layer| layer.outlines[0]).collect();
        let at = apart
            .iter()
            .position(|points| std::ptr::eq(*points, &d.head[..]));
        let mut held = vec![apart.remove(at.unwrap())];
        let mut from = 0;
        while from < held.len() {
            let (on, left) = apart.into_iter().partition(|part| touch(part, held[from]));
            apart = left;
            let on: Vec<&[P]> = on;
            held.extend(on);
            from += 1;
        }
        let floats: Vec<[f64; 4]> = apart.iter().map(|part| bounds(part)).collect();
        assert!(floats.is_empty(), "{look:?} on {head:?}: {floats:.1?}");
    }
}

#[test]
fn every_piece_of_the_other_families_is_whole_on_every_head() {
    for (family, names) in NEW_PIECES.iter().filter(|(family, _)| *family != "head") {
        for piece in *names {
            for head in Head::REDRAWN {
                let style = style(&[("hair", "short"), (family, piece)]);
                let past = face(Expression::Asking, head, style, FaceSize::Large)
                    .draw(0.0, true)
                    .past();
                assert!(past.iter().all(|past| *past <= 1e-6), "{piece} on {head:?}");
            }
        }
    }
}

#[test]
fn each_state_is_read_without_a_colour_nor_a_sign() {
    let look = style(&[
        ("top", "captain"),
        ("hair", "fringe"),
        ("glasses", "round"),
        ("outfit", "apron"),
        ("temper", "calm"),
    ]);
    let mut seen: Vec<(Expression, Vec<P>)> = Vec::new();
    let mut worn: Option<Vec<(&str, Rgb)>> = None;
    for expression in Expression::ALL {
        let d = face(expression, Head::Circle, look, FaceSize::Small).draw(0.0, true);
        if expression != Expression::Offline {
            // The same things in the same colours whatever it says: nothing comes to say it. Its
            // eyes are white or shut, which is theirs to say.
            let parts: Vec<_> = (d.layers().iter())
                .filter(|layer| !["glint", "eye", "within"].contains(&layer.part))
                .map(|layer| (layer.part, layer.rgb))
                .collect();
            assert_eq!(*worn.get_or_insert(parts.clone()), parts, "{expression:?}");
        }
        // Its eyes and its mouth where they are drawn, and nothing else, tell it from each other.
        let features = d.eyes.iter().chain([&d.mouth]);
        let boxes = features.flat_map(|outline| {
            let placed: Vec<P> = outline.iter().map(|p| d.place(*p)).collect();
            let [x0, y0, x1, y1] = bounds(&placed);
            [[x0, y0], [x1, y1]]
        });
        let boxes: Vec<P> = boxes.collect();
        for (other, theirs) in &seen {
            let far: f64 = (boxes.iter().zip(theirs))
                .map(|(a, b)| (a[0] - b[0]).abs() + (a[1] - b[1]).abs())
                .sum();
            assert!(
                far > 1.0,
                "{expression:?} and {other:?} look alike: {far:.2}"
            );
        }
        seen.push((expression, boxes));
    }
}

/// Each expression on each head, the eyes in turn over them.
fn everywhere() -> impl Iterator<Item = (Expression, Head, &'static str, FaceSize)> {
    let eyes = pieces("eyes").iter().cycle();
    let heads = Expression::ALL
        .into_iter()
        .flat_map(|expression| Head::REDRAWN.map(|head| (expression, head)));
    let sizes = [FaceSize::Small, FaceSize::Large, FaceSize::Row].into_iter();
    (heads.zip(eyes).zip(sizes.cycle()))
        .map(|(((expression, head), eyes), size)| (expression, head, *eyes, size))
}

/// The times of 25 seconds of life at which a face is looked at: never twice at the same place of
/// a move that comes again.
fn a_while() -> impl Iterator<Item = f64> {
    (0..230).map(|frame| f64::from(frame) * 0.109)
}

/// How far the points of `outline` go past `of`, 0 when none does.
fn past(outline: &[P], of: &[P]) -> f64 {
    let far = outline.iter().filter(|p| !inside(**p, of));
    far.map(|p| -edge_distance(of, *p).0).fold(0.0, f64::max)
}

#[test]
fn over_25_seconds_the_mouth_is_never_outside_of_the_patch_of_a_beard() {
    for (expression, head, eyes, size) in everywhere() {
        let look = style(&[("beard", "short"), ("eyes", eyes), ("temper", "lively")]);
        let mut life = face(expression, head, look, size);
        for t in a_while() {
            let d = life.draw(t, false);
            // Its beard, then the patch of skin in it.
            let [_, patch] = &d.over[..] else {
                panic!("{:?}", d.over.len());
            };
            assert_eq!(patch.rgb, d.rgb);
            let past = past(&d.mouth, &patch.points);
            assert_eq!(past, 0.0, "{expression:?} on {head:?}, {size:?}, at {t:.2}");
        }
    }
}

#[test]
fn without_a_mouth_the_patch_of_a_beard_is_where_it_would_be() {
    let look = style(&[("beard", "short")]);
    let patch = |mouth: bool| {
        let (of, size) = ((Head::Circle, TEAL), FaceSize::Large);
        let mut life = Life::of(1, Expression::Awake, of, mouth, look, size);
        let d = life.draw(0.0, true);
        assert_eq!(d.mouth.is_empty(), !mouth);
        bounds(&d.over[1].points)
    };
    // As large as the least there is, about the same middle: a mouth grows from there.
    let middle = |[x0, y0, x1, y1]: [f64; 4]| [(x0 + x1) / 2.0, (y0 + y1) / 2.0];
    let (with, without) = (patch(true), patch(false));
    let ([x, y], [u, v]) = (middle(with), middle(without));
    assert!((x - u).hypot(y - v) < 0.3, "{with:?}, {without:?}");
    assert!(without[2] - without[0] > 5.7 && without[3] - without[1] > 3.0);
}

#[test]
fn on_each_head_at_five_turns_no_point_of_an_outfit_goes_past_the_cloth() {
    let outfits = pieces("outfit").iter().filter(|name| **name != "none");
    for outfit in outfits {
        for head in Head::REDRAWN {
            for size in [FaceSize::Small, FaceSize::Large] {
                let look = style(&[("outfit", outfit)]);
                let mut life = face(Expression::Awake, head, look, size);
                let sketch = life.sketch(0.0, true);
                for yaw in [-1.0, -0.5, 0.0, 0.5, 1.0] {
                    let d = life.build(&sketch.turned(yaw));
                    // The cloth is the head's own outline, a little over half a unit larger.
                    for (nth, part) in d.over.iter().enumerate() {
                        let far = past(&part.points, &d.head);
                        assert!(
                            far < 0.56,
                            "{outfit} on {head:?}, turned by {yaw}: {far:.2} past, part {nth}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn over_25_seconds_the_pupil_and_its_light_are_never_outside_of_the_eye() {
    for (expression, head, eyes, size) in everywhere() {
        let look = style(&[("eyes", eyes), ("temper", "dreamy")]);
        let mut life = face(expression, head, look, size);
        let mut looked = 0;
        for t in a_while() {
            let d = life.draw(t, false);
            let what = format!("{expression:?} on {head:?}, {eyes}, {size:?}, at {t:.2}");
            for slot in 0..2 {
                let lights = d.glints.iter().filter(|(_, _, of)| *of == slot);
                let lights = lights.map(|(points, _, _)| points);
                let pupil = d.within[slot].iter().map(|pupil| &pupil.points);
                for part in pupil.chain(lights) {
                    let past = past(part, &d.visible[slot]);
                    // What a cut on the edge itself is rounded by.
                    assert!(past < 1e-6, "{what}: {past}");
                }
                looked += d.within[slot].len();
            }
        }
        let shut = [Expression::Asleep, Expression::Offline, Expression::Done];
        assert!(
            looked > 0 || shut.contains(&expression),
            "{expression:?} on {head:?} has no pupil"
        );
    }
}

#[test]
fn over_25_seconds_the_lids_never_pass_the_head() {
    for (expression, head, eyes, size) in everywhere() {
        // Under the brow of a hat, the head is what the hat leaves of it.
        for top in ["none", "cook"] {
            let look = style(&[("eyes", eyes), ("spacing", "wide"), ("top", top)]);
            let mut life = face(expression, head, look, size);
            for t in a_while().step_by(2) {
                let d = life.draw(t, false);
                for lids in d.under.iter().flatten() {
                    let past = past(&lids.points, &d.head);
                    let what = format!("{expression:?} on {head:?}, {eyes}, {size:?}, {top}");
                    assert!(past < 1e-6, "{what}, at {t:.2}: {past}");
                }
            }
        }
    }
}

#[test]
fn an_eye_is_white_but_nearly_shut_asleep_or_just_finished() {
    let eyes = |d: &Drawing| -> Vec<(Rgb, usize)> {
        let layers = d.layers();
        let eyes = layers.iter().filter(|layer| layer.part == "eye");
        let within = d.within.iter().map(Vec::len);
        eyes.map(|eye| eye.rgb).zip(within).collect()
    };
    const WHITE: Rgb = [250.0, 251.0, 253.0];
    for (_, hex) in PALETTE {
        for expression in Expression::ALL {
            let (of, look) = ((Head::Circle, rgb_of(hex)), Style::default());
            let mut life = Life::of(1, expression, of, true, look, FaceSize::Small);
            let due = match expression {
                Expression::Asleep | Expression::Offline | Expression::Done => (EYE_INK, 0),
                _ => (WHITE, 1),
            };
            let d = life.draw(0.0, true);
            assert_eq!(eyes(&d), [due; 2], "{expression:?}");
        }
    }
    // In a blink it goes from one to the other, the pupil with it.
    let mut life = face(
        Expression::Awake,
        Head::Circle,
        Style::default(),
        FaceSize::Large,
    );
    let (mut white, mut shut) = (0, 0);
    for frame in 0..1500 {
        let d = life.draw(f64::from(frame) / 60.0, false);
        white += usize::from(eyes(&d) == [(WHITE, 1); 2]);
        if d.blink == 1.0 {
            shut += 1;
            assert!(eyes(&d).contains(&(EYE_INK, 0)));
        }
    }
    assert!(white > 1000 && shut > 2, "{white} {shut}");
}

#[test]
fn a_new_face_is_calmer_than_todays() {
    for expression in Expression::ALL {
        let mut new = face(expression, Head::Circle, Style::default(), FaceSize::Large);
        let mut was = Life::new(1, expression, Head::Circle, TEAL, FaceSize::Large);
        was.set_mouth(true, 0.0, true);
        let far = |life: &mut Life| {
            let (mut far, mut open, mut glints) = ([0.0_f64; 3], 0.0_f64, 0);
            let mut acts = Vec::new();
            for frame in 0..6000 {
                let d = life.draw(f64::from(frame) / 20.0, false);
                let ([x, y], roll, _) = d.moved();
                far = [
                    far[0].max(x.abs()),
                    far[1].max(y.abs()),
                    far[2].max(roll.abs()),
                ];
                let [_, top, _, bottom] = bounds(&d.mouth);
                open = open.max(bottom - top);
                let began = life.act().map(|(_, _, began)| began);
                if began != acts.last().copied() {
                    acts.extend(began);
                }
                glints = glints.max(d.glints.len());
            }
            (far, open, acts.len(), glints)
        };
        let (a, open, acts, glints) = far(&mut new);
        let (b, was_open, were, _) = far(&mut was);
        assert!(glints <= 2, "{expression:?}: one glint an eye, {glints}");
        for i in 0..3 {
            // Its acts are drawn by chance, each as far as it likes: no two lives are alike.
            assert!(a[i] <= b[i] * 1.15 + 0.05, "{expression:?}: {a:?}, {b:?}");
        }
        assert!(
            open <= was_open + 0.05,
            "{expression:?}: {open}, {was_open}"
        );
        assert!(acts <= were, "{expression:?} has {acts} acts, {were}");
        if matches!(expression, Expression::Awake | Expression::Busy) {
            assert!(
                a[2] < b[2] * 0.7,
                "{expression:?} tilts {} and {}",
                a[2],
                b[2]
            );
            assert!(acts < were, "{expression:?} has {acts} acts, {were}");
        }
    }
}

#[test]
fn a_change_of_expression_never_overshoots() {
    let mut life = face(
        Expression::Awake,
        Head::Circle,
        Style::default(),
        FaceSize::Large,
    );
    life.quieten();
    let tilt = |life: &mut Life, t: f64| life.draw(t, false).tilt();
    let from = tilt(&mut life, 1.0);
    life.say(Expression::Asking, 1.0, 1.0, false);
    life.quieten();
    let to = {
        let mut still = life.clone();
        still.draw(1.0, true).tilt()
    };
    let mut last = from;
    for frame in 0..=30 {
        let now = tilt(&mut life, 1.0 + f64::from(frame) / 60.0);
        assert!(now <= last + 1e-9 && now >= to - 1e-9, "{from} {now} {to}");
        last = now;
    }
}

#[test]
fn at_rest_a_new_face_asks_for_no_frame() {
    let look = style(&[
        ("top", "cook"),
        ("hair", "curls"),
        ("glasses", "square"),
        ("beard", "short"),
        ("outfit", "jersey"),
        ("temper", "calm"),
    ]);
    let mut life = face(Expression::Awake, Head::Egg, look, FaceSize::Large);
    let (mut still, mut runs, mut before) = (0, 0, None);
    for frame in 0..18_000 {
        let t = f64::from(frame) / 30.0;
        let sketch = life.sketch(t, false);
        if life.moving(t) {
            before = None;
            continue;
        }
        // Nothing is drawn again while nothing is due.
        assert!(before.is_none_or(|before| before == sketch), "at {t}");
        assert!(life.next_event(t, false).is_some_and(|at| at > t), "at {t}");
        runs += usize::from(before.is_none());
        before = Some(sketch);
        still += 1;
    }
    assert!(
        still > 9_000 && runs > 20,
        "{still} frames still, {runs} times"
    );
}

#[test]
fn what_is_put_on_grows_in_and_its_colour_eases() {
    let mut life = face(
        Expression::Offline,
        Head::Tv,
        Style::default(),
        FaceSize::Large,
    );
    let wide = |life: &mut Life, t: f64| {
        let d = life.draw(t, false);
        let fills = d.back.iter().chain(&d.over).chain(&d.front);
        let boxes = fills.map(|fill| bounds(&fill.points));
        boxes.map(|[x0, _, x1, _]| x1 - x0).fold(0.0, f64::max)
    };
    for (family, piece) in [
        ("hair", "curls"),
        ("glasses", "round"),
        ("beard", "short"),
        ("outfit", "apron"),
        ("top", "gardener"),
    ] {
        life.set_style(style(&[(family, piece)]), 1.0, true);
        life.set_style(Style::default(), 1.0, true);
        assert_eq!(wide(&mut life, 1.0), 0.0, "{piece}");
        life.set_style(style(&[(family, piece)]), 1.0, false);
        assert!(life.moving(1.0), "{piece}");
        let [none, small, whole] = [1.1, 1.22, 2.0].map(|t| wide(&mut life, t));
        assert!(none == 0.0 && small > 0.0 && small < whole, "{piece}");
        assert!(!life.moving(2.0), "{piece}");
    }
    life.set_style(style(&[("hair", "curls")]), 2.0, true);
    let ink = |life: &mut Life, t: f64| life.draw(t, false).back[0].rgb[0];
    let was = ink(&mut life, 2.0);
    let blond = style(&[("hair", "curls"), ("hair_colour", "blond")]);
    life.set_style(blond, 2.0, false);
    let (mid, end) = (ink(&mut life, 2.2), ink(&mut life, 3.0));
    assert!(was < mid && mid < end, "{was}, {mid}, {end}");
}

#[test]
fn a_hat_never_has_the_colour_of_the_head() {
    let hats = pieces("top").iter().filter_map(|name| Top::piece(name));
    for top in hats.filter(|top| top.is_new_hat()) {
        for (name, hex) in PALETTE {
            let (c, style) = (
                rgb_of(hex),
                Style {
                    top,
                    ..Style::default()
                },
            );
            let size = FaceSize::Large;
            let life = Life::of(1, Expression::Awake, (Head::Circle, c), true, style, size);
            let d = { life }.draw(0.0, true);
            let largest = (d.front.iter())
                .max_by(|a, b| measured(&a.points)[4].total_cmp(&measured(&b.points)[4]));
            let hat = largest.unwrap().rgb;
            let far = (0..3).map(|i| (hat[i] - c[i]).powi(2)).sum::<f64>().sqrt();
            assert!(far > 40.0, "{top:?} on {name}: {far:.0}");
        }
    }
}

#[test]
fn a_name_of_before_is_drawn_as_the_nearest_new_one() {
    let of = |said: &[(&str, &'static str)]| {
        let said = said.to_vec();
        Style::redrawn(move |family| {
            said.iter()
                .find(|(key, _)| *key == family)
                .map(|(_, name)| *name)
        })
    };
    let sea = of(&[("top", "bun"), ("mark", "sea-beard"), ("eyes", "lashes")]);
    let due = [
        ("hair", "tied-back"),
        ("beard", "short"),
        ("hair_colour", "grey"),
        ("eyes", "round"),
        ("lashes", "lashes"),
    ];
    assert_eq!(sea, style(&due));
    // What it says of a new family itself comes first, and a name nobody knows draws nothing.
    let said = of(&[("top", "bun"), ("hair", "curls"), ("beard", "halo")]);
    assert_eq!(said, style(&[("hair", "curls")]));
    assert_eq!(Head::redrawn("bean"), Some(Head::Pill));
    assert_eq!(Head::redrawn("tall-pill"), Some(Head::TallPill));
    assert_eq!(Head::redrawn("star"), None);
    assert_eq!(Head::REDRAWN.map(Head::name), pieces("head"));
    assert_eq!(Eyes::named("half"), None, "the phone draws none of the new");
}

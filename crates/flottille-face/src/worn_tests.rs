//! What tells one bot from another is held to the prototype (`docs/research/face-worn.js`): its own
//! drawings, written by `face-worn-fixture.js` beside it in `worn.txt`, are drawn again here and
//! compared, outline by outline.

use super::life::{Drawing, Life, Rgb, seed_of};
use super::look::{Eyes, Mark, Style, Temper, Top};
use super::model::P;
use super::worn::{Fill, bounds};
use super::{EYE_INK, Expression, FaceSize, Head, PALETTE};

const FIXTURE: &str = include_str!("worn.txt");

const TEAL: Rgb = [57.0, 197.0, 187.0];

fn rgb_of(hex: u32) -> Rgb {
    [(hex >> 16) & 0xff, (hex >> 8) & 0xff, hex & 0xff].map(f64::from)
}

fn shade(name: &str) -> Rgb {
    rgb_of(PALETTE.iter().find(|(key, _)| *key == name).unwrap().1)
}

/// The face a `w` line says, drawn when it says.
fn drawn(line: &str) -> Drawing {
    let field = |key: &str| {
        line.split(' ')
            .find_map(|word| word.strip_prefix(key)?.strip_prefix('='))
    };
    let named = |key: &str| field(key).unwrap_or_else(|| panic!("no {key}: {line}"));
    let head = Head::ALL.into_iter().find(|h| h.name() == named("head"));
    let mut life = Life::new(
        seed_of(named("seed")),
        Expression::named(named("expression")).unwrap(),
        head.unwrap(),
        shade(named("colour")),
        FaceSize::of_side(named("size").parse().unwrap()),
    );
    life.set_mouth(true, 0.0, true);
    let style = Style {
        eyes: Eyes::named(named("eyes")).unwrap(),
        top: Top::named(named("top")).unwrap(),
        mark: Mark::named(named("mark")).unwrap(),
        temper: Temper::named(named("temper")),
    };
    life.set_style(style, 0.0, true);
    let Some(last) = field("frame") else {
        return life.draw(0.0, true);
    };
    let last: u32 = last.parse().unwrap();
    for frame in 0..last {
        life.draw(f64::from(frame) / 20.0, false);
    }
    life.draw(f64::from(last) / 20.0, false)
}

/// A line of the fixture, or of a drawing: what it is, then its numbers.
#[derive(Debug)]
enum Drawn<'a> {
    Head([f64; 5]),
    Fill(Rgb, f64, &'a [P]),
    Eye(f64, &'a [P]),
    Mouth([f64; 4]),
    Glint([f64; 4]),
}

/// What of a drawing the fixture says, in its order.
fn said(d: &Drawing) -> Vec<Drawn<'_>> {
    let ([x, y], roll, [sx, sy]) = d.moved();
    let mut out = vec![Drawn::Head([x, y, roll, sx, sy])];
    let mut glints = d.glints.iter();
    for layer in d.layers() {
        let points = layer.outlines[0];
        match layer.part {
            "head" => {}
            "eye" => {
                let slot = usize::from(std::ptr::eq(points, &d.eyes[1][..]));
                // The stroke, by how far it goes beyond the outline.
                let stroke = bounds(&d.visible[slot])[0] - bounds(points)[0];
                out.push(Drawn::Eye(stroke * 2.0, &d.visible[slot]));
            }
            "mouth" => out.push(Drawn::Mouth(bounds(points))),
            "glint" => {
                let share = glints.next().unwrap().1;
                let [x0, y0, x1, y1] = bounds(points);
                let r = (x1 - x0) / 2.0;
                if share > 0.001 && r > 0.001 {
                    out.push(Drawn::Glint([(x0 + x1) / 2.0, (y0 + y1) / 2.0, r, share]));
                }
            }
            _ => out.push(Drawn::Fill(layer.rgb, layer.alpha, points)),
        }
    }
    out
}

/// Whether `points`, a smooth outline of four points a piece, goes through what the fixture says of
/// it: how many pieces it has, then the end of each, or of eight of them.
fn outline_is(words: &[&str], points: &[P]) -> Result<(), String> {
    let n: usize = words[0].parse().unwrap();
    if points.len() != 4 * n {
        return Err(format!("{} pieces, not {n}", points.len() / 4));
    }
    let said = &words[1..];
    for (i, word) in said.iter().enumerate() {
        let (x, y) = word.split_once(',').unwrap();
        let due: P = [x.parse().unwrap(), y.parse().unwrap()];
        let at = points[4 * (i * n / said.len()) + 3];
        if (at[0] - due[0]).abs() > 0.006 || (at[1] - due[1]).abs() > 0.006 {
            return Err(format!("piece {i} ends at {at:?}, not {due:?}"));
        }
    }
    Ok(())
}

fn is(line: &str, drawn: &Drawn) -> Result<(), String> {
    let words: Vec<&str> = line.split(' ').collect();
    let number = |i: usize| words[i].parse::<f64>().unwrap();
    let near = |due: &[f64], ours: &[f64], by: f64| {
        let far = due.iter().zip(ours).any(|(a, b)| (a - b).abs() > by);
        match far {
            true => Err(format!("{ours:?}, not {due:?}")),
            false => Ok(()),
        }
    };
    match (words[0], drawn) {
        ("head", Drawn::Head(ours)) => near(&[1, 2, 3, 4, 5].map(number), ours, 1e-3),
        ("fill", Drawn::Fill(rgb, alpha, points)) => {
            let due = rgb_of(u32::from_str_radix(words[1], 16).unwrap());
            near(&due, rgb, 0.501)?;
            near(&[number(2)], &[*alpha], 1e-3)?;
            outline_is(&words[3..], points)
        }
        // Each corner of a stroke is an arc of short sides.
        ("eye", Drawn::Eye(stroke, points)) => {
            near(&[number(1)], &[*stroke], 0.05)?;
            outline_is(&words[2..], points)
        }
        ("mouth", Drawn::Mouth(ours)) => near(&[1, 2, 3, 4].map(number), ours, 0.03),
        // The prototype fits a glint to a curve of three points a piece, the crate of four.
        ("glint", Drawn::Glint(ours)) => near(&[1, 2, 3, 4].map(number), ours, 0.03),
        _ => Err("another thing".to_owned()),
    }
}

/// The faces of the fixture, each with its lines.
fn faces() -> Vec<(&'static str, Vec<&'static str>)> {
    let mut faces: Vec<(&str, Vec<&str>)> = Vec::new();
    for line in FIXTURE.lines().filter(|line| !line.starts_with('#')) {
        match line.starts_with("w ") {
            true => faces.push((line, Vec::new())),
            false => faces.last_mut().unwrap().1.push(line),
        }
    }
    faces
}

#[test]
fn each_choice_is_drawn_as_the_prototype() {
    let faces = faces();
    for (family, names) in [
        ("eyes", Eyes::ALL.iter().map(|v| v.name()).collect()),
        ("top", Top::ALL.iter().map(|v| v.name()).collect()),
        ("mark", Mark::ALL.iter().map(|v| v.name()).collect()),
        (
            "temper",
            Temper::ALL.iter().map(|v| v.name()).collect::<Vec<_>>(),
        ),
    ] {
        for name in names {
            let word = format!(" {family}={name} ");
            let count = faces.iter().filter(|(line, _)| line.contains(&word));
            assert!(count.count() >= 2, "{family} {name} is not in the fixture");
        }
    }
    let mut wrong = Vec::new();
    for (line, due) in faces {
        let drawing = drawn(line);
        let ours = said(&drawing);
        if ours.len() != due.len() {
            wrong.push(format!(
                "{line}\n  {} things drawn, not {}",
                ours.len(),
                due.len()
            ));
            continue;
        }
        for (due, ours) in due.iter().zip(&ours) {
            if let Err(why) = is(due, ours) {
                let due: String = due.chars().take(60).collect();
                wrong.push(format!("{line}\n  {due}…\n  {why}"));
                break;
            }
        }
    }
    let most: Vec<&String> = wrong.iter().take(12).collect();
    assert!(wrong.is_empty(), "{} wrong: {most:#?}", wrong.len());
}

#[test]
fn a_face_with_nothing_worn_is_the_one_of_before() {
    // The faces of before are the phone's fixture, which did not change (`phone.rs`): a face told
    // to wear nothing is one that was told nothing, at each moment.
    for (i, expression) in Expression::ALL.into_iter().enumerate() {
        let size = [FaceSize::Small, FaceSize::Row, FaceSize::Large][i % 3];
        let new = || {
            let mut life = Life::new(7, expression, Head::ALL[i % 10], TEAL, size);
            life.set_mouth(true, 0.0, true);
            life
        };
        let (mut before, mut plain) = (new(), new());
        plain.set_style(Style::default(), 0.0, false);
        for frame in 0..600 {
            let t = f64::from(frame) / 20.0;
            if frame == 300 {
                before.react(Expression::Done, t, false);
                plain.react(Expression::Done, t, false);
            }
            before.settle(t, false);
            plain.settle(t, false);
            let sketch = before.sketch(t, false);
            assert!(sketch == plain.sketch(t, false), "{expression:?} at {t}");
            assert_eq!(before.moving(t), plain.moving(t), "{expression:?} at {t}");
            let drawing = plain.build(&sketch);
            assert!(!drawing.wears(), "{expression:?} at {t}");
            let parts: Vec<&str> = drawing.layers().iter().map(|layer| layer.part).collect();
            assert_eq!(parts[..3], ["head", "eye", "eye"], "{expression:?} at {t}");
        }
    }
}

/// A look with everything a face can wear.
const DRESSED: Style = Style {
    eyes: Eyes::Sleepy,
    top: Top::Rabbit,
    mark: Mark::Brows,
    temper: Some(Temper::Dreamy),
};

#[test]
fn an_expression_keeps_its_times_whatever_is_worn() {
    // The same acts at the same times, the same blinks, the head moved the same way: what is worn
    // is told by nothing but what is drawn.
    let worn = |temper| Style { temper, ..DRESSED };
    for expression in Expression::ALL {
        for style in [worn(None), worn(Some(Temper::Lively))] {
            let habits = matches!(expression, Expression::Awake | Expression::Busy);
            if style.temper.is_some() && habits {
                continue;
            }
            let new = || Life::new(11, expression, Head::Pill, TEAL, FaceSize::Row);
            let (mut plain, mut dressed) = (new(), new());
            dressed.set_style(style, 0.0, true);
            for frame in 0..1200 {
                let t = f64::from(frame) / 20.0;
                if frame == 800 {
                    plain.react(Expression::Error, t, false);
                    dressed.react(Expression::Error, t, false);
                }
                plain.settle(t, false);
                dressed.settle(t, false);
                let (a, b) = (plain.draw(t, false), dressed.draw(t, false));
                assert_eq!(a.moved(), b.moved(), "{expression:?} at {t}");
                assert_eq!(a.blink, b.blink, "{expression:?} at {t}");
                assert_eq!(plain.act(), dressed.act(), "{expression:?} at {t}");
            }
        }
    }
}

#[test]
fn a_temper_has_its_own_acts_at_rest_and_at_work_only() {
    for expression in [Expression::Awake, Expression::Busy] {
        let mut lives = Vec::new();
        for &temper in Temper::ALL {
            let mut life = Life::new(3, expression, Head::Dome, TEAL, FaceSize::Row);
            let style = Style {
                temper: Some(temper),
                ..Style::default()
            };
            life.set_style(style, 0.0, true);
            let mut played = Vec::new();
            for frame in 0..2400 {
                life.sketch(f64::from(frame) / 20.0, false);
                if let Some((act, _, _)) = life.act()
                    && !played.contains(&act)
                {
                    played.push(act);
                }
            }
            assert!(played.len() >= 2, "{temper:?}: {played:?}");
            lives.push(played);
        }
        for (i, a) in lives.iter().enumerate() {
            for b in &lives[..i] {
                assert!(a.iter().any(|act| !b.contains(act)), "{a:?} and {b:?}");
            }
        }
    }
}

#[test]
fn a_hat_never_has_the_colour_of_the_head_nor_covers_the_face() {
    let hats = Top::ALL.iter().copied().filter(|top| top.is_hat());
    for top in hats {
        for (name, hex) in PALETTE {
            let c = rgb_of(hex);
            for head in Head::ALL {
                let mut life = Life::new(5, Expression::Awake, head, c, FaceSize::Row);
                life.set_mouth(true, 0.0, true);
                let style = Style {
                    top,
                    ..Style::default()
                };
                life.set_style(style, 0.0, true);
                let d = life.draw(0.0, true);
                // The part one sees most: the largest, but one that is the rim of the next.
                let area = |fill: &Fill| {
                    let [x0, y0, x1, y1] = bounds(&fill.points);
                    (x1 - x0) * (y1 - y0)
                };
                let parts: Vec<&Fill> = d.back.iter().chain(&d.over).collect();
                let seen = parts.iter().enumerate().filter(|(i, part)| {
                    let next = parts.get(i + 1).map_or(0.0, |next| area(next));
                    next < 0.6 * area(part) || next > area(part)
                });
                let (_, hat) = seen
                    .max_by(|(_, a), (_, b)| area(a).total_cmp(&area(b)))
                    .unwrap();
                let far = (0..3).map(|i| (hat.rgb[i] - c[i]).powi(2)).sum::<f64>();
                // A reporter's felt on a grey head is the nearest: both of its colours are near it.
                assert!(far.sqrt() > 40.0, "{top:?} on a {name} {head:?}");
                // Under the eyes and the mouth, and off their middle.
                let parts: Vec<&str> = d.layers().iter().map(|layer| layer.part).collect();
                let last_hat = parts.iter().rposition(|p| matches!(*p, "back" | "over"));
                assert!(last_hat < parts.iter().position(|p| *p == "eye"));
                for feature in d.visible.iter().chain([&d.mouth]) {
                    let [x0, y0, x1, y1] = bounds(feature);
                    let middle = [(x0 + x1) / 2.0, (y0 + y1) / 2.0];
                    for fill in &d.over {
                        assert!(
                            !super::geometry::inside(middle, &fill.points),
                            "{top:?} is on the face of a {head:?}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn what_is_worn_grows_in_once_the_old_one_is_gone_then_rests() {
    let mut life = Life::new(9, Expression::Offline, Head::Tv, TEAL, FaceSize::Large);
    let wide = |life: &mut Life, t: f64| {
        let d = life.draw(t, false);
        let boxes = d
            .back
            .iter()
            .chain(&d.over)
            .map(|fill| bounds(&fill.points));
        boxes.map(|[x0, _, x1, _]| x1 - x0).fold(0.0, f64::max)
    };
    let top = |top| Style {
        top,
        ..Style::default()
    };
    assert_eq!(wide(&mut life, 5.0), 0.0);
    life.set_style(top(Top::Cat), 5.0, false);
    assert!(life.moving(5.0));
    let sizes = [5.0, 5.1, 5.25, 5.5, 6.0].map(|t| wide(&mut life, t));
    assert!(sizes[1] == 0.0 && sizes[2] > 0.0, "{sizes:?}");
    assert!(!life.moving(6.0));
    let cat = sizes[4];
    // Another: the first shrinks away before it.
    life.set_style(top(Top::Pirate), 6.0, false);
    assert!(wide(&mut life, 6.07) < cat);
    assert!(wide(&mut life, 7.0) > cat);
    // With reduced motion it is there at once.
    life.set_style(top(Top::None), 7.0, true);
    assert!(!life.moving(7.0) && wide(&mut life, 7.0) == 0.0);
}

#[test]
fn a_dressed_life_drawn_at_two_sizes_is_at_each_what_it_would_be_alone() {
    let sizes = [FaceSize::Row, FaceSize::Large];
    let new = |size| {
        let mut life = Life::new(7, Expression::Busy, Head::Dome, TEAL, size);
        life.set_style(DRESSED, 0.0, true);
        life
    };
    let mut shared = new(sizes[0]);
    let mut alone = sizes.map(new);
    for frame in 0..900 {
        let t = f64::from(frame) / 30.0;
        let said = match frame {
            0..300 => Expression::Busy,
            300..600 => Expression::Error,
            _ => Expression::Unread,
        };
        shared.say(said, 0.0, t, false);
        for (size, alone) in sizes.into_iter().zip(&mut alone) {
            alone.say(said, 0.0, t, false);
            shared.tune(size);
            assert!(
                shared.sketch(t, false) == alone.sketch(t, false),
                "{size:?} at {t}"
            );
        }
    }
}

#[test]
fn the_dearest_face_has_twenty_one_outlines_at_36_px() {
    let outlines = |style| {
        let mut life = Life::new(1, Expression::Awake, Head::Squircle, TEAL, FaceSize::Row);
        life.set_mouth(true, 0.0, true);
        life.set_style(style, 0.0, true);
        life.draw(0.0, true).layers().len()
    };
    assert_eq!(outlines(Style::default()), 6);
    let mut most = (0, Style::default());
    for &eyes in Eyes::ALL {
        for &top in Top::ALL {
            for &mark in Mark::ALL {
                let style = Style {
                    eyes,
                    top,
                    mark,
                    temper: None,
                };
                let count = outlines(style);
                if count > most.0 {
                    most = (count, style);
                }
            }
        }
    }
    assert_eq!(most.0, 21, "{most:?}");
}

#[test]
fn an_offline_face_that_wears_something_is_dimmed_as_a_whole() {
    let mut life = Life::new(1, Expression::Offline, Head::Egg, TEAL, FaceSize::Large);
    life.set_mouth(true, 0.0, true);
    let plain = life.draw(0.0, true);
    assert!(!plain.dims_whole() && plain.ground().len() == 4);
    life.set_style(DRESSED, 0.0, true);
    let dressed = life.draw(0.0, true);
    assert!(dressed.dims_whole());
    assert_eq!(dressed.ground().len(), 1, "nothing is cut out of its head");
    assert_eq!(dressed.mouth_ink().0, EYE_INK);
    // Grey, as the head is.
    let ears = &dressed.back[0].rgb;
    assert!((ears[0] - ears[1]).abs() < 30.0, "{ears:?}");
}

#[test]
fn what_is_worn_is_whole_in_the_faces_box_on_every_head_and_in_every_state() {
    let [left, top, side] = super::VIEW;
    for &worn in Top::ALL {
        for head in Head::ALL {
            for expression in Expression::ALL {
                // A temper has a posture of its own at rest and at work.
                let postures = matches!(expression, Expression::Awake | Expression::Busy);
                let tempers = Temper::ALL.iter().filter(|_| postures).copied().map(Some);
                for temper in tempers.chain([None]) {
                    // Without a mouth the eyes sit lower, and a hat with them.
                    for (size, mouth) in [
                        (FaceSize::Tiny, false),
                        (FaceSize::Tiny, true),
                        (FaceSize::Row, true),
                        (FaceSize::Large, false),
                    ] {
                        let mut life = Life::new(1, expression, head, TEAL, size);
                        life.set_mouth(mouth, 0.0, true);
                        let style = Style {
                            top: worn,
                            mark: Mark::Whiskers,
                            temper,
                            ..Style::default()
                        };
                        life.set_style(style, 0.0, true);
                        let d = life.draw(0.0, true);
                        for layer in d.layers() {
                            for p in layer.outlines.concat() {
                                let [x, y] = d.place(p);
                                assert!(
                                    (left..=left + side).contains(&x)
                                        && (top..=top + side).contains(&y),
                                    "{worn:?} on a {head:?}, {expression:?}, {temper:?}, \
                                     {size:?}: its {} at {x:.2}, {y:.2}",
                                    layer.part
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn a_tempers_quick_act_and_what_trails_are_drawn_at_each_tick() {
    let mut slow = 0;
    for &temper in Temper::ALL {
        for top in [Top::None, Top::Rabbit] {
            let mut life = Life::new(4, Expression::Awake, Head::Dome, TEAL, FaceSize::Row);
            let style = Style {
                top,
                temper: Some(temper),
                ..Style::default()
            };
            life.set_style(style, 0.0, true);
            let mut quick = 0;
            for frame in 0..4000 {
                let t = f64::from(frame) / 30.0;
                life.sketch(t, false);
                if !life.moving(t) {
                    continue;
                }
                let (act, _, _) = life.act().unwrap_or((super::acts::Act::Aside, 0, 0.0));
                if life.at_ease(t) {
                    slow += 1;
                    assert!(!life.trails(), "{temper:?} at {t}");
                }
                quick += usize::from(act.quick() && !life.at_ease(t));
            }
            // Calm and proud have none.
            if !matches!(temper, Temper::Calm | Temper::Proud) {
                assert!(quick > 50, "{temper:?}: {quick}");
            }
        }
    }
    assert!(slow > 500, "the slow ones still are: {slow}");
}

#[test]
fn a_temper_changed_during_an_act_never_makes_the_head_jump() {
    for (i, &from) in Temper::ALL.iter().enumerate() {
        for &to in Temper::ALL {
            for step in 0..60 {
                let mut life =
                    Life::new(i as u32, Expression::Awake, Head::Dome, TEAL, FaceSize::Row);
                let temper = |temper| Style {
                    temper: Some(temper),
                    ..Style::default()
                };
                life.set_style(temper(from), 0.0, true);
                let at = 1.0 + f64::from(step) * 0.2;
                let mut t = 0.0;
                while t < at {
                    life.draw(t, false);
                    t += 0.1;
                }
                let before = life.draw(at, false);
                life.set_style(temper(to), at, false);
                let after = life.draw(at, false);
                assert_eq!(before.moved(), after.moved(), "{from:?} to {to:?} at {at}");
            }
        }
    }
}

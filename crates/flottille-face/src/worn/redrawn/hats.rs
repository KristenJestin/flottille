//! The hats of a new face. One way for all: a band that sits on the brow, as wide as the head there,
//! a crown over it, flat colours and one shade for what is under. What a hat covers of the head is cut
//! away, so that it sits on it whatever its shape. x from the middle, y from the band, `w` its half
//! width, `h` the crown's height, `x` how far its front has turned.

use super::super::{SIDES, place};
use super::{Fill, How, OnHead, P, Rgb, Shape, Side, clamp01, fill, held, larger, mix, opened};
use super::{oval, trace};
use crate::look::Top;

/// The hats' colours. One that is nearly the head's would vanish on it: it becomes another.
struct Inks {
    brass: [Rgb; 2],
    red: [Rgb; 2],
    straw: [Rgb; 2],
    petrol: [Rgb; 2],
}

const CREAM: [Rgb; 2] = [[242.0, 235.0, 220.0], [203.0, 196.0, 182.0]];
const INK: [Rgb; 2] = [[70.0, 84.0, 120.0], [48.0, 60.0, 92.0]];
const INK_LIGHT: Rgb = [104.0, 120.0, 160.0];
const FELT: [Rgb; 2] = [[142.0, 120.0, 98.0], [104.0, 86.0, 70.0]];
const GREY: [Rgb; 2] = [[128.0, 138.0, 156.0], [92.0, 102.0, 120.0]];
const GLASS: Rgb = [186.0, 216.0, 226.0];
const GREEN: Rgb = [84.0, 134.0, 96.0];

impl Inks {
    fn on(c: Rgb) -> Self {
        let own = |inks: [Rgb; 2], other: [Rgb; 2]| {
            let [r, g, b] = inks[0];
            let near = (r - c[0]).hypot(g - c[1]).hypot(b - c[2]) < 96.0;
            if near { other } else { inks }
        };
        Self {
            brass: own(
                [[230.0, 178.0, 62.0], [190.0, 138.0, 40.0]],
                [[246.0, 214.0, 120.0], [206.0, 166.0, 72.0]],
            ),
            red: own([[204.0, 76.0, 60.0], [160.0, 54.0, 46.0]], INK),
            straw: own(
                [[226.0, 196.0, 128.0], [190.0, 156.0, 90.0]],
                [[240.0, 222.0, 176.0], [204.0, 180.0, 126.0]],
            ),
            petrol: own([[62.0, 120.0, 132.0], [42.0, 92.0, 104.0]], FELT),
        }
    }
}

fn dome(w: f64, h: f64, y: f64) -> Vec<P> {
    trace![M(-w, y) C(-w, y - h * 1.34, w, y - h * 1.34, w, y)]
}

/// A strip across the head, `bend` higher in its middle.
fn strip(w: f64, y0: f64, y1: f64, bend: f64) -> Vec<P> {
    trace![M(-w, y0) Q(0.0, y0 - bend, w, y0) L(w, y1) Q(0.0, y1 - bend, -w, y1)]
}

fn visor(w: f64, d: f64, x: f64) -> Vec<P> {
    trace![M(-w * 0.84 + x, -0.7) Q(x, -1.8, w * 0.84 + x, -0.7)
        C(w * 0.8 + x, d * 0.7, w * 0.42 + x, d, x, d)
        C(-w * 0.42 + x, d, -w * 0.8 + x, d * 0.7, -w * 0.84 + x, -0.7)]
}

/// How far over the eyes the band sits.
const BROW: f64 = 4.95;

/// The hat `top`, and the height over which it covers the head whole, when it does; none for what is no
/// hat.
pub(super) fn hat(
    top: Top,
    head: &Shape,
    c: Rgb,
    eyes: f64,
    how: How,
) -> Option<(OnHead, Option<f64>)> {
    let How {
        lean,
        lift,
        k,
        turn,
        ..
    } = how;
    match top {
        Top::Musician => return Some((headphones(head, c, eyes, how), None)),
        Top::OilskinHood => return Some((hood(head, c, eyes, how), None)),
        _ => {}
    }
    let y = eyes - BROW;
    let w = head.half_at(y) + 0.45;
    let h = 6.4 * held(w / 12.0, 0.82, 1.04);
    let x = turn * 7.0;
    let Inks {
        brass,
        red,
        straw,
        petrol,
    } = Inks::on(c);
    let mut behind: Vec<(Vec<P>, Rgb)> = Vec::new();
    let front: Vec<(Vec<P>, Rgb)> = match top {
        Top::WhiteCap => vec![
            (dome(w * 0.94, h + 0.9, -1.6), CREAM[1]),
            (
                trace![M(-w - 1.1, -4.3) Q(0.0, -6.0, w + 1.1, -4.3) L(w + 0.2, 0.7)
                    Q(0.0, -0.8, -w - 0.2, 0.7)],
                CREAM[0],
            ),
        ],
        Top::Sailor => vec![
            (
                trace![M(-w * 0.98, -2.0) C(-w * 1.24, -4.2, -w * 1.05, -h * 0.92, -w * 0.5, -h * 0.96)
                    Q(0.0, -h * 1.06, w * 0.5, -h * 0.96)
                    C(w * 1.05, -h * 0.92, w * 1.24, -4.2, w * 0.98, -2.0)],
                CREAM[0],
            ),
            (strip(w + 0.05, -3.0, 0.6, 0.9), INK[0]),
            (oval(x * 0.4, -h * 1.02 - 0.7, 2.0, 1.8), red[0]),
        ],
        Top::Captain => vec![
            (
                trace![M(-w * 0.98, -2.4) L(-w * 1.24, -h * 0.72)
                    C(-w * 0.9, -h * 1.24, w * 0.9, -h * 1.24, w * 1.24, -h * 0.72)
                    L(w * 0.98, -2.4)],
                CREAM[0],
            ),
            (
                trace![M(-w * 1.24, -h * 0.72) Q(0.0, -h * 0.36, w * 1.24, -h * 0.72)
                    L(w * 0.98, -2.4) Q(0.0, -3.4, -w * 0.98, -2.4)],
                CREAM[1],
            ),
            (strip(w + 0.05, -3.0, 0.5, 0.9), INK[0]),
            (visor(w, 2.0, x * 0.6), INK[1]),
            (oval(x, -2.2, 1.5, 1.7), brass[0]),
        ],
        Top::Oilskin => vec![
            (
                trace![M(-w * 0.92, -1.0) L(-w * 0.76, -h * 0.96) Q(0.0, -h * 1.18, w * 0.76, -h * 0.96)
                    L(w * 0.92, -1.0)],
                brass[0],
            ),
            (
                trace![M(-w * 0.92, -1.6) Q(0.0, -3.0, w * 0.92, -1.6) L(w + 2.8, 2.4)
                    Q(0.0, 0.4, -w - 2.8, 2.4)],
                mix(brass[0], CREAM[0], 0.3),
            ),
            (
                trace![M(-w - 1.5, 0.9) Q(0.0, -1.0, w + 1.5, 0.9) L(w + 1.8, 1.3)
                    Q(0.0, -0.6, -w - 1.8, 1.3)],
                brass[1],
            ),
            (strip(w * 0.93, -3.0, -1.6, 0.8), brass[1]),
        ],
        Top::Builder => vec![
            (dome(w, h + 1.6, 0.0), brass[0]),
            (
                trace![M(x - 1.9, 0.2) L(x * 0.7 - 1.5, -h * 1.33)
                    Q(x * 0.7, -h * 1.52, x * 0.7 + 1.5, -h * 1.33) L(x + 1.9, 0.2)],
                mix(brass[0], CREAM[0], 0.5),
            ),
            (
                trace![M(-w - 1.3, 0.9) Q(0.0, -2.4, w + 1.3, 0.9) Q(w + 1.2, 1.9, w - 0.2, 1.5)
                    Q(0.0, -0.7, -w + 0.2, 1.5) Q(-w - 1.2, 1.9, -w - 1.3, 0.9)],
                brass[1],
            ),
        ],
        Top::Cook => vec![
            (
                trace![M(-w * 0.92, -2.6) C(-w * 1.28, -4.2, -w * 1.2, -h * 1.26, -w * 0.58, -h * 1.2)
                    C(-w * 0.4, -h * 1.56, w * 0.4, -h * 1.56, w * 0.58, -h * 1.2)
                    C(w * 1.2, -h * 1.26, w * 1.28, -4.2, w * 0.92, -2.6)],
                CREAM[0],
            ),
            (
                trace![M(-w * 0.4, -3.0) L(-w * 0.46, -h * 0.92) L(-w * 0.33, -h * 0.92)
                    L(-w * 0.3, -3.0)],
                CREAM[1],
            ),
            (
                trace![M(w * 0.3, -3.0) L(w * 0.33, -h * 0.92) L(w * 0.46, -h * 0.92) L(w * 0.4, -3.0)],
                CREAM[1],
            ),
            (strip(w + 0.1, -3.4, 0.7, 0.9), CREAM[1]),
        ],
        Top::Banker => vec![
            (dome(w * 0.94, h + 1.8, -0.2), INK[0]),
            (strip(w * 0.95, -2.4, 0.4, 0.7), INK[1]),
            (
                trace![M(-w - 2.8, -1.5) C(-w * 0.8, 0.5, w * 0.8, 0.5, w + 2.8, -1.5)
                    C(w + 2.6, 0.9, w * 0.7, 1.8, 0.0, 1.8)
                    C(-w * 0.7, 1.8, -w - 2.6, 0.9, -w - 2.8, -1.5)],
                INK_LIGHT,
            ),
        ],
        Top::Reporter => vec![
            (
                trace![M(-w * 0.94, 0.3) L(-w * 0.86, -h * 0.86)
                    C(-w * 0.72, -h * 1.24, -w * 0.24, -h * 1.18, x * 0.4, -h * 0.98)
                    C(w * 0.24, -h * 1.18, w * 0.72, -h * 1.24, w * 0.86, -h * 0.86)
                    L(w * 0.94, 0.3)],
                FELT[0],
            ),
            (strip(w * 0.95, -2.7, 0.4, 0.7), FELT[1]),
            (
                trace![M(w * 0.44 + x * 0.5, -5.4) L(w * 0.72 + x * 0.5, -5.0)
                    L(w * 0.66 + x * 0.5, -0.9) L(w * 0.38 + x * 0.5, -1.1)],
                CREAM[0],
            ),
            (
                trace![M(-w - 3.0, -0.5) C(-w * 0.7, -1.0, w * 0.7, -1.0, w + 3.0, -0.5)
                    C(w + 1.6, 1.7, w * 0.5, 1.6, 0.0, 1.5)
                    C(-w * 0.5, 1.6, -w - 1.6, 1.7, -w - 3.0, -0.5)],
                mix(FELT[0], CREAM[0], 0.18),
            ),
        ],
        Top::Painter => vec![
            (
                trace![M(-w * 0.96, 0.0) C(-w * 1.72, -2.4, -w * 1.3, -h * 1.12, -w * 0.2, -h * 1.12)
                    C(w * 0.8, -h * 1.1, w * 1.36, -h * 0.62, w * 0.96, 0.0)],
                red[0],
            ),
            (
                trace![M(-w * 0.3, -h * 1.08) L(-w * 0.24, -h * 1.36) L(-w * 0.12, -h * 1.36)
                    L(-w * 0.1, -h * 1.08)],
                red[1],
            ),
            (strip(w * 0.98, -1.2, 0.7, 1.0), red[1]),
        ],
        Top::Gardener => vec![
            (
                trace![M(-w * 0.84, 0.0) L(-w * 0.78, -h * 0.84)
                    C(-w * 0.7, -h * 1.06, w * 0.7, -h * 1.06, w * 0.78, -h * 0.84)
                    L(w * 0.84, 0.0)],
                straw[0],
            ),
            (strip(w * 0.85, -3.4, -0.4, 0.6), GREEN),
            (
                trace![M(-w - 4.0, 1.0) C(-w * 0.7, -1.9, w * 0.7, -1.9, w + 4.0, 1.0)
                    C(w * 0.8, 2.1, -w * 0.8, 2.1, -w - 4.0, 1.0)],
                mix(straw[0], CREAM[0], 0.3),
            ),
            (
                trace![M(-w - 4.0, 1.0) C(-w * 0.7, 1.0, w * 0.7, 1.0, w + 4.0, 1.0)
                    C(w * 0.8, 2.1, -w * 0.8, 2.1, -w - 4.0, 1.0)],
                straw[1],
            ),
        ],
        Top::Shopkeeper => vec![
            (
                trace![M(-w * 0.82, 0.0) L(-w * 0.8, -h * 0.92) Q(0.0, -h * 1.1, w * 0.8, -h * 0.92)
                    L(w * 0.82, 0.0)],
                straw[0],
            ),
            (strip(w * 0.83, -4.0, -0.6, 0.6), red[0]),
            (strip(w * 0.83, -2.8, -1.9, 0.6), CREAM[0]),
            (
                trace![M(-w - 2.8, -0.9) Q(0.0, -2.4, w + 2.8, -0.9) L(w + 2.7, 0.5)
                    Q(0.0, -0.6, -w - 2.7, 0.5)],
                mix(straw[0], CREAM[0], 0.3),
            ),
            (
                trace![M(-w - 2.75, -0.1) Q(0.0, -1.3, w + 2.75, -0.1) L(w + 2.7, 0.5)
                    Q(0.0, -0.6, -w - 2.7, 0.5)],
                straw[1],
            ),
        ],
        Top::Student => {
            let (y, m) = (-h * 0.82, x * 0.5);
            vec![
                (
                    trace![M(-w * 0.94, 0.5) L(-w * 0.9, -h * 0.7) L(w * 0.9, -h * 0.7) L(w * 0.94, 0.5)
                        Q(0.0, -0.8, -w * 0.94, 0.5)],
                    INK[1],
                ),
                (
                    trace![M(-w - 3.0, y) L(m, y - 3.4) L(w + 3.0, y) L(m, y + 3.2)],
                    INK[0],
                ),
                (
                    trace![M(m, y - 0.4) L(w * 0.86, -h * 0.62) L(w * 0.9, -0.6) L(w * 0.9 + 0.7, -0.6)
                        L(w * 0.86 + 0.8, -h * 0.7) L(m, y + 0.4)],
                    brass[0],
                ),
                (
                    trace![M(w * 0.9 - 0.5, -0.8) L(w * 0.9 + 1.2, -0.8) L(w * 0.9 + 1.5, 2.6)
                        L(w * 0.9 - 0.8, 2.6)],
                    brass[0],
                ),
            ]
        }
        Top::Scientist => {
            behind.extend(SIDES.map(|s| {
                let tuft = trace![M(s * (w - 2.0), -4.0)
                    C(s * (w + 2.0), -8.0, s * (w + 5.0), -5.4, s * (w + 4.0), -3.0)
                    C(s * (w + 6.4), -1.6, s * (w + 5.4), 1.6, s * (w + 3.6), 1.6)
                    C(s * (w + 4.0), 4.6, s * (w + 1.0), 5.6, s * (w - 1.0), 4.4)];
                (tuft, [214.0, 218.0, 226.0])
            }));
            let lenses = SIDES.into_iter().flat_map(|s| {
                let at = s * w * 0.36 + x;
                [
                    (oval(at, -3.0, w * 0.34, 2.9), GREY[1]),
                    (oval(at, -3.0, w * 0.25, 2.15), GLASS),
                ]
            });
            let strap = (strip(w + 0.1, -3.2, -1.6, 1.0), GREY[1]);
            [strap].into_iter().chain(lenses).collect()
        }
        Top::Cap => vec![
            (dome(w * 0.99, h + 1.0, 0.0), red[0]),
            (
                trace![M(x * 0.7 - 0.3, -1.4) L(x * 0.3 - 0.2, -h * 1.16) L(x * 0.3 + 0.2, -h * 1.16)
                    L(x * 0.7 + 0.3, -1.4)],
                red[1],
            ),
            (oval(x * 0.2, -h * 1.2, 1.2, 0.6), red[1]),
            (visor(w * 1.06, 2.3, x * 0.7), red[1]),
        ],
        Top::Beanie => {
            let mut hat = vec![
                (dome(w * 0.97, h + 0.8, -1.4), petrol[0]),
                (
                    trace![M(-w - 0.3, -3.8) Q(0.0, -5.0, w + 0.3, -3.8) Q(w + 0.7, -1.6, w + 0.2, 0.7)
                        Q(0.0, -0.6, -w - 0.2, 0.7) Q(-w - 0.7, -1.6, -w - 0.3, -3.8)],
                    mix(petrol[0], CREAM[0], 0.18),
                ),
            ];
            hat.extend([-0.66_f64, -0.33, 0.0, 0.33, 0.66].map(|u| {
                let (x, over, under) = (u * w, -4.1 + u.abs() * 0.3, -0.2 + u.abs() * 0.4);
                let rib = trace![M(x - 0.28, over) L(x + 0.28, over) L(x + 0.28, under)
                    L(x - 0.28, under)];
                (rib, petrol[1])
            }));
            hat
        }
        _ => return None,
    };
    let put = |parts: Vec<(Vec<P>, Rgb)>| -> Vec<Fill> {
        let put = |(points, rgb): (Vec<P>, Rgb)| Fill {
            alpha: clamp01(k * 2.0),
            ..fill(
                place(&points, [16.0, y - lift * 0.4], lean * 0.26, k, k),
                rgb,
            )
        };
        parts.into_iter().map(put).collect()
    };
    let on_head = OnHead {
        back: put(behind),
        front: put(front),
    };
    // The scientist's goggles are open: his head shows over them.
    let covers = (top != Top::Scientist).then_some(y - 1.2);
    Some((on_head, covers))
}

/// Over the head from ear to ear, a cup on each.
fn headphones(head: &Shape, c: Rgb, eyes: f64, how: How) -> OnHead {
    let w = head.half_at(eyes) + 0.5;
    let top = (head.top_at(16.0) - 0.9 - 0.25 * eyes) / 0.75 - eyes;
    let put = |points: Vec<P>, rgb: Rgb| {
        let at = [16.0, eyes - how.lift * 0.3];
        fill(place(&points, at, how.lean * 0.12, how.k, how.k), rgb)
    };
    let (out, within) = (w + 1.6, w - 0.1);
    let band = trace![M(-out, 0.0) C(-out, top - 2.5, out, top - 2.5, out, 0.0) L(within, 0.0)
        C(within, top, -within, top, -within, 0.0)];
    let cup = |x: f64, a: f64, b: f64| {
        let q = a.min(1.7);
        trace![M(x - a, -b + q) Q(x - a, -b, x - a + q, -b) L(x + a - q, -b) Q(x + a, -b, x + a, -b + q)
            L(x + a, b - q) Q(x + a, b, x + a - q, b) L(x - a + q, b) Q(x - a, b, x - a, b - q)]
    };
    let red = Inks::on(c).red[0];
    OnHead {
        back: vec![put(band, GREY[0])],
        front: SIDES
            .into_iter()
            .flat_map(|s| {
                [
                    put(cup(s * (w - 0.5), 1.3, 3.7), GREY[1]),
                    put(cup(s * (w + 1.1), 1.9, 4.4), red),
                ]
            })
            .collect(),
    }
}

/// The oilskin's hood: round the whole head, open on the face.
fn hood(head: &Shape, c: Rgb, eyes: f64, how: How) -> OnHead {
    let brow = eyes - 3.6;
    let brass = Inks::on(c).brass;
    let round = larger(head, 2.7);
    let put = |points: &[P], rgb: Rgb| {
        let points: Vec<P> = points.iter().map(|[x, y]| [x - 16.0, y - brow]).collect();
        let at = [16.0, brow - how.lift * 0.3];
        fill(place(&points, at, how.lean * 0.1, how.k, how.k), rgb)
    };
    let mut front = Vec::new();
    if let Some((mut over, half)) = opened(&round, brow, Side::Over) {
        let x = |u: f64| 16.0 + u * half;
        over.extend(
            trace![M(x(1.0), brow + 5.0) Q(x(0.98), brow - 1.4, x(0.0), brow - 2.2)
            Q(x(-0.98), brow - 1.4, x(-1.0), brow + 5.0)],
        );
        front.push(put(&over, brass[0]));
    }
    let w = head.half_at(eyes - BROW) + 0.45;
    let rim = trace![M(16.0 - w - 1.6, brow + 3.4) Q(16.0 - w * 0.9, brow - 2.6, 16.0, brow - 3.2)
        Q(16.0 + w * 0.9, brow - 2.6, 16.0 + w + 1.6, brow + 3.4) L(16.0 + w + 0.2, brow + 4.4)
        Q(16.0 + w * 0.8, brow - 1.0, 16.0, brow - 1.6)
        Q(16.0 - w * 0.8, brow - 1.0, 16.0 - w - 0.2, brow + 4.4)];
    front.push(put(&rim, mix(brass[0], CREAM[0], 0.34)));
    // Behind the head, the hood whole: what shows of it is its shade.
    OnHead {
        back: vec![put(&round, brass[1])],
        front,
    }
}

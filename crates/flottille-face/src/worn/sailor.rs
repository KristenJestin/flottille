//! What a sailor wears: three hats and five marks for any face, and those of the three whole looks
//! ([`crate::Sailor`]), as the prototype's v13 draws them. And what holds a mark to the mouth in a
//! turn, which every moustache follows.

use super::{
    Fill, How, INK, Mark, On, OnHead, P, Rgb, Spots, Top, blush_to, clamp01, ellipse, fill, flip,
    held, lerp, mix, place, shade, tint, unlike, within,
};
use crate::life::Shape;
use crate::model::smooth;

const NAVY: Rgb = [36.0, 52.0, 104.0];
const CLOTH: Rgb = [246.0, 248.0, 252.0];
const FOLD: Rgb = [168.0, 180.0, 208.0];
const RED: Rgb = [230.0, 56.0, 62.0];
const OIL: Rgb = [255.0, 200.0, 40.0];
/// The shadow of an oilskin.
const RUST: Rgb = [176.0, 92.0, 8.0];

// ── On the face, which turns ───────────────────────────────────────────────────────────────────

/// How far ahead of the mouth a moustache is in a turn: it never stays behind.
const LEAD: f64 = 2.6;

/// Any moustache, `points` drawn about (0, 0), `dy` over the mouth at rest. It hangs from the mouth
/// as it is drawn at this instant, not from the head: over its middle, a little ahead in a turn, its
/// far side shorter; it leans as the mouth leans, arches over an open one, and its tips follow the
/// corners.
pub(super) fn moustache(points: &[P], dy: f64, spots: &Spots, kx: f64, ky: f64) -> Vec<P> {
    const SIDE: f64 = 0.4;
    let (mouth, turn) = (spots.mouth, spots.turn);
    let rise = (mouth.at[1] - mouth.top - 0.78).max(0.0);
    let droop = held(mouth.drop * 0.45, -0.5, 0.9);
    let bent = points.iter().map(|&[x, y]| {
        let short = held((x.signum() * SIDE + turn).cos() / SIDE.cos(), 0.45, 1.08);
        let tip = (x.abs() / 6.0).min(1.0).powi(2);
        let arch = lerp(0.3, 1.0, (-(x / 2.9).powi(2)).exp());
        [x * short * kx, (y + droop * tip) * ky - rise * arch]
    });
    let at = [mouth.at[0] + LEAD * turn.sin(), mouth.at[1] + dy];
    place(&bent.collect::<Vec<P>>(), at, mouth.tilt * 0.8, 1.0, 1.0)
}

/// `u`, from -1 to 1, with its middle moved to `c`: the two ends stay where they are.
fn about(u: f64, c: f64) -> f64 {
    if u < c {
        (u - c) / (1.0 + c)
    } else {
        (u - c) / (1.0 - c)
    }
}

/// Points on the front of the head, given from its axis: they go round it, `radius` wide, and stop
/// at its edge.
fn turned(points: &[P], radius: f64, turn: f64) -> Vec<P> {
    let round = |&[x, y]: &P| match x.abs() >= radius {
        true => [x, y],
        false => {
            let angle = held((x / radius).asin() + turn, -1.5, 1.5);
            [radius * angle.sin(), y]
        }
    };
    points.iter().map(round).collect()
}

/// Where the middle of a beard is, as a share of the half width at `y`: under the moustache.
fn middle(head: &Shape, y: f64, spots: &Spots) -> f64 {
    let x = spots.mouth.at[0] + LEAD * spots.turn.sin() - 16.0;
    held(x / head.half_at(y), -0.6, 0.6)
}

/// The jaw: the head's own lower outline from `y0` round to `y0`, `grow(u, v)` larger, `u` from side
/// to side and `v` from `y0` (0) to the bottom (1), one point in `every`; closed by an inner edge.
fn jaw(
    head: &Shape,
    y0: f64,
    every: usize,
    grow: impl Fn(f64, f64) -> f64,
    inner: impl Fn(f64) -> f64,
) -> Vec<P> {
    let low = head.points.iter().filter(|p| p[1] > y0).step_by(every);
    let mut points: Vec<P> = low
        .map(|&[x, y]| {
            let (s, c) = (y - head.eyes_y).atan2(x - 16.0).sin_cos();
            let r = grow((x - 16.0) / 13.0, clamp01((y - y0) / (head.base - y0)));
            [x + c * r, y + s * r]
        })
        .collect();
    let w = head.half_at(y0) + 0.1;
    points.extend((0..=14).map(|i| {
        let u = -1.0 + f64::from(i) / 7.0;
        [16.0 + u * w, inner(u)]
    }));
    points
}

/// A point of a cloth, cut at the head's outline: never under the chin, however low the head and the
/// mouth. The prototype's page let it pass there on a low head; this is the maintainer's correction.
fn cut(head: &Shape, [x, y]: P) -> P {
    [x, head.chin_at(x).map_or(y, |chin| y.min(chin))]
}

/// The bottom of the head as cloth: all of it that is under the curve `edge`, a y by u.
fn cloth(head: &Shape, edge: impl Fn(f64) -> f64) -> Vec<P> {
    let under = |&[x, y]: &P| {
        let line = edge((x - 16.0) / 13.0);
        if y >= line {
            return [x, y];
        }
        let w = head.half_at(line.min(head.base - 0.1));
        cut(head, [16.0 + held(x - 16.0, -w, w), line])
    };
    head.points.iter().map(under).collect()
}

/// A stripe of that cloth, `thick`, held by the outline.
fn stripe(head: &Shape, edge: impl Fn(f64) -> f64, thick: f64) -> Vec<P> {
    let wide = |lower: f64| {
        let mut w = 13.0;
        for _ in 0..24 {
            let y = edge(w / 13.0) + lower;
            if y <= head.base - 0.05 && head.half_at(y) >= w {
                break;
            }
            w -= 0.55;
        }
        w
    };
    let row = |lower: f64, w: f64| -> Vec<P> {
        let across = (0..=10).map(|i| {
            let u = -1.0 + f64::from(i) / 5.0;
            cut(head, [16.0 + u * w, edge(u * w / 13.0) + lower])
        });
        across.collect()
    };
    let (w, low) = (wide(0.0), wide(thick));
    let over = row(0.0, w);
    // Under the chin at every width: as wide as the row over it, and cut.
    let mut under = row(thick, if low > 0.0 { low } else { w });
    under.reverse();
    // Its four corners are sharp.
    let mut points = Vec::with_capacity(26);
    for row in [over, under] {
        points.push(row[0]);
        points.extend(&row);
        points.push(row[10]);
    }
    points
}

/// The neck of a cloth, its y by u: its lowest point is under the side of the head the mouth is on,
/// and an open mouth or a low chin pushes it down.
fn collar(head: &Shape, spots: &Spots) -> impl Fn(f64) -> f64 + use<> {
    let c = 0.5 * spots.turn.sin();
    let y = spots.mouth_y.min(head.mouth_y + 0.9) + 2.75;
    let give = held(spots.mouth.bottom + 0.45 - y, 0.0, 1.5);
    let falls = (1.0 - spots.k) * 6.0;
    move |u| y + give - 2.2 * about(held(u, -1.0, 1.0), c).powi(2) + falls
}

/// The shapes of a sailor's mark; none for another one.
pub(super) fn marks(mark: Mark, head: &Shape, c: Rgb, spots: &Spots) -> Vec<Fill> {
    let &Spots {
        eyes: [(left, _), (right, _)],
        mouth_y,
        mouth,
        k,
        little,
        ..
    } = spots;
    let mut out = Vec::new();
    let mut add = |points: Vec<P>, rgb: Rgb, alpha: f64| out.push(Fill { points, rgb, alpha });
    // A beard's bumps, and how much more of it hangs in the middle: they follow by half.
    let bumps = |mid: f64, narrow: f64, bump: f64, waves: f64, more: f64| {
        move |u: f64| {
            let a = about(held(u, -1.0, 1.0), mid * 0.5);
            more * (1.0 - (a * a * narrow).min(1.0)) + bump * (a * waves).cos()
        }
    };
    match mark {
        Mark::SeaBeard => {
            let y0 = head.eyes_y + 1.2;
            let mid = middle(head, y0, spots);
            let more = bumps(mid, 1.6, 0.4, 15.0, 1.5);
            let edge = (mouth_y + 2.1).max(mouth.bottom + 0.5);
            let points = jaw(
                head,
                y0,
                1,
                |u, v| k * smooth(v * 2.2) * (1.0 + more(u)),
                |u| lerp(edge, y0, about(u, mid).abs().powf(2.2)),
            );
            let white = unlike(c, [[236.0, 239.0, 246.0], [92.0, 98.0, 116.0]]);
            add(points, white, clamp01(k * 1.6));
        }
        Mark::Stubble => {
            let y0 = head.eyes_y + 2.6;
            let mid = middle(head, y0, spots);
            let inner = |u: f64| {
                let a = about(u, mid);
                let lip = mouth_y - 2.1 + 0.7 * (-(a * 6.0).powi(2)).exp();
                lerp(lip, y0, a.abs().powf(2.4))
            };
            let points = jaw(head, y0, 2, |_, _| 0.08, inner);
            add(points, mix(c, INK, 0.24), clamp01(k));
        }
        Mark::Sunburn => {
            let hot = blush_to(c, [255.0, 74.0, 84.0], 0.72);
            let cheek = [
                [-3.2, 0.4],
                [-2.0, -1.3],
                [1.0, -1.7],
                [3.2, -0.9],
                [3.0, 1.0],
                [0.6, 1.6],
                [-2.0, 1.5],
            ];
            for (s, eye) in [(-1.0, left), (1.0, right)] {
                let (x, y) = (eye[0] + s * 2.1, lerp(eye[1], mouth_y, 0.86));
                let cheek = place(&flip(&cheek, s), [x, y], 0.0, k, k);
                add(within(&cheek, [x - s * 1.5, y], head), hot, 0.95);
            }
            let nose = [(left[0] + right[0]) / 2.0, lerp(right[1], mouth_y, 0.5)];
            add(place(&ellipse(1.7, 1.25), nose, 0.0, k, k), hot, 0.95);
        }
        Mark::Jersey => {
            let top = collar(head, spots);
            let room = head.base - head.mouth_y - 2.75;
            let rgb = unlike(c, [NAVY, [206.0, 52.0, 62.0]]);
            add(cloth(head, &top), CLOTH, 1.0);
            if little {
                let lower = room * 0.36;
                add(stripe(head, |u| top(u) + lower, 1.6), rgb, 1.0);
            } else {
                let gap = room / 2.4;
                for lower in [0.95, 0.95 + gap] {
                    let thick = (gap * 0.46).max(0.95);
                    add(stripe(head, |u| top(u) + lower, thick), rgb, 1.0);
                }
            }
        }
        Mark::Neckerchief => return neckerchief(head, c, spots),
        // The whole looks' own.
        Mark::SeaDogBeard => {
            let y0 = head.eyes_y + 0.9;
            let mid = middle(head, y0, spots);
            let more = bumps(mid, 1.8, 0.45, 16.0, 2.3);
            // Over the mouth: no skin shows between the beard and the moustache.
            let edge = (mouth_y - 1.7).min(mouth.top - 0.95);
            let points = jaw(
                head,
                y0,
                1,
                |u, v| k * smooth(v * 2.0) * (1.1 + more(u)),
                |u| lerp(edge, y0, about(u, mid).abs().powf(2.6)),
            );
            add(points, [230.0, 235.0, 245.0], clamp01(k * 1.6));
            let hair = [
                [0.0, -0.9],
                [1.9, -1.9],
                [4.4, -1.3],
                [7.2, 0.6],
                [7.2, 0.6],
                [4.6, 1.5],
                [2.2, 1.1],
                [0.0, 0.3],
                [-2.2, 1.1],
                [-4.6, 1.5],
                [-7.2, 0.6],
                [-7.2, 0.6],
                [-4.4, -1.3],
                [-1.9, -1.9],
            ];
            let hair = moustache(&hair, -1.9, spots, k, k);
            add(hair, [196.0, 205.0, 224.0], 1.0);
        }
        Mark::Silk => {
            let hair = [
                [0.0, -0.35],
                [1.5, -1.0],
                [3.4, -0.5],
                [5.6, -1.9],
                [5.6, -1.9],
                [4.7, 0.5],
                [2.6, 0.75],
                [0.0, 0.35],
                [-2.6, 0.75],
                [-4.7, 0.5],
                [-5.6, -1.9],
                [-5.6, -1.9],
                [-3.4, -0.5],
                [-1.5, -1.0],
            ];
            let ky = k * if little { 1.35 } else { 1.0 };
            out = neckerchief(head, c, spots);
            out.push(fill(moustache(&hair, -2.3, spots, k, ky), shade(c, 0.72)));
        }
        _ => {}
    }
    out
}

/// A cloth knotted on the side: its knot goes round the head.
fn neckerchief(head: &Shape, c: Rgb, spots: &Spots) -> Vec<Fill> {
    let rgb = unlike(c, [RED, NAVY, CLOTH]);
    let top = collar(head, spots);
    let radius = head.half_at(head.mouth_y + 3.4);
    let x = 16.0 + radius * held(0.42 + spots.turn, -1.1, 0.95).sin();
    let at = [x, top((x - 16.0) / 13.0) + 1.9];
    let ends = [
        [-0.6, 0.0],
        [-0.2, 2.8],
        [-2.6, 5.6],
        [-2.6, 5.6],
        [0.6, 5.2],
        [1.4, 3.4],
        [3.6, 5.4],
        [3.6, 5.4],
        [4.4, 2.6],
        [1.4, -0.2],
    ];
    let knot = [
        [-1.8, -1.6],
        [1.6, -1.9],
        [2.2, 0.6],
        [1.0, 1.9],
        [-1.4, 1.6],
        [-2.2, 0.0],
    ];
    vec![
        fill(cloth(head, &top), rgb),
        fill(place(&ends, at, 0.0, spots.k, spots.k), shade(rgb, 0.34)),
        fill(place(&knot, at, 0.0, spots.k, spots.k), tint(rgb, 0.2)),
    ]
}

// ── On the head ────────────────────────────────────────────────────────────────────────────────

/// A soft crown, `w` wide on each side and `h` high, that goes `out` beyond its band.
fn crown(w: f64, h: f64, out: f64) -> [P; 10] {
    [
        [-w + 0.4, -1.9],
        [-w - out, -h * 0.56],
        [-w - out * 0.45, -h * 0.86],
        [-w * 0.5, -h * 1.03],
        [0.0, -h * 1.07],
        [w * 0.5, -h * 1.03],
        [w + out * 0.45, -h * 0.86],
        [w + out, -h * 0.56],
        [w - 0.4, -1.9],
        [0.0, -1.5],
    ]
}

/// The back of an oilskin, long to keep the rain off the neck: it falls behind the head, `low` wide
/// at the eyes, and turns `out` at its end.
fn flaps(w: f64, low: f64, room: f64, out: f64) -> Vec<P> {
    let side = [
        [w * 0.8, -3.0],
        [w + 1.7, -0.4],
        [low + out * 0.62, room * 0.36],
        [low + out, room * 0.72],
        [low + out + 0.5, room * 0.9],
        [low + out - 1.6, room * 1.02],
        [low - 2.0, room * 0.92],
    ];
    let mut points = side.to_vec();
    points.extend(flip(&side, -1.0).into_iter().rev());
    points
}

/// The shapes of a sailor's hat on `on`'s head, in its colour `c`. Pushed back, it slides and tilts
/// about the head: `How::cap`.
pub(super) fn hat(top: Top, on: &On, c: Rgb, worn: &mut OnHead) {
    let How {
        lean,
        lift,
        k,
        cap,
        turn,
        pitch,
        ..
    } = on.how;
    let room = on.room;
    let put = |f: f64, points: &[P], deg: f64, rgb: Rgb, dx: f64| {
        let y = on.y0 + f * room - lift * 0.4 - cap * 2.0;
        on.put(
            points,
            [16.0 + dx + cap * 0.5, y],
            deg + on.sway() - cap * 9.0,
            rgb,
        )
    };
    let (back, front) = (&mut worn.back, &mut worn.front);
    // The cloth over its own shadow: the crown a little smaller, about its middle.
    let lit = |crown: [P; 10], h: f64, [x, dx]: [f64; 2], [y, dy]: [f64; 2]| {
        crown.map(|[u, v]| [u * x - dx, (v + h * 0.62) * y - h * 0.62 - dy])
    };
    let pompom = |rx: f64, ry: f64, at: P| place(&ellipse(rx, ry), at, 0.0, 1.0, 1.0);
    match top {
        Top::Sailor => {
            const F: f64 = 0.2;
            const TILT: f64 = -4.0;
            let (w, h) = (on.half(F) - 0.1, 7.2);
            let felt = crown(w, h, 2.7);
            front.push(put(F, &felt, TILT, FOLD, 0.0));
            let over = lit(felt, h, [0.95, 0.1], [0.84, 0.15]);
            front.push(put(F, &over, TILT, CLOTH, 0.0));
            let band = [
                [-w, 0.9],
                [-w, 0.9],
                [-w - 0.1, -2.5],
                [-w * 0.5, -3.1],
                [0.0, -3.3],
                [w * 0.5, -3.1],
                [w + 0.1, -2.5],
                [w, 0.9],
                [w, 0.9],
                [w * 0.5, 0.2],
                [0.0, 0.0],
                [-w * 0.5, 0.2],
            ];
            let navy = unlike(c, [NAVY, [24.0, 28.0, 42.0]]);
            front.push(put(F, &band, TILT, navy, 0.0));
            let ball = pompom(2.9, 2.5, [0.0, -h - 0.9]);
            front.push(put(F, &ball, TILT + lean * 0.1, RED, 0.0));
        }
        Top::WhiteCap => {
            const F: f64 = 0.2;
            const TILT: f64 = 9.0;
            let w = on.half(F);
            let felt = [
                [-w * 0.86, -4.0],
                [-w * 0.82, -7.4],
                [-w * 0.42, -9.3],
                [0.0, -9.7],
                [w * 0.42, -9.3],
                [w * 0.82, -7.4],
                [w * 0.86, -4.0],
            ];
            let rolled = |g: f64| {
                [
                    [-w * 0.93 - g, 0.8 + g],
                    [-w - 1.5 - g, -4.4],
                    [-w - 1.2 - g, -5.6 - g],
                    [0.0, -6.2 - g],
                    [w + 1.2 + g, -5.6 - g],
                    [w + 1.5 + g, -4.4],
                    [w * 0.93 + g, 0.8 + g],
                    [0.0, 1.7 + g],
                ]
            };
            front.push(put(F, &felt, TILT, FOLD, 0.0));
            front.push(put(F, &rolled(0.35), TILT, shade(FOLD, 0.12), 0.0));
            let over = rolled(-0.2).map(|[x, y]| [x, y - 0.25]);
            front.push(put(F, &over, TILT, CLOTH, 0.0));
        }
        Top::Oilskin | Top::SeaDog => {
            // The sea dog's is larger, and yellow whatever his head.
            let dog = top == Top::SeaDog;
            let rgb = match dog {
                true => OIL,
                false => unlike(c, [OIL, [52.0, 104.0, 176.0]]),
            };
            let (f, more, out) = if dog {
                (0.24, 5.0, 4.0)
            } else {
                (0.26, 4.6, 3.4)
            };
            let (w, h) = (on.half(f), room * f + more);
            let behind = flaps(w, on.head.half_at(on.eyes), room, out);
            let shadow = mix(rgb, if rgb == OIL { RUST } else { INK }, 0.5);
            back.push(put(f, &behind, 0.0, shadow, 0.0));
            let [wide, flat, high, tall] = match dog {
                true => [0.98, 0.64, 0.97, 1.15],
                false => [0.96, 0.62, 0.95, 1.14],
            };
            let felt = [
                [-w, 0.2],
                [-w * wide, -h * 0.5],
                [-w * flat, -h * high],
                [0.0, -h * tall],
                [w * flat, -h * high],
                [w * wide, -h * 0.5],
                [w, 0.2],
            ];
            front.push(put(f, &felt, 0.0, rgb, 0.0));
            if !dog {
                let seam = [
                    [-1.0, 0.0],
                    [-0.8, -h * 1.02],
                    [0.0, -h * 1.16],
                    [0.8, -h * 1.02],
                    [1.0, 0.0],
                ];
                front.push(put(f, &seam, 0.0, shade(rgb, 0.17), 0.0));
            }
            let [tip, end, rise, peak, low, light] = match dog {
                true => [3.2, 2.1, 3.0, 3.8, 0.5, 0.34],
                false => [2.6, 1.9, 2.5, 3.1, 0.6, 0.28],
            };
            let brim = [
                [-w - tip, end],
                [-w - tip + 0.4, 0.2],
                [-w * 0.6, -rise],
                [0.0, -peak],
                [w * 0.6, -rise],
                [w + tip - 0.4, 0.2],
                [w + tip, end],
                [w * 0.7, 0.9],
                [0.0, low],
                [-w * 0.7, 0.9],
            ];
            front.push(put(f, &brim, 0.0, tint(rgb, light), 0.0));
        }
        Top::Deckhand => {
            const F: f64 = 0.17;
            const TILT: f64 = -9.0;
            const ASIDE: f64 = -0.5;
            // The lock: out from under the band on the high side, it falls and curls to a point. Its
            // root, hidden, is longer when the cap is pushed back.
            let lock = [
                [6.4, -2.6],
                [6.0, 0.2],
                [3.7, 2.6],
                [1.0, 4.2],
                [-0.5, 6.2],
                [-2.3, 5.8],
                [-2.3, 5.8],
                [-1.5, 4.6],
                [-1.5, 2.9],
                [-1.0, 0.4],
                [0.6, -2.6],
            ];
            let mut lock = turned(&lock, 11.0, turn);
            for [_, y] in &mut lock {
                if *y > 0.0 {
                    *y += 1.4 * pitch * clamp01(*y / 6.0);
                } else {
                    *y *= 1.0 + 1.3 * cap.max(0.0);
                }
            }
            front.push(Fill {
                alpha: clamp01(k * 2.0),
                ..put(0.2, &lock, lean * 0.35, shade(c, 0.55), 0.0)
            });
            let (w, h) = (on.half(F) - 0.3, 7.0);
            let felt = crown(w, h, 2.9);
            front.push(put(F, &felt, TILT, FOLD, ASIDE));
            let over = lit(felt, h, [0.955, 0.15], [0.83, 0.2]);
            front.push(put(F, &over, TILT, CLOTH, ASIDE));
            let band = [
                [-w + 0.3, 1.5],
                [-w - 0.5, 0.5],
                [-w - 0.2, -2.5],
                [-w * 0.5, -3.2],
                [0.0, -3.4],
                [w * 0.5, -3.2],
                [w + 0.2, -2.5],
                [w + 0.5, 0.5],
                [w - 0.3, 1.5],
                [w * 0.5, 0.2],
                [0.0, -0.2],
                [-w * 0.5, 0.2],
            ];
            front.push(put(F, &band, TILT, NAVY, ASIDE));
            let ball = pompom(3.0, 2.6, [0.4, -h - 1.1]);
            front.push(put(F, &ball, TILT + lean * 0.1, RED, ASIDE));
        }
        Top::Dandy => {
            const F: f64 = 0.16;
            const TILT: f64 = 13.0;
            const ASIDE: f64 = 1.3;
            // The hair: a wave from the high side across the forehead, its end turned up. What is on
            // the outline stays there in a turn.
            let wave = [
                [5.0, -2.6],
                [3.4, 0.4],
                [-1.0, 2.6],
                [-6.0, 2.9],
                [-9.2, 4.0],
                [-10.4, 8.6],
            ];
            let mut hair = turned(&wave, 12.4, turn);
            hair.extend([
                [-11.3, 9.4],
                [-12.0, 8.4],
                [-12.6, 3.6],
                [-11.8, -0.6],
                [-8.4, -3.9],
                [-2.6, -5.0],
            ]);
            front.push(Fill {
                alpha: clamp01(k * 2.0),
                ..put(0.2, &hair, lean * 0.2, shade(c, 0.66), 0.0)
            });
            let w = on.half(F) - 0.4;
            let felt = [
                [-w * 0.84, -3.6],
                [-w * 0.8, -7.0],
                [-w * 0.4, -8.9],
                [0.0, -9.3],
                [w * 0.4, -8.9],
                [w * 0.8, -7.0],
                [w * 0.84, -3.6],
            ];
            let rolled = |g: f64| {
                [
                    [-w * 0.9 - g, 0.7 + g],
                    [-w - 1.5 - g, -4.0],
                    [-w - 1.1 - g, -5.2 - g],
                    [0.0, -6.0 - g],
                    [w + 1.1 + g, -5.2 - g],
                    [w + 1.5 + g, -4.0],
                    [w * 0.9 + g, 0.7 + g],
                    [0.0, 1.6 + g],
                ]
            };
            front.push(put(F, &felt, TILT, FOLD, ASIDE));
            front.push(put(F, &rolled(0.35), TILT, shade(FOLD, 0.12), ASIDE));
            let over = rolled(-0.2).map(|[x, y]| [x, y - 0.25]);
            front.push(put(F, &over, TILT, CLOTH, ASIDE));
        }
        _ => {}
    }
}

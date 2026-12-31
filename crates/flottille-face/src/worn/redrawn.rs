//! What a new face wears (#2695), as the validated prototype draws it: hats that sit on the brow, hair
//! under them, glasses, a beard and an outfit, over the pieces of today that stay (ears, an antenna,
//! a sprout, whiskers, a muzzle), which the modules beside this one draw.
//!
//! An outline here is the curve itself, its corners sharp: nothing smooths it again. Hats, hair and
//! outfits are cut from the head's own outline, so that they fit any head and one that morphs.

mod hair;
mod hats;
mod outfit;

use super::{
    Fill, How, MouthBox, OnHead, P, Rgb, SKIN, Spots, clamp01, ellipse, fill, held, lerp, mix,
    place, unlike,
};
use crate::geometry::smooth;
use crate::life::{Shape, curves};
use crate::look::{Beard, Glasses, Hair, HairColour, Mark, Outfit, Top};
use crate::model::{VIEW, timing::MOUTH_EYES_UP};

/// An outline said as the prototype says it, step by step from a corner: `L` a line to a point, `Q` a
/// curve by its control and its end, `C` one by its two controls and its end.
macro_rules! trace {
    (M($x:expr, $y:expr) $($step:ident($($v:expr),+))*) => {{
        #[allow(unused_mut)]
        let mut path = $crate::worn::redrawn::Path(vec![[$x, $y]]);
        $(path.$step([$($v),+]);)*
        path.0
    }};
}
use trace;

struct Path(Vec<P>);

#[allow(non_snake_case)]
impl Path {
    fn L(&mut self, to: P) {
        self.0.push(to);
    }

    fn Q(&mut self, [a, b, x, y]: [f64; 4]) {
        const STEPS: usize = 8;
        let from = self.0[self.0.len() - 1];
        self.0.extend((1..=STEPS).map(|i| {
            let t = i as f64 / STEPS as f64;
            let u = 1.0 - t;
            let along = |p: f64, q: f64, r: f64| u * u * p + 2.0 * u * t * q + t * t * r;
            [along(from[0], a, x), along(from[1], b, y)]
        }));
    }

    fn C(&mut self, [a, b, c, d, x, y]: [f64; 6]) {
        const STEPS: usize = 14;
        let from = self.0[self.0.len() - 1];
        self.0.extend((1..=STEPS).map(|i| {
            let t = i as f64 / STEPS as f64;
            let u = 1.0 - t;
            let along = |p: f64, q: f64, r: f64, s: f64| {
                u * u * u * p + 3.0 * u * u * t * q + 3.0 * u * t * t * r + t * t * t * s
            };
            [along(from[0], a, c, x), along(from[1], b, d, y)]
        }));
    }
}

/// What a new face has beside its head, its eyes, its mouth, its top and its mark, each with how large
/// it is while it grows in or shrinks away, 1 at rest.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Dress {
    pub hair: (Hair, f64),
    /// The colour of the hair, the beard and the brows.
    pub ink: Rgb,
    pub glasses: (Glasses, f64),
    pub beard: (Beard, f64),
    pub outfit: (Outfit, f64),
    pub brows: f64,
}

impl Dress {
    fn is_bare(&self) -> bool {
        self.hair.0 == Hair::None
            && self.glasses.0 == Glasses::None
            && self.beard.0 == Beard::None
            && self.outfit.0 == Outfit::None
    }
}

/// The colour of a head of hair.
pub(crate) fn hair_ink(colour: HairColour) -> Rgb {
    match colour {
        HairColour::Black => [62.0, 64.0, 84.0],
        HairColour::Brown => [112.0, 76.0, 58.0],
        HairColour::Red => [176.0, 88.0, 50.0],
        HairColour::Blond => [228.0, 192.0, 118.0],
        HairColour::Grey => [184.0, 188.0, 198.0],
    }
}

/// The skin where hair is shaved, or shows.
fn stubble(c: Rgb, k: f64) -> Rgb {
    mix(c, [30.0, 26.0, 44.0], k)
}

/// Everything worn, by where it is laid: behind the head, on it and under the eyes, and over the eyes
/// and the mouth. And the head itself, less what a hat covers of it.
pub(crate) struct Worn {
    pub back: Vec<Fill>,
    pub head: Vec<P>,
    pub over: Vec<Fill>,
    pub front: Vec<Fill>,
}

/// The head things are worn on: its outline and its colour, the height of its eyes, how far it is
/// tilted, in degrees, and how what it wears follows it.
pub(crate) struct On<'a> {
    pub head: &'a Shape,
    pub rgb: Rgb,
    pub eyes: f64,
    pub roll: f64,
    pub how: How,
    pub spots: &'a Spots,
}

/// What a face wears: `top` on its head, `mark` and `dress`.
pub(crate) fn worn(top: Top, mark: Mark, dress: &Dress, on: &On) -> Worn {
    let &On {
        head,
        rgb: c,
        eyes,
        roll,
        how,
        spots,
    } = on;
    let hat = hats::hat(top, head, c, eyes, how);
    let is_hat = hat.is_some();
    let (on_head, brow) = hat.unwrap_or_else(|| {
        let OnHead { back, front } = super::on_head(top, head, c, eyes, how);
        let [back, front] = [back, front].map(curves);
        (OnHead { back, front }, None)
    });
    // Until it is there whole, what a hat will cover shows round it.
    let brow = brow.filter(|_| how.k > 0.8);
    let (hair, k) = dress.hair;
    let hair = hair::hair(hair, head, c, dress.ink, eyes, roll, brow);
    let crown = [16.0, head.top_at(16.0)];
    let hair = [hair.back, hair.front].map(|fills| grown(fills, crown, k));
    let [hair_back, hair_front] = hair;

    let mut back = on_head.back;
    back.extend(hair_back);
    let mut over = curves(super::marks(mark, head, c, spots));
    over.extend(hair_front);
    over.extend(beard(dress, head, c, spots));
    let [panes, rims] = glasses(dress, head, spots);
    over.extend(panes);
    let (outfit, k) = dress.outfit;
    let foot = [16.0, head.base + 1.0];
    over.extend(grown(outfit::outfit(outfit, head, c, spots), foot, k));
    let mut front = rims;
    match is_hat {
        true => front.extend(on_head.front),
        false => over.extend(on_head.front),
    }
    let outline = smooth(&head.points);
    Worn {
        back,
        head: match brow {
            Some(y) => cut(&outline, y, Side::Under),
            None => outline,
        },
        over,
        front,
    }
}

/// `fills` as large as `k` about `at`, and fainter while they are small.
fn grown(mut fills: Vec<Fill>, at: P, k: f64) -> Vec<Fill> {
    if k != 1.0 {
        for fill in &mut fills {
            fill.alpha *= clamp01(k * 2.0);
            for p in &mut fill.points {
                *p = [lerp(at[0], p[0], k), lerp(at[1], p[1], k)];
            }
        }
    }
    fills
}

#[derive(Clone, Copy, PartialEq)]
enum Side {
    Over,
    Under,
}

/// What of a closed outline is over the height `y`, or under it.
fn cut(points: &[P], y: f64, side: Side) -> Vec<P> {
    let within = |p: P| match side {
        Side::Over => y - p[1],
        Side::Under => p[1] - y,
    };
    let mut out = Vec::with_capacity(points.len());
    for (i, &a) in points.iter().enumerate() {
        let b = points[(i + 1) % points.len()];
        let (u, v) = (within(a), within(b));
        if u >= 0.0 {
            out.push(a);
        }
        if (u >= 0.0) != (v >= 0.0) {
            out.push([lerp(a[0], b[0], u / (u - v)), y]);
        }
    }
    out
}

/// The head's outline, `by` larger.
fn larger(head: &Shape, by: f64) -> Vec<P> {
    let grown = head.points.map(|[x, y]| {
        let (a, b) = (x - 16.0, y - 16.5);
        let long = a.hypot(b).max(1e-6);
        [x + a / long * by, y + b / long * by]
    });
    smooth(&grown)
}

/// The part of `outline` on one side of the height `y`, from an end of its cut round to the other, and
/// half how wide the cut is: whoever asks closes it with an edge of its own. None where the outline
/// does not go.
fn opened(outline: &[P], y: f64, side: Side) -> Option<(Vec<P>, f64)> {
    let mut part = cut(outline, y, side);
    let n = part.len();
    let on = |p: P| (p[1] - y).abs() < 0.01;
    let at = (0..n).find(|&i| {
        let (a, b) = (part[i], part[(i + 1) % n]);
        on(a) && on(b) && (a[0] - b[0]).abs() > 4.0
    })?;
    part.rotate_left((at + 1) % n);
    let half = (part[0][0] - part[n - 1][0]).abs() / 2.0;
    Some((part, half))
}

/// The half width of an outline at `y`.
fn half_at(points: &[P], y: f64) -> f64 {
    let next = points.iter().cycle().skip(1);
    points.iter().zip(next).fold(0.0, |w: f64, (a, b)| {
        if (a[1] - y) * (b[1] - y) > 0.0 || a[1] == b[1] {
            return w;
        }
        w.max((lerp(a[0], b[0], (y - a[1]) / (b[1] - a[1])) - 16.0).abs())
    })
}

/// An oval about (`x`, `y`), as the prototype's: a little fuller than an ellipse.
fn oval(x: f64, y: f64, rx: f64, ry: f64) -> Vec<P> {
    trace![M(x - rx, y)
        C(x - rx, y - ry * 1.33, x + rx, y - ry * 1.33, x + rx, y)
        C(x + rx, y + ry * 1.33, x - rx, y + ry * 1.33, x - rx, y)]
}

/// The beard, round a mouth it leaves free.
fn beard(dress: &Dress, head: &Shape, c: Rgb, spots: &Spots) -> Vec<Fill> {
    let (beard, k) = dress.beard;
    if beard == Beard::None {
        return Vec::new();
    }
    let short = beard == Beard::Short;
    let mouth = spots.mouth_y;
    let y0 = mouth - 3.6;
    let outline = larger(head, if short { 0.35 } else { 0.0 });
    let Some((mut points, w)) = opened(&outline, y0, Side::Under) else {
        return Vec::new();
    };
    let x = |u: f64| 16.0 + u * w;
    points.extend(trace![M(x(-1.0), y0)
        Q(x(-0.86), mouth - 0.4, x(-0.5), mouth - 1.1)
        Q(x(-0.26), mouth - 2.5, x(0.0), mouth - 1.9)
        Q(x(0.26), mouth - 2.5, x(0.5), mouth - 1.1)
        Q(x(0.86), mouth - 0.4, x(1.0), y0)]);
    let mut out = vec![fill(
        points,
        if short { dress.ink } else { stubble(c, 0.27) },
    )];
    if short {
        let (at, [across, down]) = spots.mouth.skin;
        let lips = place(&ellipse(across, down), at, 0.0, 1.0, 1.0);
        out.push(fill(smooth(&lips), c));
    }
    grown(out, [16.0, mouth], k)
}

/// The glasses: their panes, under the eyes, and their rims over them.
fn glasses(dress: &Dress, head: &Shape, spots: &Spots) -> [Vec<Fill>; 2] {
    let (glasses, k) = dress.glasses;
    // How square, how wide and high beside an eye, how thick.
    let (n, [rx, ry], thick, ink) = match glasses {
        Glasses::None => return Default::default(),
        Glasses::Round => (2.0, [1.24, 1.2], 0.78_f64, [74.0, 52.0, 44.0]),
        Glasses::Square => (4.6, [1.3, 1.08], 1.05, [34.0, 36.0, 50.0]),
    };
    let t = if spots.little { thick.max(0.8) } else { thick };
    let ring = |[x, y]: P, rx: f64, ry: f64| -> Vec<P> {
        const POINTS: usize = 40;
        let at = |i: usize| {
            let (s, c) = (std::f64::consts::TAU * i as f64 / POINTS as f64).sin_cos();
            let soft = |v: f64| v.signum() * v.abs().powf(2.0 / n);
            [x + rx * soft(c), y + ry * soft(s)]
        };
        // Back on its first point, so that a hole joins it there.
        (0..=POINTS).map(at).collect()
    };
    let (mut panes, mut rims) = (Vec::new(), Vec::new());
    let sides = spots.eyes.map(|(at, narrow)| {
        let rx = spots.radius * rx * (0.55 + 0.45 * narrow) + 0.35;
        let ry = spots.radius * ry + 0.35;
        panes.push(Fill {
            alpha: 0.16,
            ..fill(ring(at, rx, ry), [255.0; 3])
        });
        let mut rim = ring(at, rx + t / 2.0, ry + t / 2.0);
        rim.extend(ring(at, rx - t / 2.0, ry - t / 2.0).into_iter().rev());
        rims.push(fill(rim, ink));
        (at, rx)
    });
    let [(left, l), (right, r)] = sides;
    let (a, b, y, h) = (
        left[0] + l - 0.1,
        right[0] - r + 0.1,
        left[1] - 0.5,
        t / 2.0,
    );
    let mid = (a + b) / 2.0;
    rims.push(fill(
        trace![M(a, y - h) Q(mid, y - 1.1 - h, b, y - h) L(b, y + h) Q(mid, y - 1.1 + h, a, y + h)],
        ink,
    ));
    for (s, (at, rx)) in super::SIDES.into_iter().zip(sides) {
        let (from, to) = (at[0] + s * rx, 16.0 + s * head.half_at(at[1]));
        if (to - from) * s > 0.3 {
            let (y, z) = (at[1] - 0.6, at[1] - 1.0);
            let temple = trace![M(from, y - h) L(to, z - h) L(to, z + h) L(from, y + h)];
            rims.push(fill(temple, ink));
        }
    }
    let middle = [(left[0] + right[0]) / 2.0, left[1]];
    [panes, rims].map(|fills| grown(fills, middle, k))
}

/// How the face is set in its box for what it wears: so much smaller, about the middle of the box's
/// bottom edge, then so much lower ([`super::fit`] says why). Told by where all of it is on a head
/// that looks straight ahead, with the room its expressions and its temper need to move.
pub(crate) fn fit(top: Top, mark: Mark, dress: &Dress, head: &Shape) -> [f64; 2] {
    if top == Top::None && dress.is_bare() {
        return [1.0, 0.0];
    }
    /// Over it, under it, and on each side.
    const ROOM: [f64; 3] = [1.35, 1.0, 1.9];
    let eyes = [-1.0, 1.0].map(|side| ([16.0 + side * 5.5, head.eyes_y], 1.0));
    let spots = Spots {
        eyes,
        radius: 3.5,
        mouth_y: head.mouth_y,
        k: 1.0,
        little: false,
        mouth: MouthBox {
            skin: ([16.0, head.mouth_y], SKIN),
            ..MouthBox::default()
        },
        turn: 0.0,
    };
    let how = How {
        lean: 0.0,
        lift: 0.0,
        perk: 1.0,
        k: 1.0,
        cap: 0.0,
        turn: 0.0,
        pitch: 0.0,
    };
    // At their whole size; glasses stay on the face.
    let dress = Dress {
        hair: (dress.hair.0, 1.0),
        glasses: (Glasses::None, 1.0),
        beard: (dress.beard.0, 1.0),
        outfit: (dress.outfit.0, 1.0),
        ..*dress
    };
    let on = On {
        head,
        rgb: [0.0; 3],
        // Without a mouth the eyes are lower, and a hat with them: with one, it is the highest.
        eyes: head.eyes_y - MOUTH_EYES_UP,
        roll: 0.0,
        how,
        spots: &spots,
    };
    let worn = worn(top, mark, &dress, &on);
    let fills = worn.back.iter().chain(&worn.over).chain(&worn.front);
    let outlines = fills.map(|fill| &fill.points).chain([&worn.head]);
    let points = outlines.flatten();
    let [high, low, wide] = points.fold([f64::MAX, f64::MIN, 0.0], |[h, l, w], &[x, y]| {
        [h.min(y), l.max(y), f64::max(w, (x - 16.0).abs())]
    });
    let (high, low, wide) = (high - ROOM[0], low + ROOM[1], wide + ROOM[2]);
    let [_, ceiling, side] = VIEW;
    let floor = ceiling + side;
    let size = (side / (low - high)).min(side / 2.0 / wide).min(1.0);
    let at = |y: f64| floor + (y - floor) * size;
    [size, held(0.0, ceiling - at(high), floor - at(low))]
}

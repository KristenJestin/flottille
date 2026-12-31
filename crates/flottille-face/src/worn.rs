//! What a face wears and what it is marked with, as outlines: the prototype's
//! (`docs/research/face-worn.js`), shape by shape, back to front.
//!
//! Everything is made from the head's own outline, so that it fits any head, a head that morphs
//! too, and from the head's one colour. What is on the head trails its moves ([`How`]). A hat puts
//! nothing on the face, which is a mark's, and never has the head's colour: it takes its second one
//! ([`unlike`]).

pub(crate) mod redrawn;
mod sailor;

use std::f64::consts::PI;

use super::Head;
use super::geometry::edge_distance;
use super::life::{Rgb, Shape};
use super::look::{Mark, Top};
use super::model::{EYE_POINTS, P, TOP, VIEW, clamp01, lerp};

/// An outline to fill. Here its points are the controls of a smooth curve, a point said twice
/// being a sharp one; in a drawing, the curve itself.
#[derive(Clone, Debug, PartialEq)]
pub struct Fill {
    pub points: Vec<P>,
    pub rgb: Rgb,
    /// Its opacity, 0 to 1.
    pub alpha: f64,
}

/// How what is on the head stands: the degrees it trails by, how far it is thrown up, how far it
/// stands up (1) or droops (-1), and how large it is while it grows in, 0 to 1. Then what a sailor's
/// hat alone reads: how far it is pushed back (1) or slid down (-1), the angle the head is turned
/// by, in radians, and its pitch.
#[derive(Clone, Copy, Debug)]
pub(crate) struct How {
    pub lean: f64,
    pub lift: f64,
    pub perk: f64,
    pub k: f64,
    pub cap: f64,
    pub turn: f64,
    pub pitch: f64,
}

/// Where a mark goes: the place of each eye when it looks straight ahead, and how narrow it is
/// there; the eyes' radius, the mouth's height, how large the mark is while it grows in, and
/// whether the face is a small one (22 px or less), whose marks are heavier. And what a mark in the
/// middle of the face follows: the mouth as it is drawn, and the angle the head is turned by, in
/// radians.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Spots {
    pub eyes: [(P, f64); 2],
    pub radius: f64,
    pub mouth_y: f64,
    pub k: f64,
    pub little: bool,
    pub mouth: MouthBox,
    pub turn: f64,
}

/// A mouth as it is drawn at an instant, its expression, its gaze and its turn in it: its middle,
/// the top and the bottom of its ink there, its tilt in degrees, how far its ends hang under its
/// middle, and the skin a beard leaves round it: its middle, and half its width and its height.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct MouthBox {
    pub at: P,
    pub top: f64,
    pub bottom: f64,
    pub tilt: f64,
    pub drop: f64,
    pub skin: (P, [f64; 2]),
}

/// The least of that skin.
pub(crate) const SKIN: [f64; 2] = [2.9, 1.55];

impl MouthBox {
    /// That of an outline whose stroke goes `ink` beyond it.
    pub(crate) fn of(points: &[P; EYE_POINTS], ink: f64) -> Self {
        let (left, right) = (points[0], points[TOP]);
        let (top, bottom) = (points[TOP / 2][1], points[TOP + TOP / 2][1]);
        let y = (top + bottom) / 2.0;
        let wide = (right[0] - left[0]).max(1.6);
        let (at, drop) = (
            [(left[0] + right[0]) / 2.0, y],
            (left[1] + right[1]) / 2.0 - y,
        );
        Self {
            at,
            skin: skin(points, ink, at, drop),
            top: top - ink,
            bottom: bottom + ink,
            tilt: (right[1] - left[1]).atan2(wide).to_degrees(),
            drop,
        }
    }
}

/// The skin round a mouth of these points, whose ink goes `ink` past them, `at` its middle, its ends
/// hanging `drop` under it.
fn skin(points: &[P; EYE_POINTS], ink: f64, at: P, drop: f64) -> (P, [f64; 2]) {
    // A frown hangs under its middle: the skin is round the whole of it.
    let at = [at[0], at[1] + drop.max(0.0) / 2.0];
    let across = SKIN[0].max((points[TOP][0] - points[0][0]) / 2.0 + 1.1);
    let tall = points[TOP + TOP / 2][1] - points[TOP / 2][1];
    let down = SKIN[1].max(tall / 2.0 + ink + 0.75);
    // Then so much larger that no point of a mouth that is long and bent leaves it. The oval, drawn
    // smooth, is a little within its two halves.
    const WITHIN: f64 = 0.985;
    let mut k: f64 = 0.0;
    for [x, y] in points {
        let far = |x: f64, y: f64| ((x - at[0]) / across).hypot((y - at[1]) / down);
        // The ink goes round the point: few are so near the edge that it matters which way.
        if far(*x, *y) + ink / down > WITHIN {
            for way in 0..16 {
                let (s, c) = (f64::from(way) * PI / 8.0).sin_cos();
                k = k.max(far(x + ink * c, y + ink * s));
            }
        }
    }
    let k = k / WITHIN;
    (at, [across, down].map(|r| r * k.max(1.0)))
}

// ── The box ──────────────────────────────────────────────────────────────────────────────────

/// How a face that wears `top` on `head`, and is marked with `mark`, is set in its box ([`super::VIEW`]), which holds a plain
/// one: so much smaller, about the middle of the box's bottom edge, then so much lower. What is worn
/// is then whole, at rest in every expression; the face is kept as large as that allows, and one size
/// through all of them. A plain face, and what fits, is left as it is.
pub(crate) fn fit(top: Top, mark: Mark, head: Head) -> [f64; 2] {
    let [size, lower] = match top {
        // Each on its own head, with its own mark.
        Top::Deckhand => [1.0, 0.54],
        Top::SeaDog => [0.953, -0.24],
        Top::Dandy => [0.972, -0.74],
        _ => *fits(top).get(head as usize).unwrap_or(&[1.0, 0.0]),
    };
    let Some(&low) = lowest(mark).get(head as usize) else {
        return [size, lower];
    };
    // What hangs under the chin is whole too: the face goes up by what it lacks, and is a little
    // smaller when what is on its head has no room for that.
    let [_, _, side] = VIEW;
    let bottom = VIEW[1] + side;
    let lacks = (low - bottom) * size + lower;
    if lacks <= 0.0 {
        return [size, lower];
    }
    if top == Top::None {
        return [size, lower - lacks];
    }
    let highest = bottom - (side + lower) / size;
    let size = side / (low - highest);
    [size, (bottom - low) * size]
}

/// The lowest a mark that may pass the chin goes, in every expression, by the place of the head in
/// [`Head::ALL`]; none for the others, which stay on the face.
#[rustfmt::skip]
fn lowest(mark: Mark) -> &'static [f64] {
    match mark {
        Mark::SeaBeard => &[33.05, 30.39, 30.74, 34.0, 33.52, 32.4, 32.82, 34.41, 32.63, 33.25],
        Mark::Stubble => &[30.57, 28.11, 28.32, 31.38, 31.15, 30.27, 30.3, 31.83, 30.13, 30.68],
        Mark::Neckerchief => &[33.77, 34.57, 33.63, 33.93, 33.69, 33.4, 34.41, 35.4, 34.68, 33.78],
        _ => &[],
    }
}

/// By the place of the head in [`Head::ALL`].
#[rustfmt::skip]
fn fits(top: Top) -> [[f64; 2]; 10] {
    match top {
        Top::Cat => [[1.0, 0.3], [1.0, 0.0], [1.0, 0.0], [1.0, 0.0], [1.0, 0.8],
            [1.0, 0.51], [1.0, 0.0], [1.0, 0.0], [1.0, 0.0], [1.0, 0.04]],
        Top::Rabbit => [[1.0, 2.16], [1.0, 0.0], [1.0, 0.0], [0.98, 1.77], [0.981, 2.0],
            [1.0, 1.98], [1.0, 0.0], [0.96, 1.32], [1.0, 1.33], [1.0, 1.85]],
        Top::Floppy => [[0.941, 0.0], [0.995, 0.0], [0.982, 0.0], [0.947, 0.0], [0.942, 0.0],
            [0.941, 0.0], [0.962, 0.0], [0.946, 0.0], [0.96, 0.0], [0.941, 0.0]],
        Top::Antenna => [[1.0, 1.62], [1.0, 0.0], [1.0, 0.0], [0.972, 1.79], [0.997, 2.04],
            [1.0, 1.38], [1.0, 0.0], [0.95, 1.31], [1.0, 0.97], [1.0, 1.87]],
        Top::Sprout => [[1.0, 0.0], [1.0, 0.0], [1.0, 0.0], [1.0, 1.05], [1.0, 0.29],
            [1.0, 0.0], [1.0, 0.0], [0.997, 1.37], [1.0, 0.0], [1.0, 0.0]],
        Top::Leaves => [[0.941, 0.0], [1.0, 0.0], [0.996, 0.0], [1.0, 0.0], [1.0, 0.0],
            [0.906, 0.0], [0.936, 0.0], [1.0, 0.04], [1.0, 0.0], [0.95, 0.0]],
        Top::Mohawk => [[1.0, 1.85], [1.0, 0.0], [1.0, 0.0], [0.966, 1.77], [0.991, 2.04],
            [1.0, 1.62], [1.0, 0.0], [0.945, 1.33], [1.0, 1.21], [1.0, 2.11]],
        Top::Bun => [[1.0, 0.93], [1.0, 0.0], [1.0, 0.0], [0.989, 1.8], [1.0, 1.48],
            [1.0, 0.69], [1.0, 0.0], [0.967, 1.35], [1.0, 0.28], [1.0, 1.19]],
        Top::Beanie => [[1.0, 0.53], [1.0, 0.0], [1.0, 0.0], [1.0, 1.83], [1.0, 1.08],
            [1.0, 0.29], [1.0, 0.0], [0.977, 1.35], [1.0, 0.0], [1.0, 0.78]],
        Top::Mushroom => [[1.0, 0.0], [1.0, 0.0], [1.0, 0.0], [1.0, 0.0], [1.0, 0.0],
            [0.98, 0.0], [1.0, 0.0], [1.0, 0.27], [1.0, 0.0], [1.0, 0.0]],
        Top::Musician => [[0.973, 0.0], [0.943, 0.0], [0.928, 0.0], [0.946, 0.0], [0.908, 0.0],
            [0.956, 0.0], [0.933, 0.0], [0.974, 0.0], [0.93, 0.0], [0.958, 0.0]],
        Top::Builder => [[1.0, 0.0], [1.0, 0.0], [1.0, 0.0], [1.0, 0.48], [1.0, 0.0],
            [1.0, 0.0], [1.0, 0.0], [1.0, 1.11], [1.0, 0.0], [1.0, 0.0]],
        Top::Cook => [[0.951, 2.51], [1.0, 1.6], [1.0, 2.23], [0.906, 1.65], [0.927, 1.91],
            [0.965, 2.84], [1.0, 0.82], [0.893, 1.26], [0.98, 3.06], [0.944, 2.39]],
        Top::Painter => [[1.0, 0.0], [1.0, 0.0], [1.0, 0.0], [1.0, 0.8], [1.0, 0.04],
            [1.0, 0.0], [1.0, 0.0], [1.0, 1.24], [1.0, 0.0], [1.0, 0.0]],
        Top::Gardener => [[0.975, 0.0], [1.0, 0.0], [1.0, 0.0], [1.0, 0.24], [1.0, 0.0],
            [0.927, 0.0], [0.968, 0.0], [1.0, 0.72], [1.0, 0.0], [1.0, 0.0]],
        Top::Scientist => [[0.855, 0.0], [0.909, 0.0], [0.882, 0.0], [0.919, 0.0], [0.908, 0.0],
            [0.838, 0.0], [0.845, 0.0], [0.922, 0.0], [0.925, 0.0], [0.858, 0.0]],
        Top::Student => [[1.0, 0.02], [1.0, 0.0], [1.0, 0.0], [0.997, 1.21], [1.0, 0.57],
            [1.0, 0.0], [1.0, 0.0], [0.989, 1.33], [1.0, 0.0], [1.0, 0.28]],
        Top::Detective => [[0.904, 0.0], [1.0, 0.0], [0.962, 0.0], [0.983, 1.8], [0.974, 0.7],
            [0.868, 0.0], [0.896, 0.0], [0.961, 1.34], [0.991, 0.19], [0.912, 0.0]],
        Top::Captain => [[1.0, 0.0], [1.0, 0.0], [1.0, 0.0], [1.0, 0.93], [1.0, 0.17],
            [0.977, 0.0], [1.0, 0.0], [0.997, 1.39], [1.0, 0.0], [1.0, 0.0]],
        Top::Astronaut => [[0.901, 0.0], [0.866, 0.0], [0.852, 0.0], [0.878, -0.89], [0.838, -0.6],
            [0.883, 0.0], [0.858, 0.0], [0.904, -1.39], [0.856, 0.0], [0.886, -0.14]],
        Top::Athlete => [[0.912, 0.0], [1.0, 0.0], [0.968, 0.0], [1.0, 0.0], [0.983, 0.0],
            [0.88, 0.0], [0.905, 0.0], [1.0, 0.0], [0.999, 0.0], [0.914, 0.0]],
        Top::Banker => [[1.0, 0.0], [1.0, 0.0], [1.0, 0.0], [1.0, 0.91], [1.0, 0.16],
            [0.979, 0.0], [1.0, 0.0], [1.0, 1.39], [1.0, 0.0], [1.0, 0.0]],
        Top::Shopkeeper => [[1.0, 0.77], [1.0, 0.0], [1.0, 0.0], [0.997, 1.8], [1.0, 1.21],
            [1.0, 0.53], [1.0, 0.0], [0.981, 1.35], [1.0, 0.07], [1.0, 0.95]],
        Top::Reporter => [[1.0, 0.0], [1.0, 0.0], [1.0, 0.0], [1.0, 0.86], [1.0, 0.14],
            [0.972, 0.0], [1.0, 0.0], [1.0, 1.33], [1.0, 0.0], [1.0, 0.0]],
        Top::Knight => [[1.0, 2.38], [1.0, 0.0], [1.0, 0.0], [0.953, 1.75], [0.977, 2.0],
            [1.0, 2.15], [1.0, 0.0], [0.932, 1.29], [1.0, 1.74], [0.997, 2.52]],
        Top::Wizard => [[0.958, 2.53], [1.0, 1.43], [1.0, 2.12], [0.913, 1.64], [0.935, 1.9],
            [0.973, 2.86], [1.0, 0.75], [0.905, 1.24], [0.987, 3.06], [0.952, 2.39]],
        Top::Jester => [[0.931, 0.0], [0.98, 0.0], [0.971, 0.0], [0.914, 0.0], [0.924, 0.0],
            [0.939, 0.0], [0.963, 0.0], [0.912, 0.0], [0.941, 0.0], [0.929, 0.0]],
        Top::Pirate => [[0.885, 0.0], [1.0, 0.0], [0.955, 0.0], [0.977, 1.77], [0.953, 0.1],
            [0.836, 0.0], [0.875, 0.0], [0.969, 1.33], [0.974, 0.0], [0.93, 0.0]],
        Top::Crown => [[1.0, 1.74], [1.0, 0.0], [1.0, 0.0], [0.973, 1.78], [0.998, 2.05],
            [1.0, 1.45], [1.0, 0.0], [0.961, 1.33], [1.0, 1.05], [1.0, 1.89]],
        Top::Sailor => [[0.991, 2.6], [1.0, 0.11], [1.0, 0.79], [0.943, 1.68], [0.967, 1.97],
            [0.961, 1.09], [1.0, 0.0], [0.935, 1.29], [1.0, 2.27], [0.985, 2.47]],
        Top::WhiteCap => [[1.0, 2.21], [1.0, 0.0], [1.0, 0.0], [0.967, 1.72], [0.989, 2.02],
            [0.959, 0.41], [1.0, 0.0], [0.958, 1.31], [1.0, 1.4], [1.0, 2.26]],
        Top::Oilskin => [[0.985, 0.0], [0.956, 0.0], [0.939, 0.0], [0.961, 0.0], [0.924, 0.0],
            [0.969, 0.0], [0.943, 0.0], [0.991, 1.37], [0.944, 0.0], [0.97, 0.0]],
        _ => [[1.0, 0.0]; 10],
    }
}

// ── Colours ────────────────────────────────────────────────────────────────────────────────────

const INK: Rgb = [17.0, 19.0, 24.0];
const WHITE: Rgb = [255.0; 3];

fn mix(a: Rgb, b: Rgb, k: f64) -> Rgb {
    [0, 1, 2].map(|i| lerp(a[i], b[i], k))
}

fn shade(c: Rgb, k: f64) -> Rgb {
    mix(c, INK, k)
}

fn tint(c: Rgb, k: f64) -> Rgb {
    mix(c, WHITE, k)
}

fn light(c: Rgb) -> Rgb {
    tint(c, 0.55)
}

fn dark(c: Rgb) -> Rgb {
    shade(c, 0.42)
}

/// What grows is green, paler on a green head.
fn leaf(c: Rgb) -> Rgb {
    if c[1] > c[0] && c[1] > c[2] {
        [150.0, 212.0, 84.0]
    } else {
        [104.0, 200.0, 96.0]
    }
}

/// Rose, paler on a red head.
fn blush(c: Rgb) -> Rgb {
    blush_to(c, [255.0, 70.0, 110.0], 0.55)
}

/// So much of `hot`, paler on a red head.
fn blush_to(c: Rgb, hot: Rgb, k: f64) -> Rgb {
    if c[0] > 190.0 && c[1] < 120.0 {
        light(c)
    } else {
        mix(c, hot, k)
    }
}

/// Amber, or ice blue on a warm head.
pub(crate) fn iris(c: Rgb) -> Rgb {
    if c[0] > 180.0 && c[0] > c[2] + 40.0 {
        [150.0, 222.0, 255.0]
    } else {
        [255.0, 200.0, 84.0]
    }
}

fn petal(c: Rgb) -> Rgb {
    if c[0] > 150.0 && c[1] < 170.0 {
        [255.0, 236.0, 190.0]
    } else {
        [255.0, 150.0, 186.0]
    }
}

pub(crate) fn brow(c: Rgb) -> Rgb {
    shade(c, 0.72)
}

/// The first of its colours that is not nearly the head's; the farthest from it if all are.
fn unlike<const N: usize>(c: Rgb, own: [Rgb; N]) -> Rgb {
    let far = |a: &Rgb| (a[0] - c[0]).hypot(a[1] - c[1]).hypot(a[2] - c[2]);
    let mut best = own[0];
    for rgb in own {
        if far(&rgb) >= 100.0 {
            return rgb;
        }
        if far(&rgb) > far(&best) {
            best = rgb;
        }
    }
    best
}

const RIM: Rgb = [128.0, 138.0, 164.0];
const NIGHT: Rgb = [34.0, 37.0, 48.0];
const STRAW: Rgb = [238.0, 203.0, 118.0];
const GOLD: Rgb = [255.0, 203.0, 66.0];
const STEEL: Rgb = [172.0, 182.0, 200.0];
const PALE: Rgb = [226.0, 230.0, 239.0];

// ── Outlines ───────────────────────────────────────────────────────────────────────────────────

/// An ellipse, in the points of an eye.
fn ellipse(rx: f64, ry: f64) -> Vec<P> {
    let at = |i: usize| (PI * i as f64 / TOP as f64).sin_cos();
    let top = (0..=TOP).map(at).map(|(s, c)| [-rx * c, -ry * s]);
    top.chain((1..TOP).map(at).map(|(s, c)| [rx * c, ry * s]))
        .collect()
}

/// Points about (0, 0), scaled, turned by `deg`, put at (`x`, `y`).
fn place(points: &[P], [x, y]: P, deg: f64, kx: f64, ky: f64) -> Vec<P> {
    let (s, c) = deg.to_radians().sin_cos();
    let put = |&[u, v]: &P| {
        let (p, q) = (u * kx, v * ky);
        [x + p * c - q * s, y + p * s + q * c]
    };
    points.iter().map(put).collect()
}

/// Mirrored when `side` is the left one.
fn flip(points: &[P], side: f64) -> Vec<P> {
    points.iter().map(|&[x, y]| [x * side, y]).collect()
}

/// `v` held between `a` and `b`, `b` the stronger.
fn held(v: f64, a: f64, b: f64) -> f64 {
    v.max(a).min(b)
}

/// Every point brought inside the head, towards the mark's centre.
fn within(points: &[P], [cx, cy]: P, head: &Shape) -> Vec<P> {
    let towards = |p: &P, k: f64| [lerp(cx, p[0], k), lerp(cy, p[1], k)];
    let bring = |p: &P| {
        let mut k = 1.0;
        while k > 0.3 {
            let q = towards(p, k);
            if edge_distance(&head.points, q).0 > 0.5 {
                return q;
            }
            k -= 0.06;
        }
        towards(p, 0.3)
    };
    points.iter().map(bring).collect()
}

/// Hair and close hats: the head's own upper outline, `grow` larger, closed by an edge of its own,
/// whose y is `edge(u)`, u from -1 to 1.
fn crown(head: &Shape, half: f64, k: f64, grow: f64, edge: impl Fn(f64) -> f64) -> Vec<P> {
    const N: usize = 14;
    let (mut up, mut low) = (Vec::with_capacity(2 * N + 2), Vec::with_capacity(N + 1));
    for i in 0..=N {
        let u = (PI * (i as f64 / N as f64 - 0.5)).sin();
        let y = head.top_at(16.0 + u * half);
        let e = edge(u).max(y + 0.3);
        let x = 16.0 + u * (half + 0.5);
        up.push([x, y - grow * k]);
        low.push([x, lerp(y, e, k.min(1.0))]);
    }
    up.extend(low.into_iter().rev());
    up
}

fn boxed(x0: f64, y0: f64, x1: f64, y1: f64) -> [P; 8] {
    [
        [x0, y0],
        [x0, y0],
        [x1, y0],
        [x1, y0],
        [x1, y1],
        [x1, y1],
        [x0, y1],
        [x0, y1],
    ]
}

const CAT: [P; 8] = [
    [-4.4, 3.6],
    [-4.3, 0.0],
    [-2.6, -4.6],
    [-1.5, -6.9],
    [-1.5, -6.9],
    [0.6, -5.2],
    [3.6, -1.4],
    [4.6, 3.6],
];
const CAT_IN: [P; 7] = [
    [-2.4, 2.4],
    [-2.4, -0.4],
    [-1.4, -4.2],
    [-1.4, -4.2],
    [0.6, -2.4],
    [2.3, 0.4],
    [2.4, 2.4],
];
const RABBIT: [P; 8] = [
    [-2.1, 2.6],
    [-2.6, -1.6],
    [-2.7, -5.4],
    [-1.3, -8.1],
    [1.3, -8.1],
    [2.7, -5.4],
    [2.6, -1.6],
    [2.1, 2.6],
];
const RABBIT_IN: [P; 8] = [
    [-0.9, 0.6],
    [-1.2, -2.0],
    [-1.2, -5.0],
    [-0.5, -6.6],
    [0.5, -6.6],
    [1.2, -5.0],
    [1.2, -2.0],
    [0.9, 0.6],
];
const FLOPPY: [P; 10] = [
    [-1.6, -1.6],
    [1.6, -2.4],
    [4.6, -0.4],
    [6.0, 4.0],
    [5.9, 8.6],
    [4.0, 10.8],
    [2.0, 9.8],
    [1.2, 6.0],
    [0.2, 2.2],
    [-1.6, 0.6],
];
const STEM: [P; 6] = [
    [-0.62, 2.0],
    [-0.62, -1.0],
    [-0.55, -4.4],
    [0.55, -4.4],
    [0.62, -1.0],
    [0.62, 2.0],
];
const LEAF: [P; 6] = [
    [0.0, 0.0],
    [1.2, -2.6],
    [4.6, -3.6],
    [7.4, -2.4],
    [6.0, 0.3],
    [2.6, 1.0],
];
const MOHAWK: [P; 11] = [
    [-6.6, 2.6],
    [-7.0, -2.6],
    [-7.0, -2.6],
    [-3.6, -2.2],
    [-2.2, -6.8],
    [-2.2, -6.8],
    [1.2, -3.0],
    [4.6, -6.2],
    [4.6, -6.2],
    [5.0, -1.4],
    [6.0, 2.6],
];
const LOBE: [P; 8] = [
    [0.0, -0.7],
    [1.7, -1.35],
    [3.7, -0.7],
    [5.4, -0.9],
    [5.4, -0.9],
    [4.4, 1.0],
    [2.2, 1.35],
    [0.0, 0.55],
];

fn fill(points: Vec<P>, rgb: Rgb) -> Fill {
    Fill {
        points,
        rgb,
        alpha: 1.0,
    }
}

/// What is on the head, behind it and over it.
#[derive(Debug, Default)]
pub(crate) struct OnHead {
    pub back: Vec<Fill>,
    pub front: Vec<Fill>,
}

/// The head a thing is put on: `y0` the y of its top, `room` what it has down to the eyes (`eyes`).
struct On<'a> {
    head: &'a Shape,
    how: How,
    eyes: f64,
    y0: f64,
    room: f64,
}

impl On<'_> {
    /// The y a share `f` of the way from the top of the head to the eyes, thrown up with the hat.
    fn y(&self, f: f64) -> f64 {
        self.y0 + f * self.room - self.how.lift * 0.4
    }

    /// The head's half width there.
    fn half(&self, f: f64) -> f64 {
        self.head.half_at(self.y0 + f * self.room)
    }

    /// A hat sways less than an ear.
    fn sway(&self) -> f64 {
        self.how.lean * 0.3
    }

    fn put(&self, points: &[P], at: P, deg: f64, rgb: Rgb) -> Fill {
        fill(place(points, at, deg, self.how.k, self.how.k), rgb)
    }

    /// A part of a hat that sits at `f`: its points are given from there.
    fn hat(&self, f: f64, points: &[P], rgb: Rgb) -> Fill {
        self.put(points, [16.0, self.y(f)], self.sway(), rgb)
    }

    /// A part that hugs the head down to `f`.
    fn hug(&self, f: f64, grow: f64, rgb: Rgb, edge: impl Fn(f64) -> f64) -> Fill {
        self.close(self.half(f) - 0.2, grow, rgb, edge)
    }

    fn close(&self, half: f64, grow: f64, rgb: Rgb, edge: impl Fn(f64) -> f64) -> Fill {
        Fill {
            points: crown(self.head, half, self.how.k, grow, edge),
            rgb,
            alpha: clamp01(self.how.k * 2.0),
        }
    }

    fn disc(&self, x: f64, y: f64, r: f64, rgb: Rgb) -> Fill {
        self.put(&ellipse(r, r), [x, y], 0.0, rgb)
    }
}

const SIDES: [f64; 2] = [-1.0, 1.0];

/// The shapes of what is on `head`, in its colour `c`, the eyes at the height `eyes`.
pub(crate) fn on_head(top: Top, head: &Shape, c: Rgb, eyes: f64, how: How) -> OnHead {
    if top == Top::None {
        return OnHead::default();
    }
    let y0 = head.top_at(16.0);
    let on = On {
        head,
        how,
        eyes,
        y0,
        room: eyes - y0,
    };
    let mut worn = OnHead::default();
    if top.is_sailors() {
        sailor::hat(top, &on, c, &mut worn);
    } else if top.is_hat() {
        hat(top, &on, c, &mut worn);
    } else {
        own(top, &on, c, &mut worn);
    }
    worn
}

/// Ears, plants and hair.
fn own(top: Top, on: &On, c: Rgb, worn: &mut OnHead) {
    let How {
        lean,
        lift,
        perk,
        k,
        ..
    } = on.how;
    let (y0, room) = (on.y0, on.room);
    let top_at = |x: f64| on.head.top_at(x);
    let (back, front) = (&mut worn.back, &mut worn.front);
    let hair = shade(c, 0.55);
    let stretch = k * (1.0 + 0.1 * perk + lift * 0.1);
    match top {
        Top::Cat => {
            for s in SIDES {
                let x = 16.0 + s * 7.8;
                let at = [x, top_at(x) + 0.8];
                let deg = s * (9.0 - 12.0 * perk) + lean * 0.7;
                back.push(fill(place(&flip(&CAT, -s), at, deg, k, stretch), c));
                let inner = place(&flip(&CAT_IN, -s), at, deg, k, stretch);
                back.push(fill(inner, dark(c)));
            }
        }
        Top::Bear => {
            for s in SIDES {
                let x = 16.0 + s * 9.2 + lean * 0.05;
                let y = top_at(16.0 + s * 8.6) - 0.6 - 0.7 * perk - lift * 0.5;
                back.push(on.disc(x, y, 4.3, c));
                back.push(on.disc(x, y + 0.3, 2.3, dark(c)));
            }
        }
        Top::Rabbit => {
            for s in SIDES {
                let x = 16.0 + s * 4.8;
                let at = [x, top_at(x) + 0.6];
                // Down, they fold outwards, one more than the other.
                let folds = (-perk).max(0.0) * if s > 0.0 { 46.0 } else { 26.0 };
                let deg = s * (7.0 - 3.0 * perk + folds) + lean * 1.1;
                back.push(fill(place(&RABBIT, at, deg, k, stretch), c));
                back.push(fill(place(&RABBIT_IN, at, deg, k, stretch), dark(c)));
            }
        }
        Top::Floppy => {
            for s in SIDES {
                let at = [16.0 + s * 10.0, top_at(16.0 + s * 9.4) + 0.8];
                let deg = -s * (4.0 + 9.0 * perk + lift * 12.0) + lean * 1.2;
                front.push(on.put(&flip(&FLOPPY, s), at, deg, dark(c)));
            }
        }
        Top::Antenna => {
            let deg = lean + (-perk).max(0.0) * 26.0;
            let tall = k * (1.0 + 0.08 * perk + lift * 0.12);
            let foot = [16.0, y0 + 0.4];
            let ball = place(&[[0.0, -5.1]], foot, deg, 1.0, tall)[0];
            back.push(fill(place(&STEM, foot, deg, k, tall), c));
            back.push(on.disc(ball[0], ball[1], 2.5, tint(c, 0.28)));
        }
        Top::Sprout => {
            let (tall, green) = (k * (1.0 + lift * 0.12), leaf(c));
            let foot = [16.0, y0 + 0.4];
            let tip = place(&[[0.0, -2.6]], foot, lean, 1.0, tall)[0];
            back.push(fill(place(&STEM, foot, lean, k, tall * 0.7), green));
            let deg = lean + lean * 0.5;
            back.push(on.put(&LEAF, tip, deg - 12.0 * perk, green));
            let other = LEAF.map(|[u, v]| [-u * 0.72, v * 0.8]);
            let under = mix(green, [17.0, 60.0, 24.0], 0.22);
            back.push(on.put(&other, tip, deg + 12.0 * perk, under));
        }
        Top::Leaves => {
            // Two rows of leaves, each row one outline.
            let green = leaf(c);
            let half = on.head.half_at(y0 + room * 0.34) - 0.6;
            let mut row = |n: usize, h: f64, rgb: Rgb| {
                let (mut tips, mut low) = (Vec::new(), Vec::new());
                for i in 0..n {
                    let u = (i as f64 - (n as f64 - 1.0) / 2.0) * 2.0 / 3.1;
                    let way = if u == 0.0 { 0.0 } else { u.signum() };
                    let a = u * 0.85 + (lean * 0.8 + 6.0 * perk * way).to_radians();
                    let x = 16.0 + u * half;
                    let (y, (s, c)) = (top_at(x) + 1.2, a.sin_cos());
                    let q = |p: f64, v: f64| [x + (p * c - v * s) * k, y + (p * s + v * c) * k];
                    let tip = q(0.0, -h * stretch);
                    tips.extend([q(-2.1, -0.6), q(-1.5, -2.8), tip, tip]);
                    tips.extend([q(1.5, -2.8), q(2.1, -0.6)]);
                    low.push(q(0.0, 0.9));
                }
                tips.extend(low.into_iter().rev());
                front.push(fill(tips, rgb));
            };
            row(4, 5.4, mix(green, [17.0, 60.0, 24.0], 0.3));
            row(3, 5.2, green);
        }
        Top::Flower => {
            let x = 16.0 + 7.4;
            let (y, rgb) = (top_at(x) + 0.6 - lift * 0.4, petal(c));
            let petals = (0..40).map(|i| {
                let i = f64::from(i);
                let a = i / 40.0 * 2.0 * PI + (lean * 2.5 - 90.0).to_radians();
                let r = (2.5 + 2.6 * (PI * i / 8.0).cos().abs().powf(0.45)) * k;
                [x + r * a.cos(), y + r * a.sin()]
            });
            front.push(fill(petals.collect(), rgb));
            front.push(on.disc(x, y, 1.7, mix(rgb, [214.0, 120.0, 20.0], 0.75)));
        }
        Top::Fringe => {
            let lock = [
                [-2.0, 2.0],
                [-1.4, -1.6],
                [1.6, -3.0],
                [1.6, -3.0],
                [1.6, 2.0],
            ];
            back.push(on.put(&lock, [13.0, y0 + 0.2], lean, hair));
            let half = on.head.half_at(y0 + room * 0.42) - 0.3;
            front.push(on.close(half, 0.9, hair, |u| {
                y0 + room * (0.1 + 0.42 * (u + 0.42).abs().powf(0.75)) + lean * 0.05 * u
            }));
        }
        Top::Mohawk => {
            let at = [16.0, y0.min(top_at(11.0)) + 0.9];
            let spikes = place(&MOHAWK, at, lean * 0.8, k * 1.1, stretch * 1.2);
            back.push(fill(spikes, hair));
        }
        Top::Bun => {
            back.push(on.disc(16.0 + lean * 0.12, y0 - 2.7 - lift * 0.6, 3.9, hair));
            let half = on.head.half_at(y0 + room * 0.45) - 0.3;
            front.push(on.close(half, 0.9, hair, |u| {
                y0 + room * (0.13 + 0.34 * u.abs().powf(1.2))
            }));
            let band = [[-2.6, 0.7], [-2.4, -0.7], [2.4, -0.7], [2.6, 0.7]];
            let at = [16.0 + lean * 0.05, y0 - 0.2];
            front.push(on.put(&band, at, lean * 0.3, light(c)));
        }
        Top::Beanie => {
            let brim = y0 + 0.27 * room - lift * 0.4;
            let w = on.head.half_at(brim);
            let [bx, by] = place(&[[0.0, -1.2]], [16.0, y0 - 2.8], lean, 1.0, 1.0)[0];
            let at = [bx + lean * 0.08, by - lift * 0.5];
            back.push(on.put(&ellipse(2.3, 2.2), at, 0.0, light(c)));
            // The crown is the head's own outline, a little larger, everything under the brim
            // brought up to it: as a lid cuts an eye.
            let crown = on.head.points.iter().map(|&[x, y]| {
                let swell = (1.0 - ((x - 16.0) / w).powi(2)).max(0.0);
                let up = y0 + (y - y0) * 1.02 - k * (0.8 + 2.4 * swell);
                let x = 16.0 + (x - 16.0) * 1.05;
                match up > brim {
                    true => [held(x, 16.0 - w, 16.0 + w), brim],
                    false => [x, up],
                }
            });
            front.push(Fill {
                points: crown.collect(),
                rgb: dark(c),
                alpha: clamp01(k * 2.0),
            });
            let fold = [
                [-w - 0.9, 0.0],
                [-w - 0.3, -1.4],
                [-w * 0.5, -1.5],
                [w * 0.5, -1.5],
                [w + 0.3, -1.4],
                [w + 0.9, 0.0],
                [w + 0.3, 1.4],
                [w * 0.5, 1.5],
                [-w * 0.5, 1.5],
                [-w - 0.3, 1.4],
            ];
            front.push(on.put(&fold, [16.0, brim], 0.0, light(c)));
        }
        Top::Mushroom => {
            let brim = y0 + 0.36 * room - lift * 0.5;
            let (w, h) = (on.head.half_at(brim) + 2.4, brim - y0 + 3.4);
            let (at, deg) = ([16.0, brim], lean * 0.3);
            let cap = [
                [-w, 0.2],
                [-w * 0.97, -h * 0.42],
                [-w * 0.66, -h * 0.92],
                [0.0, -h * 1.16],
                [w * 0.66, -h * 0.92],
                [w * 0.97, -h * 0.42],
                [w, 0.2],
                [w * 0.8, 1.4],
                [0.0, 0.7],
                [-w * 0.8, 1.4],
            ];
            front.push(on.put(&cap, at, deg, dark(c)));
            for [u, v, r] in [[-0.55, 0.42, 1.75], [0.06, 0.66, 2.1], [0.62, 0.36, 1.45]] {
                let spot = place(&ellipse(r, r * 0.9), [u * w, -v * h], 0.0, 1.0, 1.0);
                front.push(on.put(&spot, at, deg, light(c)));
            }
        }
        _ => {}
    }
}

/// A rounded crown `w` wide on each side and `h` high, `flat` across.
fn dome(w: f64, h: f64, flat: f64) -> [P; 7] {
    [
        [-w, 0.2],
        [-w * 0.98, -h * 0.5],
        [-w * flat, -h * 0.96],
        [0.0, -h * 1.1],
        [w * flat, -h * 0.96],
        [w * 0.98, -h * 0.5],
        [w, 0.2],
    ]
}

/// A brim seen from the front.
fn brim(w: f64, up: f64, down: f64) -> [P; 8] {
    [
        [-w, 0.0],
        [-w * 0.8, -up],
        [0.0, -up * 1.1],
        [w * 0.8, -up],
        [w, 0.0],
        [w * 0.8, down],
        [0.0, down * 1.1],
        [-w * 0.8, down],
    ]
}

/// A lobed outline: `n` bumps along a half circle, closed flat.
fn puffs(rx: f64, ry: f64, n: usize, deep: f64) -> Vec<P> {
    let mut points: Vec<P> = (0..=n * 4)
        .map(|i| {
            let a = PI * (1.0 + i as f64 / (n * 4) as f64);
            let r = 1.0 - deep * (PI * i as f64 / 4.0).cos().abs().powi(3);
            [rx * r * a.cos(), ry * r * a.sin()]
        })
        .collect();
    points.extend([[rx * 0.8, ry * 0.14], [-rx * 0.8, ry * 0.14]]);
    points
}

/// A hat: one thing that makes one think of someone.
fn hat(top: Top, on: &On, c: Rgb, worn: &mut OnHead) {
    let How {
        lean,
        lift,
        perk,
        k,
        ..
    } = on.how;
    let (y0, room, eyes, sway) = (on.y0, on.room, on.eyes, on.sway());
    let (back, front) = (&mut worn.back, &mut worn.front);
    match top {
        Top::Musician => {
            let band = unlike(c, [[140.0, 147.0, 164.0], [78.0, 86.0, 110.0]]);
            back.push(on.hug(0.75, 2.9, band, |_| y0 + room * 0.8));
            let (rgb, y) = (
                unlike(c, [[255.0, 104.0, 92.0], [84.0, 214.0, 200.0]]),
                eyes + 0.6,
            );
            for s in SIDES {
                let x = 16.0 + s * (on.head.half_at(y) + 0.6);
                front.push(on.put(&ellipse(3.1, 5.4), [x, y], 0.0, rgb));
            }
        }
        Top::Builder => {
            let own = [
                [255.0, 201.0, 48.0],
                [66.0, 122.0, 232.0],
                [255.0, 128.0, 48.0],
            ];
            let rgb = unlike(c, own);
            let (w, h) = (on.half(0.3) + 0.4, room * 0.3 + 3.2);
            front.push(on.hat(0.3, &dome(w, h, 0.68), rgb));
            let ridge = [
                [-2.1, 0.0],
                [-1.9, -h * 1.08],
                [0.0, -h * 1.3],
                [1.9, -h * 1.08],
                [2.1, 0.0],
            ];
            front.push(on.hat(0.3, &ridge, tint(rgb, 0.45)));
            front.push(on.hat(0.3, &brim(w + 1.9, 1.1, 1.3), shade(rgb, 0.2)));
        }
        Top::Cook => {
            // Pale on a light ground: a thin darker rim, the same outline a little larger behind.
            let w = (on.half(0.16) + 0.6).min(10.5);
            let puffed = |g: f64| {
                let points = puffs(w + 1.4 + g, 9.4 + g, 4, 0.2);
                place(&points, [0.0, -1.6], 0.0, 1.0, 1.0)
            };
            back.push(on.hat(0.1, &puffed(0.75), RIM));
            back.push(on.hat(0.1, &puffed(-0.15), PALE));
            let band = [
                [-w, 0.6],
                [-w, 0.6],
                [-w * 0.96, -4.0],
                [-w * 0.96, -4.0],
                [w * 0.96, -4.0],
                [w * 0.96, -4.0],
                [w, 0.6],
                [w, 0.6],
                [0.0, 1.2],
            ];
            front.push(on.hat(0.22, &band, [172.0, 181.0, 202.0]));
        }
        Top::Painter => {
            let rgb = unlike(c, [[206.0, 58.0, 72.0], [58.0, 84.0, 168.0]]);
            let w = on.half(0.22);
            let stem = [[-0.7, 1.0], [-0.5, -1.8], [0.9, -2.0], [0.8, 1.0]];
            back.push(on.put(&stem, [14.0, y0 - 3.2], sway - 12.0, shade(rgb, 0.3)));
            let beret = [
                [-w - 2.6, 0.4],
                [-w - 1.6, -3.6],
                [-w * 0.4, -6.2],
                [w * 0.5, -5.2],
                [w + 0.4, -1.6],
                [w + 0.2, 1.0],
                [0.0, 1.4],
                [-w * 0.8, 2.0],
            ];
            front.push(on.put(&beret, [16.0, on.y(0.18)], sway - 5.0, rgb));
        }
        Top::Gardener => {
            let rgb = unlike(c, [STRAW, [250.0, 236.0, 190.0], [168.0, 122.0, 70.0]]);
            let w = on.half(0.24);
            front.push(on.hat(0.24, &dome(w * 0.8, room * 0.24 + 4.2, 0.74), rgb));
            let ribbon = [
                [-w * 0.82, 0.0],
                [-w * 0.8, -2.4],
                [0.0, -2.7],
                [w * 0.8, -2.4],
                [w * 0.82, 0.0],
            ];
            front.push(on.hat(0.24, &ribbon, [88.0, 156.0, 84.0]));
            front.push(on.hat(0.26, &brim(w + 4.4, 1.3, 1.5), shade(rgb, 0.14)));
        }
        Top::Scientist => {
            let (x, y) = (on.half(0.42), on.y(0.42));
            let tuft = [
                [-1.6, 4.0],
                [1.6, 4.6],
                [2.4, 2.4],
                [5.0, 2.2],
                [3.9, -0.2],
                [6.0, -2.2],
                [3.2, -3.0],
                [3.8, -6.0],
                [0.6, -4.8],
                [-2.0, -5.6],
            ];
            for s in SIDES {
                let grey = [196.0, 203.0, 220.0];
                back.push(on.put(&flip(&tuft, s), [16.0 + s * x, y], lean * 0.8, grey));
            }
            front.push(on.hug(0.36, -room * 0.1, NIGHT, |_| y0 + room * 0.34));
            let goggles = [
                [-6.4, 0.0],
                [-5.6, -2.6],
                [-3.2, -3.4],
                [-0.8, -2.4],
                [0.0, -1.6],
                [0.8, -2.4],
                [3.2, -3.4],
                [5.6, -2.6],
                [6.4, 0.0],
                [5.4, 2.5],
                [3.2, 3.1],
                [1.0, 2.2],
                [0.0, 1.0],
                [-1.0, 2.2],
                [-3.2, 3.1],
                [-5.4, 2.5],
            ];
            front.push(on.hat(0.14, &goggles, [96.0, 104.0, 124.0]));
            for s in SIDES {
                let lens = place(&ellipse(2.0, 2.0), [s * 3.2, -0.1], 0.0, 1.0, 1.0);
                front.push(on.hat(0.14, &lens, [136.0, 226.0, 250.0]));
            }
        }
        Top::Student => {
            let rgb = unlike(c, [[62.0, 76.0, 140.0], [44.0, 48.0, 62.0]]);
            front.push(on.hug(0.34, 0.9, shade(rgb, 0.3), |u| {
                y0 + room * (0.16 + 0.12 * u * u)
            }));
            let at = [16.0 + sway * 0.2, y0 - 1.5 - lift * 0.4];
            let board = [
                [-13.4, 0.0],
                [-13.4, 0.0],
                [0.0, -4.2],
                [0.0, -4.2],
                [13.4, 0.0],
                [13.4, 0.0],
                [0.0, 4.0],
                [0.0, 4.0],
            ];
            front.push(on.put(&board, at, sway, rgb));
            let tassel = [
                [0.0, -0.6],
                [0.0, -0.6],
                [9.6, 1.5],
                [10.0, 2.0],
                [10.9 + lean * 0.05, 6.0],
                [11.6 + lean * 0.08, 8.8],
                [9.0 + lean * 0.08, 8.8],
                [9.2 + lean * 0.05, 5.6],
                [8.8, 2.5],
                [0.0, 0.5],
            ];
            front.push(on.put(&tassel, at, sway, GOLD));
        }
        Top::Detective => {
            // Seen a little from the side: a peak before and one behind, the flaps tied up in a
            // bow. That is what one knows it by.
            let rgb = unlike(c, [[196.0, 156.0, 108.0], [120.0, 100.0, 84.0]]);
            let (w, h) = (on.half(0.28) + 0.3, room * 0.28 + 3.6);
            front.push(on.hat(0.28, &dome(w, h, 0.62), rgb));
            let stripe = [
                [-w * 0.97, -h * 0.36],
                [0.0, -h * 0.5],
                [w * 0.97, -h * 0.36],
                [w * 0.95, -h * 0.56],
                [0.0, -h * 0.7],
                [-w * 0.95, -h * 0.56],
            ];
            front.push(on.hat(0.28, &stripe, tint(rgb, 0.4)));
            let flaps = [
                [-w * 0.6, 0.0],
                [-w * 0.52, -h * 0.6],
                [-w * 0.2, -h * 1.06],
                [w * 0.2, -h * 1.06],
                [w * 0.52, -h * 0.6],
                [w * 0.6, 0.0],
            ];
            front.push(on.hat(0.28, &flaps, shade(rgb, 0.3)));
            let bow = [
                [-4.4, -h - 3.0],
                [-1.0, -h - 1.2],
                [1.0, -h - 1.2],
                [4.4, -h - 3.0],
                [4.4, -h - 3.0],
                [4.0, -h + 1.2],
                [1.0, -h],
                [-1.0, -h],
                [-4.0, -h + 1.2],
                [-4.4, -h - 3.0],
            ];
            front.push(on.hat(0.28, &bow, shade(rgb, 0.55)));
            let peaks = [
                [-w - 5.0, 1.9],
                [-w - 5.0, 1.9],
                [-w - 1.4, -1.6],
                [0.0, -2.6],
                [w + 1.4, -1.6],
                [w + 5.0, 1.9],
                [w + 5.0, 1.9],
                [w * 0.75, 1.1],
                [0.0, 0.5],
                [-w * 0.75, 1.1],
            ];
            front.push(on.hat(0.28, &peaks, shade(rgb, 0.5)));
        }
        Top::Captain => {
            let (w, h) = (on.half(0.22) + 0.2, room * 0.22 + 4.0);
            let crown = [
                [-w, 0.0],
                [-w - 2.4, -h * 0.55],
                [-w * 0.8, -h * 0.98],
                [0.0, -h * 1.22],
                [w * 0.8, -h * 0.98],
                [w + 2.4, -h * 0.55],
                [w, 0.0],
            ];
            front.push(on.hat(0.2, &crown, [214.0, 220.0, 234.0]));
            let band = [
                [-w, 0.9],
                [-w - 0.7, -2.7],
                [0.0, -3.2],
                [w + 0.7, -2.7],
                [w, 0.9],
            ];
            front.push(on.hat(0.2, &band, [48.0, 66.0, 120.0]));
            let peak = [
                [-w * 0.86, 0.2],
                [0.0, -0.5],
                [w * 0.86, 0.2],
                [w * 0.7, 1.7],
                [0.0, 2.5],
                [-w * 0.7, 1.7],
            ];
            front.push(on.hat(0.2, &peak, NIGHT));
            let badge = place(&ellipse(1.9, 1.9), [0.0, -2.6], 0.0, 1.0, 1.0);
            front.push(on.hat(0.2, &badge, GOLD));
        }
        Top::Pilot => {
            let rgb = unlike(c, [[150.0, 98.0, 62.0], [92.0, 66.0, 56.0]]);
            front.push(on.hug(1.25, 1.1, rgb, |u| {
                y0 + room * (0.2 + 1.12 * u.abs().powi(5))
            }));
            let goggles = [
                [-7.4, 0.0],
                [-6.4, -2.8],
                [-3.6, -3.7],
                [-0.9, -2.6],
                [0.0, -1.7],
                [0.9, -2.6],
                [3.6, -3.7],
                [6.4, -2.8],
                [7.4, 0.0],
                [6.2, 2.7],
                [3.6, 3.4],
                [1.1, 2.4],
                [0.0, 1.1],
                [-1.1, 2.4],
                [-3.6, 3.4],
                [-6.2, 2.7],
            ];
            front.push(on.hat(0.08, &goggles, [240.0, 210.0, 150.0]));
            for s in SIDES {
                let lens = place(&ellipse(2.4, 2.1), [s * 3.6, -0.1], 0.0, 1.0, 1.0);
                front.push(on.hat(0.08, &lens, [70.0, 84.0, 110.0]));
            }
        }
        Top::Astronaut => {
            let cy = (y0 + on.head.base) / 2.0;
            let around = |z: f64| {
                let (zx, zy) = (lerp(1.0, z, k), lerp(1.0, z + 0.02, k));
                let points = on.head.points.iter();
                points
                    .map(|&[x, y]| [16.0 + (x - 16.0) * zx, cy + (y - cy) * zy])
                    .collect()
            };
            back.push(fill(around(1.2), PALE));
            let rgb = unlike(c, [[255.0, 122.0, 66.0], [80.0, 150.0, 250.0]]);
            for s in SIDES {
                let x = 16.0 + s * (on.head.half_at(eyes) * 1.2 + 0.4);
                back.push(on.put(&boxed(-1.6, -3.6, 1.6, 3.6), [x, eyes], 0.0, rgb));
            }
            back.push(fill(around(1.08), [88.0, 98.0, 122.0]));
        }
        Top::Doctor => {
            let band = [92.0, 104.0, 132.0];
            front.push(on.hug(0.36, -room * 0.12, band, |_| y0 + room * 0.33));
            front.push(on.hat(0.13, &ellipse(4.3, 4.3), [150.0, 162.0, 186.0]));
            front.push(on.hat(0.13, &ellipse(3.4, 3.4), [240.0, 244.0, 250.0]));
            front.push(on.hat(0.13, &ellipse(1.15, 1.15), [70.0, 80.0, 104.0]));
        }
        Top::Athlete => {
            let rgb = unlike(c, [[232.0, 66.0, 72.0], [58.0, 110.0, 236.0]]);
            let tail = [
                [-0.4, -1.3],
                [4.4, -1.8],
                [5.6, 0.9],
                [5.6, 0.9],
                [-0.4, 1.3],
            ];
            for (u, d) in [(0.4, 14.0), (0.0, 44.0)] {
                let at = [16.0 + on.half(0.3) - 0.6 + u, on.y(0.28)];
                back.push(on.put(&tail, at, d + lean * 1.1, shade(rgb, 0.22)));
            }
            front.push(on.hug(0.44, -room * 0.12, rgb, |_| y0 + room * 0.43));
            let stripe = [246.0, 247.0, 250.0];
            front.push(on.hug(0.36, -room * 0.215, stripe, |_| y0 + room * 0.32));
        }
        Top::Banker => {
            let rgb = unlike(c, [[78.0, 84.0, 108.0], [48.0, 52.0, 66.0]]);
            let w = on.half(0.24);
            front.push(on.hat(0.24, &dome(w * 0.86, room * 0.24 + 4.8, 0.78), rgb));
            let ribbon = [
                [-w * 0.87, 0.0],
                [-w * 0.87, -2.9],
                [0.0, -3.3],
                [w * 0.87, -2.9],
                [w * 0.87, 0.0],
            ];
            let ribbon_rgb = unlike(c, [[214.0, 74.0, 84.0], GOLD, PALE]);
            front.push(on.hat(0.24, &ribbon, ribbon_rgb));
            let curled = [
                [-w - 2.4, -1.6],
                [-w - 1.6, -2.4],
                [-w * 0.7, -0.9],
                [0.0, -0.7],
                [w * 0.7, -0.9],
                [w + 1.6, -2.4],
                [w + 2.4, -1.6],
                [w * 0.8, 1.2],
                [0.0, 1.6],
                [-w * 0.8, 1.2],
            ];
            front.push(on.hat(0.24, &curled, shade(rgb, 0.3)));
        }
        Top::Shopkeeper => {
            let w = on.half(0.12) * 0.92;
            let paper = |g: f64| {
                [
                    [-w - g, 1.4 + g],
                    [-w - g, 1.4 + g],
                    [-w * 0.72 - g, -5.8 - g],
                    [-w * 0.72 - g, -5.8 - g],
                    [0.0, -7.0 - g],
                    [w * 0.72 + g, -5.8 - g],
                    [w * 0.72 + g, -5.8 - g],
                    [w + g, 1.4 + g],
                    [w + g, 1.4 + g],
                    [0.0, 2.0 + g],
                ]
            };
            let stripe = [
                [-w, 1.4],
                [-w, 1.4],
                [-w * 0.86, -2.1],
                [-w * 0.86, -2.1],
                [0.0, -2.7],
                [w * 0.86, -2.1],
                [w * 0.86, -2.1],
                [w, 1.4],
                [w, 1.4],
                [0.0, 2.0],
            ];
            let stripe_rgb = unlike(c, [[226.0, 68.0, 72.0], [48.0, 120.0, 220.0]]);
            for (points, rgb) in [
                (paper(0.7), RIM),
                (paper(-0.1), [238.0, 240.0, 246.0]),
                (stripe, stripe_rgb),
            ] {
                front.push(on.put(&points, [16.0, on.y(0.1)], sway - 7.0, rgb));
            }
        }
        Top::Reporter => {
            let rgb = unlike(c, [[104.0, 122.0, 158.0], [146.0, 130.0, 112.0]]);
            let (w, h) = (on.half(0.24), room * 0.24 + 4.8);
            let crown = [
                [-w * 0.86, 0.0],
                [-w * 0.8, -h * 0.7],
                [-w * 0.5, -h * 1.12],
                [0.0, -h * 0.86],
                [w * 0.5, -h * 1.12],
                [w * 0.8, -h * 0.7],
                [w * 0.86, 0.0],
            ];
            front.push(on.hat(0.24, &crown, rgb));
            let ribbon = [
                [-w * 0.87, 0.0],
                [-w * 0.85, -2.7],
                [0.0, -3.0],
                [w * 0.85, -2.7],
                [w * 0.87, 0.0],
            ];
            front.push(on.hat(0.24, &ribbon, shade(rgb, 0.62)));
            let card = place(
                &boxed(-2.0, -2.7, 2.0, 2.7),
                [w * 0.5, -3.6],
                14.0,
                1.0,
                1.0,
            );
            front.push(on.hat(0.24, &card, [250.0, 250.0, 252.0]));
            front.push(on.hat(0.26, &brim(w + 3.4, 1.1, 1.4), shade(rgb, 0.22)));
        }
        Top::Knight => {
            const F: f64 = 0.32;
            let plume = [
                [-1.4, 1.6],
                [-2.4, -3.4],
                [0.6, -7.2],
                [6.4, -7.8],
                [11.6, -5.0],
                [14.0, 1.2],
                [14.0, 1.2],
                [10.4, -1.2],
                [6.4, -2.8],
                [3.2, -1.8],
                [1.6, 1.6],
            ];
            let plume_rgb = unlike(c, [[226.0, 62.0, 70.0], [70.0, 130.0, 240.0]]);
            back.push(on.put(&plume, [16.0, y0 - 0.6], lean * 0.9, plume_rgb));
            let rgb = unlike(c, [STEEL, [222.0, 176.0, 88.0]]);
            let edge = |u: f64| y0 + room * (F + 0.12 * u * u);
            front.push(on.hug(0.5, 1.5, rgb, edge));
            front.push(on.hug(0.5, -room * 0.2, shade(rgb, 0.42), edge));
            let up = -room * F - 1.6;
            let ridge = [[-1.2, 0.6], [-1.2, up], [1.2, up], [1.2, 0.6]];
            front.push(on.hat(F, &ridge, tint(rgb, 0.55)));
        }
        Top::Wizard => {
            let rgb = unlike(c, [[98.0, 82.0, 206.0], [44.0, 132.0, 150.0]]);
            let w = on.half(0.2);
            let cone = [
                [-w * 0.84, 0.3],
                [-w * 0.5, -5.0],
                [-1.6, -10.6],
                [3.6 + lean * 0.05, -12.4 - perk * 0.6],
                [5.8 + lean * 0.08, -10.4 - perk],
                [2.8, -9.0],
                [w * 0.52, -4.6],
                [w * 0.84, 0.3],
            ];
            front.push(on.hat(0.2, &cone, rgb));
            let star: Vec<P> = (0..10)
                .flat_map(|i| {
                    let a = PI * f64::from(i) / 5.0 - PI / 2.0;
                    let r = 2.6 * if i % 2 == 0 { 1.0 } else { 0.45 };
                    [[r * a.cos(), r * a.sin()]; 2]
                })
                .collect();
            let star = place(&star, [-0.6, -4.7], -8.0, 1.0, 1.0);
            front.push(on.hat(0.2, &star, GOLD));
            front.push(on.hat(0.22, &brim(w + 3.2, 1.2, 1.5), shade(rgb, 0.32)));
        }
        Top::Jester => {
            let left = unlike(c, [[226.0, 70.0, 92.0], [88.0, 76.0, 190.0]]);
            let right = unlike(c, [[255.0, 202.0, 62.0], [84.0, 206.0, 190.0]]);
            let w = on.half(0.26);
            for (s, rgb) in [(-1.0, left), (1.0, right)] {
                let horn = [
                    [0.0, 0.6],
                    [-0.2, -5.4],
                    [3.4, -8.8],
                    [9.0, -9.2],
                    [13.4 + s * lean * 0.05, -5.6],
                    [14.2 + s * lean * 0.08, -2.4],
                    [11.6, -4.2],
                    [w * 0.82, -3.6],
                    [w, 0.6],
                ];
                front.push(on.hat(0.26, &flip(&horn, s), rgb));
                let at = [s * (14.0 + s * lean * 0.08), -1.7];
                let bell = place(&ellipse(1.7, 1.7), at, 0.0, 1.0, 1.0);
                front.push(on.hat(0.26, &bell, tint(GOLD, 0.35)));
            }
            let band = [
                [-w, 0.8],
                [-w, -1.3],
                [0.0, -1.9],
                [w, -1.3],
                [w, 0.8],
                [0.0, 1.3],
            ];
            front.push(on.hat(0.26, &band, [246.0, 246.0, 250.0]));
        }
        Top::Pirate => {
            let w = on.half(0.22);
            let hat = [
                [-w - 4.4, -4.4],
                [-w - 3.4, -5.4],
                [-w * 0.6, -4.0],
                [-w * 0.34, -7.8],
                [0.0, -9.4],
                [w * 0.34, -7.8],
                [w * 0.6, -4.0],
                [w + 3.4, -5.4],
                [w + 4.4, -4.4],
                [w * 0.9, 0.6],
                [0.0, 1.6],
                [-w * 0.9, 0.6],
            ];
            let trim = unlike(c, [[246.0, 214.0, 130.0], [250.0, 244.0, 226.0]]);
            let edge = hat.map(|[x, y]| [x * 1.05, y * 1.09 + 0.3]);
            front.push(on.hat(0.22, &edge, trim));
            let felt = hat.map(|[x, y]| [x * 0.98, y * 0.94 - 0.5]);
            front.push(on.hat(0.22, &felt, [64.0, 68.0, 88.0]));
            let skull = [
                [-2.6, -3.6],
                [-2.2, -6.0],
                [0.0, -7.0],
                [2.2, -6.0],
                [2.6, -3.6],
                [1.3, -2.7],
                [1.2, -1.2],
                [-1.2, -1.2],
                [-1.3, -2.7],
            ];
            front.push(on.hat(0.22, &skull, [246.0, 246.0, 250.0]));
        }
        Top::Crown => {
            let rgb = unlike(c, [GOLD, [150.0, 162.0, 190.0], [255.0, 240.0, 176.0]]);
            let w = on.half(0.16) * 0.86;
            // A point of the crown is sharp, a dip between two is not.
            let mut crown = Vec::new();
            for (u, v, sharp) in [
                (-1.0, 0.8, true),
                (-1.12, -6.6, true),
                (-0.62, -3.2, false),
                (-0.46, -8.0, true),
                (-0.22, -3.6, false),
                (0.0, -9.0, true),
                (0.22, -3.6, false),
                (0.46, -8.0, true),
                (0.62, -3.2, false),
                (1.12, -6.6, true),
                (1.0, 0.8, true),
                (0.0, 1.6, false),
            ] {
                crown.extend(std::iter::repeat_n([u * w, v], 1 + usize::from(sharp)));
            }
            front.push(on.hat(0.16, &crown, rgb));
            let band = [
                [-w, 0.8],
                [-w * 1.03, -1.6],
                [0.0, -1.0],
                [w * 1.03, -1.6],
                [w, 0.8],
                [0.0, 1.7],
            ];
            front.push(on.hat(0.16, &band, shade(rgb, 0.28)));
            let (ruby, sapphire) = ([226.0, 62.0, 84.0], [70.0, 130.0, 240.0]);
            for (u, rgb) in [(-0.56, ruby), (0.0, sapphire), (0.56, ruby)] {
                let at = [u * w, -2.4 + 0.3 * (1.0 - f64::abs(u))];
                let gem = place(&ellipse(1.15, 1.15), at, 0.0, 1.0, 1.0);
                front.push(on.hat(0.16, &gem, rgb));
            }
        }
        _ => {}
    }
}

/// The shapes of a mark, over the head and under the eyes and what is on the head.
pub(crate) fn marks(mark: Mark, head: &Shape, c: Rgb, spots: &Spots) -> Vec<Fill> {
    let &Spots {
        eyes: [(left, narrow_l), (right, narrow_r)],
        radius,
        mouth_y,
        k,
        little,
        ..
    } = spots;
    if mark.is_sailors() {
        return sailor::marks(mark, head, c, spots);
    }
    let mut out = Vec::new();
    let mut add = |points: Vec<P>, rgb: Rgb| out.push(fill(points, rgb));
    let ink = shade(c, 0.72);
    let (mid, half) = ((left[0] + right[0]) / 2.0, (right[0] - left[0]) / 2.0);
    let sides = [(-1.0, left), (1.0, right)];
    let disc = |r: f64, x: f64, y: f64| place(&ellipse(r, r), [x, y], 0.0, k, k);
    match mark {
        Mark::None | Mark::Brows => {}
        Mark::Patch => {
            let r = (radius + 1.7).min(5.5);
            let at = [right[0] + 0.2, right[1]];
            let patch = place(&ellipse(r, r * 1.12), at, 12.0, k * narrow_r, k);
            add(within(&patch, right, head), light(c));
        }
        Mark::Mask => {
            let band = head.points.iter().map(|&[x, y]| {
                let u = ((x - 16.0).abs() / 13.0).min(1.0);
                let dip = match y > left[1] {
                    true => 0.45 * (1.0 - (u * 2.2).min(1.0)),
                    false => 0.0,
                };
                let top = left[1] - (radius + 1.0) * k * (1.0 - 0.14 * u * u);
                let y = held(y, top, left[1] + (radius + 0.9) * k * (1.0 - dip));
                let w = head.half_at(y) - 0.1;
                [16.0 + held(x - 16.0, -w, w), y]
            });
            add(band.collect(), light(c));
        }
        Mark::Chin => {
            let cut = right[1] + (mouth_y - right[1]) * 0.5 + (1.0 - k) * 8.0;
            let below = |&[x, y]: &P| [x, y.max(cut + 2.6 * ((x - 16.0) / 13.0).powi(2))];
            add(head.points.iter().map(below).collect(), light(c));
        }
        Mark::Half => {
            let cut = mid + (1.0 - k) * 14.0;
            let beside = |&[x, y]: &P| {
                let x = x.max(cut + 0.9 * ((y - head.eyes_y) / 4.0).sin());
                [x.min(16.0 + head.half_at(y)), y]
            };
            add(head.points.iter().map(beside).collect(), light(c));
        }
        Mark::Muzzle => {
            let y = mouth_y - 0.4;
            let oval = place(&ellipse(6.0, 3.7), [mid, y], 0.0, k, k);
            add(within(&oval, [mid, y - 1.0], head), light(c));
            let nose = [
                [-1.9, -0.9],
                [0.0, -1.25],
                [1.9, -0.9],
                [1.2, 0.5],
                [0.0, 1.2],
                [-1.2, 0.5],
            ];
            let z = k * if little { 1.2 } else { 1.0 };
            add(place(&nose, [mid, mouth_y - 3.0], 0.0, z, z), ink);
        }
        Mark::Cheeks => {
            for (s, eye) in sides {
                let (x, y) = (eye[0] + s * 1.9, lerp(eye[1], mouth_y, 0.84));
                let cheek = place(&ellipse(2.7, 1.7), [x, y], 0.0, k, k);
                out.push(Fill {
                    points: within(&cheek, [x - s * 1.5, y], head),
                    rgb: blush(c),
                    alpha: 0.95,
                });
            }
        }
        Mark::Paint => {
            let (x, y) = (left[0] - 1.4, lerp(left[1], mouth_y, 0.86));
            let dab = [
                [-2.3, 0.2],
                [-0.8, -1.4],
                [1.6, -1.0],
                [2.4, 0.6],
                [0.4, 1.3],
                [-1.4, 1.5],
            ];
            let dab = place(&dab, [x, y], -14.0, k, k);
            let rgb = unlike(c, [[255.0, 214.0, 74.0], [90.0, 200.0, 250.0]]);
            add(within(&dab, [x + 1.0, y], head), rgb);
        }
        Mark::Freckles => {
            let r = if little { 1.3 } else { 1.05 };
            for (s, eye) in sides {
                let (x, y) = (eye[0] + s * 1.3, lerp(eye[1], mouth_y, 0.88));
                add(disc(r, x - 1.7, y + 0.5), ink);
                add(disc(r, x + 1.6, y - 0.5), ink);
            }
        }
        Mark::Stripes => {
            let (y, w) = (head.top_at(mid), if little { 2.0 } else { 1.75 });
            let mut one = |at: P, l: f64, deg: f64| {
                let stripe = [
                    [-w, -0.2],
                    [w, -0.2],
                    [w * 0.75, l * 0.55],
                    [0.0, l],
                    [0.0, l],
                    [-w * 0.75, l * 0.55],
                ];
                add(place(&stripe, at, deg, k, k), shade(c, 0.6));
            };
            let long = (left[1] - y) * 0.46;
            one([mid, y + 0.2], long, 0.0);
            for s in SIDES {
                let x = mid + s * 5.2;
                one([x, head.top_at(x) + 0.2], long * 0.8, s * 8.0);
                let y = lerp(right[1], mouth_y, 0.7);
                one([16.0 + s * (head.half_at(y) - 0.1), y], 4.4, s * 90.0);
            }
        }
        Mark::Spot => {
            let x = 16.0 - 7.2;
            let y = head.top_at(x) + 3.2;
            let spot = [
                [-5.0, -3.6],
                [1.0, -5.0],
                [5.4, -3.0],
                [5.6, 1.6],
                [1.6, 4.4],
                [-3.4, 4.6],
                [-6.0, 1.0],
            ];
            let spot = place(&spot, [x, y], 0.0, k, k);
            add(within(&spot, [x, y + 0.5], head), dark(c));
        }
        Mark::Moustache => {
            let ky = k * if little { 1.25 } else { 1.1 };
            for s in SIDES {
                let lobe = sailor::moustache(&flip(&LOBE, s), -1.9, spots, k, ky);
                add(lobe, shade(c, 0.62));
            }
        }
        Mark::Whiskers => {
            let w = if little { 0.75 } else { 0.55 };
            for s in SIDES {
                for (v, deg) in [(0.0, 8.0), (2.7, -8.0)] {
                    let y = mouth_y - 1.9 + v;
                    let hair = [[0.0, -w], [6.4, -w * 0.6], [6.4, w * 0.6], [0.0, w]];
                    let at = [16.0 + s * (head.half_at(y) - 4.1), y];
                    add(place(&flip(&hair, s), at, -deg * s, k, k), ink);
                }
            }
        }
        Mark::RoundGlasses => {
            let r = (radius + 1.9).min(5.9).min(half - 0.1);
            let t = if little { 1.35 } else { 1.05 };
            let wire = tint(c, 0.8);
            let g = (half - r + t).max(0.6);
            let bridge = [
                [-g, -0.5],
                [0.0, -0.9],
                [g, -0.5],
                [g, 0.5],
                [0.0, 0.1],
                [-g, 0.5],
            ];
            add(place(&bridge, [mid, left[1] - 0.6], 0.0, k, k), wire);
            for (eye, narrow) in [(left, narrow_l), (right, narrow_r)] {
                let round = place(&ellipse(r, r), eye, 0.0, k * narrow, k);
                let [rim, glass] = framed(within(&round, eye, head), t);
                add(rim, wire);
                add(glass, tint(c, 0.18));
            }
        }
        Mark::SquareGlasses => {
            // Heavy: one dark bar from temple to temple, two dark frames under it.
            let r = (radius + 1.4).min(5.7).min(half - 0.1);
            let t = if little { 1.25 } else { 1.1 };
            let frame = [
                [-r, -r * 0.9],
                [-r, -r * 0.9],
                [r, -r * 0.9],
                [r, -r * 0.9],
                [r * 0.9, r * 0.84],
                [r * 0.9, r * 0.84],
                [-r * 0.9, r * 0.84],
                [-r * 0.9, r * 0.84],
            ];
            for (eye, narrow) in [(left, narrow_l), (right, narrow_r)] {
                let square = place(&frame, eye, 0.0, k * narrow, k);
                let [rim, glass] = framed(within(&square, eye, head), t);
                add(rim, ink);
                add(glass, tint(c, 0.5));
            }
            let y = left[1] - r * 0.9;
            let b = 16.0 + head.half_at(y + 0.8) - 0.6;
            let a = 32.0 - b;
            let bar = [
                [a, y - 0.3],
                [a, y - 0.3],
                [mid, y - 0.9],
                [b, y - 0.3],
                [b, y - 0.3],
                [b, y + 2.0],
                [b, y + 2.0],
                [mid, y + 1.7],
                [a, y + 2.0],
                [a, y + 2.0],
            ];
            add(bar.map(|[x, y]| [lerp(mid, x, k), y]).to_vec(), ink);
        }
        // A sailor's, drawn above.
        _ => {}
    }
    out
}

/// A rim `w` wide and the glass in it: two filled outlines, no stroke.
fn framed(rim: Vec<P>, w: f64) -> [Vec<P>; 2] {
    let [x0, y0, x1, y1] = bounds(&rim);
    let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    let zoom = |side: f64| (1.0 - 2.0 * w / side.max(0.1)).max(0.0);
    let (zx, zy) = (zoom(x1 - x0), zoom(y1 - y0));
    let glass = rim.iter();
    let glass = glass
        .map(|&[x, y]| [lerp(cx, x, zx), lerp(cy, y, zy)])
        .collect();
    [rim, glass]
}

/// The box around an outline: left, top, right, bottom.
pub(crate) fn bounds(points: &[P]) -> [f64; 4] {
    points
        .iter()
        .fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, p| {
            [
                b[0].min(p[0]),
                b[1].min(p[1]),
                b[2].max(p[0]),
                b[3].max(p[1]),
            ]
        })
}

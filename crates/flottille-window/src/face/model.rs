//! The face's numbers, as `docs/research/face.html` gives them ("The model"): the outlines of
//! the eyes and of the heads, the expressions, the timing, the glint and the tuning of each size.
//! Everything is in a square of 32 units, y down. Only what Flottille draws is carried: round eyes,
//! a mouth as an option (the prototype v8's), a flat face, and the wave loading.

use std::f64::consts::{PI, TAU};

/// A point of an outline, in units of the 32-unit square.
pub(crate) type P = [f64; 2];

// ── Easing ─────────────────────────────────────────────────────────────────────────────────────

pub(crate) fn clamp01(v: f64) -> f64 {
    v.clamp(0.0, 1.0)
}

pub(crate) fn lerp(a: f64, b: f64, k: f64) -> f64 {
    a + (b - a) * k
}

pub(crate) fn smooth(k: f64) -> f64 {
    let q = clamp01(k);
    q * q * (3.0 - 2.0 * q)
}

pub(crate) fn in_cubic(k: f64) -> f64 {
    clamp01(k).powi(3)
}

pub(crate) fn out_cubic(k: f64) -> f64 {
    1.0 - (1.0 - clamp01(k)).powi(3)
}

/// Overshoot only: arrives past the target and settles back.
pub(crate) fn out_back(k: f64, s: f64) -> f64 {
    let q = clamp01(k) - 1.0;
    1.0 + (s + 1.0) * q.powi(3) + s * q * q
}

/// Anticipation and overshoot: pulls back a little, goes, passes the target, settles.
pub(crate) fn in_out_back(k: f64, c: f64) -> f64 {
    let q = clamp01(k);
    let c2 = c * 1.525;
    if q < 0.5 {
        (2.0 * q).powi(2) * ((c2 + 1.0) * 2.0 * q - c2) / 2.0
    } else {
        ((2.0 * q - 2.0).powi(2) * ((c2 + 1.0) * (2.0 * q - 2.0) + c2) + 2.0) / 2.0
    }
}

/// sin²(πq) on 0 < q < 1, else 0.
pub(crate) fn bump(q: f64) -> f64 {
    if q <= 0.0 || q >= 1.0 {
        0.0
    } else {
        (PI * q).sin().powi(2)
    }
}

// ── Chance and noise ───────────────────────────────────────────────────────────────────────────

/// A seeded generator: the same seed, the same story (xorshift, as the prototype's).
#[derive(Clone, Debug)]
pub(crate) struct Rng(u32);

impl Rng {
    pub(crate) fn new(seed: u32) -> Self {
        let s = (seed ^ 0x5bd1_e995).wrapping_mul(0x27d4_eb2d) ^ (seed >> 13);
        Self(if s == 0 { 1 } else { s })
    }

    /// A number in [0, 1).
    pub(crate) fn next(&mut self) -> f64 {
        let mut s = self.0;
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        self.0 = s;
        f64::from(s) / 4_294_967_296.0
    }

    /// A number between the two bounds.
    pub(crate) fn within(&mut self, [a, b]: [f64; 2]) -> f64 {
        a + self.next() * (b - a)
    }
}

fn hash(i: i64, seed: u32) -> f64 {
    let mut h = ((i as i32 as u32) ^ seed.wrapping_mul(0x9e37_79b1)).wrapping_mul(0x27d4_eb2d);
    h ^= h >> 15;
    h = h.wrapping_mul(0x85eb_ca6b);
    h ^= h >> 13;
    f64::from(h) / 4_294_967_296.0 * 2.0 - 1.0
}

fn noise(x: f64, seed: u32) -> f64 {
    let i = x.floor();
    let f = x - i;
    let i = i as i64;
    lerp(hash(i, seed), hash(i + 1, seed), f * f * (3.0 - 2.0 * f))
}

/// Smooth value noise in [-1, 1], two octaves: drifts without ever repeating a visible loop.
pub(crate) fn fbm(x: f64, seed: u32) -> f64 {
    0.65 * noise(x, seed) + 0.35 * noise(x * 2.3 + 17.1, seed.wrapping_add(101))
}

// ── Timing (seconds) ───────────────────────────────────────────────────────────────────────────

pub(crate) mod timing {
    /// How long a change takes, by where it goes.
    pub(crate) const CHANGE: f64 = 0.5;
    pub(crate) const TO_ASLEEP: f64 = 1.6;
    pub(crate) const TO_OFFLINE: f64 = 1.3;
    pub(crate) const FROM_SLEEP: f64 = 0.9;
    pub(crate) const TO_ERROR: f64 = 0.42;
    pub(crate) const TO_LOADING: f64 = 0.45;
    /// The head and the gaze move on inOutBack(c); the eye outlines on outBack(s).
    pub(crate) const POSE_C: f64 = 1.0;
    pub(crate) const SHAPE_S: f64 = 1.3;

    pub(crate) const BLINK_CLOSE: f64 = 0.07;
    pub(crate) const BLINK_HOLD: f64 = 0.03;
    pub(crate) const BLINK_OPEN: f64 = 0.16;
    pub(crate) const BLINK_DOUBLE_GAP: f64 = 0.12;
    pub(crate) const BLINK_ON_SACCADE: f64 = 0.35;
    pub(crate) const BLINK_INTERVAL_BIAS: f64 = 1.5;

    pub(crate) const SACCADE: f64 = 0.09;
    pub(crate) const SACCADE_S: f64 = 1.0;
    pub(crate) const HEAD_FOLLOW_DELAY: f64 = 0.08;
    pub(crate) const HEAD_FOLLOW: f64 = 0.7;

    pub(crate) const HOP_ANTICIPATE: f64 = 0.12;
    pub(crate) const HOP_RISE: f64 = 0.22;
    pub(crate) const HOP_FALL: f64 = 0.2;
    pub(crate) const HOP_LAND: f64 = 0.12;
    pub(crate) const HOP_SETTLE: f64 = 0.29;
    pub(crate) const HOP_HEIGHT: f64 = 3.2;

    pub(crate) const SHAKE: f64 = 0.65;
    pub(crate) const SHAKE_HZ: f64 = 3.2;
    pub(crate) const SHAKE_X: f64 = 1.6;
    pub(crate) const SHAKE_ROLL: f64 = 5.0;
    pub(crate) const SHAKE_EASE_IN: f64 = 0.08;

    pub(crate) const ALERT: f64 = 0.6;

    pub(crate) const FUME_TREMBLE_FROM: f64 = 0.33;
    pub(crate) const FUME_TREMBLE_TO: f64 = 0.72;
    pub(crate) const FUME_TREMBLE_IN: f64 = 0.12;
    pub(crate) const FUME_TREMBLE_OUT: f64 = 0.08;
    pub(crate) const FUME_YAW_HZ: f64 = 14.0;
    pub(crate) const FUME_ROLL_HZ: f64 = 10.0;
    pub(crate) const FUME_YAW: f64 = 0.05;
    pub(crate) const FUME_ROLL: f64 = 1.6;
    pub(crate) const FUME_POP_RISE: f64 = 0.07;
    pub(crate) const FUME_POP_FALL: f64 = 0.17;
    pub(crate) const FUME_POP: f64 = 0.06;
    pub(crate) const FUME_EVERY: [f64; 2] = [2.6, 5.0];

    /// A still face's glance, Flottille's and not the prototype's (which gives a still face no
    /// life): every 3 to 8 s, the eyes to a point of this area around their resting gaze, the
    /// head following as an alive face's does, and tilting a little towards it, in degrees per
    /// unit of gaze, to be seen at 22 px.
    pub(crate) const STILL_GLANCE_EVERY: [f64; 2] = [3.0, 8.0];
    pub(crate) const STILL_GLANCE_AREA: [[f64; 2]; 2] = [[-0.45, 0.45], [-0.3, 0.25]];
    pub(crate) const STILL_GLANCE_ROLL: f64 = 5.0;

    /// A still face's breath, Flottille's too: asleep, one slow breath (in and out over
    /// `BREATH_PERIOD`, as deep as an alive face's) every 7 to 13 s, so that even it is not
    /// frozen; nothing moves between two.
    pub(crate) const STILL_BREATH_EVERY: [f64; 2] = [7.0, 13.0];

    pub(crate) const WAKE: f64 = 0.6;
    pub(crate) const BREATH_PERIOD: f64 = 4.3;
    pub(crate) const BREATH_DRIFT: f64 = 1.4;

    pub(crate) const WAVE_PERIOD: f64 = 1.2;
    pub(crate) const WAVE_AMPLITUDE: f64 = 1.1;
    pub(crate) const WAVE_RIGHT_LAG: f64 = 0.15;
    pub(crate) const SHIMMER: f64 = 1.6;
    pub(crate) const SHIMMER_ALPHA: f64 = 0.32;
    pub(crate) const SHIMMER_WIDTH: f64 = 9.0;

    /// The mouth turned on or off: it grows from this share of its size and fades in, over
    /// `VARIANT` on smoothstep, while the eyes rise by `MOUTH_EYES_UP`. A blink pushes it down
    /// and squashes it a little.
    pub(crate) const VARIANT: f64 = 0.4;
    pub(crate) const MOUTH_GROW_FROM: f64 = 0.4;
    pub(crate) const MOUTH_EYES_UP: f64 = 1.0;
    pub(crate) const MOUTH_BLINK_NUDGE: f64 = 0.15;
    pub(crate) const MOUTH_BLINK_SQUASH: f64 = 0.1;
}

// ── Eyes ───────────────────────────────────────────────────────────────────────────────────────

/// Points on the top edge of a feature outline, left to right; the bottom edge has `TOP - 1`.
pub(crate) const TOP: usize = 12;
/// The points of an eye's outline.
pub(crate) const EYE_POINTS: usize = 2 * TOP;

/// The one round eye, and the lids that cut into it. Shapes are drawn as the right eye (x > 0 is
/// outward): `top_slope > 0` drops the outer corner (sad), `< 0` the inner one (angry).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct EyeDef {
    pub rx: f64,
    pub ry: f64,
    pub top: Option<f64>,
    pub top_slope: f64,
    pub bottom: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Eye {
    Round,
    Wide,
    Soft,
    Focus,
    Sad,
    Angry,
    Happy,
    Sleep,
}

const fn lidded(top: Option<f64>, top_slope: f64, bottom: Option<f64>) -> EyeDef {
    EyeDef {
        rx: 3.5,
        ry: 3.6,
        top,
        top_slope,
        bottom,
    }
}

impl Eye {
    pub(crate) const fn def(self) -> EyeDef {
        match self {
            Self::Round => lidded(None, 0.0, None),
            Self::Wide => EyeDef {
                rx: 4.1,
                ry: 4.4,
                top: None,
                top_slope: 0.0,
                bottom: None,
            },
            Self::Soft => lidded(Some(-2.5), 0.0, None),
            Self::Focus => lidded(Some(-1.4), 0.0, None),
            Self::Sad => lidded(Some(-1.0), 0.42, None),
            Self::Angry => lidded(Some(-0.9), -0.42, None),
            Self::Happy => lidded(None, 0.0, Some(0.5)),
            Self::Sleep => lidded(Some(0.7), 0.0, Some(1.5)),
        }
    }

    /// The outline at a size: every lid cut moved towards the centre by `lid` (< 1: deeper).
    pub(crate) fn outline(self, lid: f64) -> [P; EYE_POINTS] {
        let d = self.def();
        let mut points = [[0.0; 2]; EYE_POINTS];
        for (i, point) in points.iter_mut().enumerate() {
            let [x, mut y] = if i <= TOP {
                let s = PI * i as f64 / TOP as f64;
                [-d.rx * s.cos(), -d.ry * s.sin()]
            } else {
                let s = PI * (i - TOP) as f64 / TOP as f64;
                [d.rx * s.cos(), d.ry * s.sin()]
            };
            if let Some(top) = d.top {
                y = y.max(top * lid + d.top_slope * x);
            }
            if let Some(bottom) = d.bottom {
                y = y.min(bottom * lid);
            }
            *point = [x, y];
        }
        points
    }
}

// ── Heads ──────────────────────────────────────────────────────────────────────────────────────

/// The points of a head's outline, clockwise from the top centre.
pub(crate) const HEAD_POINTS: usize = 48;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum HeadKind {
    Superellipse {
        a: f64,
        b_top: f64,
        b_bottom: f64,
        n_top: f64,
        n_bottom: f64,
    },
    Stadium {
        a: f64,
        r: f64,
    },
    Rounded {
        core: &'static [P],
        r: f64,
    },
    Egg {
        a: f64,
        b: f64,
        n: f64,
        taper: f64,
    },
    Bean {
        a: f64,
        b: f64,
        n: f64,
        dent: f64,
        dent_width: f64,
    },
    Eared {
        a: f64,
        b: f64,
        n: f64,
        ear: f64,
        ear_y: f64,
        ear_width: f64,
    },
    Cloud {
        a: f64,
        b: f64,
        n: f64,
        puff: f64,
        puffs: f64,
    },
}

/// A head: its outline about (cx, cy), where its eyes sit (`eyes_y`, `spread` from the middle),
/// where its mouth sits (`mouth_y`) and the base it squashes and tilts about.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct HeadDef {
    pub kind: HeadKind,
    pub cx: f64,
    pub cy: f64,
    pub eyes_y: f64,
    pub spread: f64,
    pub mouth_y: f64,
    pub base: f64,
}

pub(crate) const HEXAGON: [P; 6] = [
    [-6.2, -9.2],
    [6.2, -9.2],
    [11.0, 0.0],
    [6.2, 9.2],
    [-6.2, 9.2],
    [-11.0, 0.0],
];
pub(crate) const TV: [P; 4] = [[-9.2, -8.4], [9.2, -8.4], [10.4, 7.8], [-10.4, 7.8]];

pub(crate) const fn head_def(head: super::Head) -> HeadDef {
    use super::Head;
    let (kind, cx, cy, eyes_y, spread, mouth_y, base) = match head {
        Head::Squircle => (
            HeadKind::Superellipse {
                a: 13.0,
                b_top: 12.3,
                b_bottom: 12.3,
                n_top: 4.0,
                n_bottom: 4.0,
            },
            16.0,
            16.5,
            15.6,
            6.1,
            21.6,
            28.8,
        ),
        Head::Dome => (
            HeadKind::Superellipse {
                a: 14.6,
                b_top: 11.6,
                b_bottom: 7.6,
                n_top: 2.3,
                n_bottom: 4.5,
            },
            16.0,
            18.6,
            17.4,
            6.3,
            22.4,
            26.2,
        ),
        Head::Pill => (
            HeadKind::Stadium { a: 14.6, r: 10.0 },
            16.0,
            16.5,
            16.2,
            6.5,
            21.4,
            26.5,
        ),
        Head::Circle => (
            HeadKind::Superellipse {
                a: 13.4,
                b_top: 13.4,
                b_bottom: 13.4,
                n_top: 2.0,
                n_bottom: 2.0,
            },
            16.0,
            16.4,
            15.4,
            5.8,
            21.6,
            29.8,
        ),
        Head::Hexagon => (
            HeadKind::Rounded {
                core: &HEXAGON,
                r: 3.6,
            },
            16.0,
            16.5,
            16.0,
            6.1,
            21.4,
            29.3,
        ),
        Head::Tv => (
            HeadKind::Rounded { core: &TV, r: 3.8 },
            16.0,
            16.6,
            16.1,
            6.2,
            21.4,
            28.2,
        ),
        Head::Bean => (
            HeadKind::Bean {
                a: 14.2,
                b: 11.4,
                n: 2.6,
                dent: 2.2,
                dent_width: 0.34,
            },
            16.0,
            17.2,
            17.2,
            6.2,
            22.2,
            28.6,
        ),
        Head::Egg => (
            HeadKind::Egg {
                a: 13.0,
                b: 13.8,
                n: 2.2,
                taper: 0.12,
            },
            16.0,
            16.4,
            17.4,
            5.5,
            23.1,
            30.2,
        ),
        Head::Eared => (
            HeadKind::Eared {
                a: 11.8,
                b: 11.8,
                n: 3.2,
                ear: 2.6,
                ear_y: -0.4,
                ear_width: 2.4,
            },
            16.0,
            16.6,
            16.4,
            5.4,
            22.4,
            28.4,
        ),
        Head::Cloud => (
            HeadKind::Cloud {
                a: 13.0,
                b: 12.2,
                n: 3.6,
                puff: 0.028,
                puffs: 12.0,
            },
            16.0,
            16.5,
            16.0,
            5.8,
            21.6,
            28.9,
        ),
    };
    HeadDef {
        kind,
        cx,
        cy,
        eyes_y,
        spread,
        mouth_y,
        base,
    }
}

/// JavaScript's `Math.sign`: 0 stays 0.
fn sign(v: f64) -> f64 {
    if v > 0.0 {
        1.0
    } else if v < 0.0 {
        -1.0
    } else {
        0.0
    }
}

fn spow(v: f64, e: f64) -> f64 {
    sign(v) * v.abs().powf(e)
}

impl HeadDef {
    /// The outline: 48 points clockwise from the top centre, so that any head morphs point by
    /// point into any other.
    pub(crate) fn outline(&self) -> [P; HEAD_POINTS] {
        let (cx, cy) = (self.cx, self.cy);
        let dense = match self.kind {
            HeadKind::Superellipse {
                a,
                b_top,
                b_bottom,
                n_top,
                n_bottom,
            } => {
                let mut points = [[0.0; 2]; HEAD_POINTS];
                for (i, point) in points.iter_mut().enumerate() {
                    let th = -PI / 2.0 + TAU * i as f64 / HEAD_POINTS as f64;
                    let (s, c) = th.sin_cos();
                    let (n, b) = if s < 0.0 {
                        (n_top, b_top)
                    } else {
                        (n_bottom, b_bottom)
                    };
                    *point = [cx + a * spow(c, 2.0 / n), cy + b * spow(s, 2.0 / n)];
                }
                return points;
            }
            HeadKind::Stadium { a, r } => return stadium(a, r, cx, cy),
            HeadKind::Rounded { core, r } => rounded_core(core, r, cx, cy),
            HeadKind::Egg { a, b, n, taper } => curve(cx, cy, |c, s, _| {
                [
                    a * spow(c, 2.0 / n) * (1.0 + taper * s),
                    b * spow(s, 2.0 / n),
                ]
            }),
            HeadKind::Bean {
                a,
                b,
                n,
                dent,
                dent_width,
            } => curve(cx, cy, |c, s, _| {
                let (x, y) = (a * spow(c, 2.0 / n), b * spow(s, 2.0 / n));
                let dip = if s < 0.0 {
                    dent * (-(x / (dent_width * a)).powi(2)).exp() * -s
                } else {
                    0.0
                };
                [x, y + dip]
            }),
            HeadKind::Eared {
                a,
                b,
                n,
                ear,
                ear_y,
                ear_width,
            } => curve(cx, cy, |c, s, _| {
                let (x, y) = (a * spow(c, 2.0 / n), b * spow(s, 2.0 / n));
                let bump =
                    sign(c) * ear * (-((y - ear_y) / ear_width).powi(2)).exp() * c.abs().powi(10);
                [x + bump, y]
            }),
            HeadKind::Cloud {
                a,
                b,
                n,
                puff,
                puffs,
            } => curve(cx, cy, |c, s, t| {
                let k = 1.0 + puff * (puffs * (t + PI / 2.0)).cos();
                [a * spow(c, 2.0 / n) * k, b * spow(s, 2.0 / n) * k]
            }),
        };
        resample(&dense, cx)
    }
}

fn stadium(a: f64, r: f64, cx: f64, cy: f64) -> [P; HEAD_POINTS] {
    let l = a - r;
    let perimeter = 4.0 * l + TAU * r;
    let mut points = [[0.0; 2]; HEAD_POINTS];
    for (i, point) in points.iter_mut().enumerate() {
        // Along the perimeter: the top's right half, the right end, the bottom, the left end,
        // the top's left half.
        let s = i as f64 * perimeter / HEAD_POINTS as f64;
        let ends = [l, l + PI * r, 3.0 * l + PI * r, 3.0 * l + TAU * r];
        let (x, y) = if s < ends[0] {
            (s, -r)
        } else if s < ends[1] {
            let t = -PI / 2.0 + (s - ends[0]) / r;
            (l + r * t.cos(), r * t.sin())
        } else if s < ends[2] {
            (l - (s - ends[1]), r)
        } else if s < ends[3] {
            let t = PI / 2.0 + (s - ends[2]) / r;
            (-l + r * t.cos(), r * t.sin())
        } else {
            (-l + (s - ends[3]), -r)
        };
        *point = [cx + x, cy + y];
    }
    points
}

/// A dense closed outline resampled to 48 points spread evenly by length, clockwise from the top
/// centre.
fn resample(dense: &[P], cx: f64) -> [P; HEAD_POINTS] {
    let top = dense.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min);
    let mut start = 0;
    let mut best = f64::INFINITY;
    for (i, &[x, y]) in dense.iter().enumerate() {
        let score = (x - cx).abs() * 4.0 + y;
        if y < top + 3.0 && score < best {
            best = score;
            start = i;
        }
    }
    let mut ring: Vec<P> = dense[start..]
        .iter()
        .chain(&dense[..start])
        .copied()
        .collect();
    if ring[1][0] < ring[0][0] {
        ring[1..].reverse();
    }
    let n = ring.len();
    let seg: Vec<f64> = (0..n)
        .map(|i| {
            let (a, b) = (ring[i], ring[(i + 1) % n]);
            (b[0] - a[0]).hypot(b[1] - a[1])
        })
        .collect();
    let total: f64 = seg.iter().sum();
    let mut points = [[0.0; 2]; HEAD_POINTS];
    let (mut i, mut acc) = (0, 0.0);
    for (k, point) in points.iter_mut().enumerate() {
        let want = k as f64 * total / HEAD_POINTS as f64;
        while i < n - 1 && acc + seg[i] < want {
            acc += seg[i];
            i += 1;
        }
        let f = if seg[i] > 0.0 {
            (want - acc) / seg[i]
        } else {
            0.0
        };
        let (a, b) = (ring[i], ring[(i + 1) % n]);
        *point = [lerp(a[0], b[0], f), lerp(a[1], b[1], f)];
    }
    points
}

/// A convex core polygon (clockwise on screen, about the centre) grown by a disc of radius `r`:
/// a polygon with round corners, sampled densely.
fn rounded_core(core: &[P], r: f64, cx: f64, cy: f64) -> Vec<P> {
    let n = core.len();
    let normal = |a: P, b: P| {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let l = dx.hypot(dy);
        [dy / l, -dx / l]
    };
    let mut dense = Vec::new();
    for i in 0..n {
        let (prev, c, next) = (core[(i + n - 1) % n], core[i], core[(i + 1) % n]);
        let (n0, n1) = (normal(prev, c), normal(c, next));
        let a0 = n0[1].atan2(n0[0]);
        let mut a1 = n1[1].atan2(n1[0]);
        while a1 < a0 {
            a1 += TAU;
        }
        for j in 0..=16 {
            let a = lerp(a0, a1, j as f64 / 16.0);
            dense.push([cx + c[0] + r * a.cos(), cy + c[1] + r * a.sin()]);
        }
        let e0 = [c[0] + r * n1[0], c[1] + r * n1[1]];
        let e1 = [next[0] + r * n1[0], next[1] + r * n1[1]];
        for j in 1..24 {
            let k = j as f64 / 24.0;
            dense.push([cx + lerp(e0[0], e1[0], k), cy + lerp(e0[1], e1[1], k)]);
        }
    }
    dense
}

/// A soft closed curve from a function of (cos t, sin t, t), t from the top, about the centre.
fn curve(cx: f64, cy: f64, f: impl Fn(f64, f64, f64) -> P) -> Vec<P> {
    (0..720)
        .map(|i| {
            let t = -PI / 2.0 + TAU * i as f64 / 720.0;
            let [x, y] = f(t.cos(), t.sin(), t);
            [cx + x, cy + y]
        })
        .collect()
}

// ── Expressions ────────────────────────────────────────────────────────────────────────────────

/// What a living face does at rest, on top of its expression's pose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Idle {
    Breathe,
    Ponder,
    Scan,
    Ask,
    None,
    Wave,
    Sway,
    Tremble,
    Fume,
    /// A still face's glance, alive: now and then the eyes elsewhere, the head following.
    Glance,
}

/// Where the head and the eyes rest: yaw, pitch in [-1, 1]; roll in degrees; gx, gy the gaze in
/// [-1, 1]; bob and hx in units; sx, sy the head's scale; drop the eyes pressed down; load the
/// loading's share.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Look {
    pub yaw: f64,
    pub pitch: f64,
    pub roll: f64,
    pub gx: f64,
    pub gy: f64,
    pub bob: f64,
    pub hx: f64,
    pub sx: f64,
    pub sy: f64,
    pub drop: f64,
    pub load: f64,
}

pub(crate) const REST: Look = Look {
    yaw: 0.0,
    pitch: 0.0,
    roll: 0.0,
    gx: 0.0,
    gy: 0.0,
    bob: 0.0,
    hx: 0.0,
    sx: 1.0,
    sy: 1.0,
    drop: 0.0,
    load: 0.0,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ExpressionDef {
    pub eye: Eye,
    pub weight: f64,
    pub look: Look,
    pub idle: Idle,
    /// The bounds of the time between two blinks, and the chance of a double blink.
    pub blink: Option<([f64; 2], f64)>,
    pub alpha: f64,
    pub grey: f64,
    pub glint: f64,
    /// Falling asleep or going offline: everything on smoothstep, no anticipation nor overshoot.
    pub calm: bool,
}

pub(crate) const fn expression_def(expression: super::Expression) -> ExpressionDef {
    use super::Expression as E;
    let lively = ExpressionDef {
        eye: Eye::Round,
        weight: 0.6,
        look: REST,
        idle: Idle::None,
        blink: None,
        alpha: 1.0,
        grey: 0.0,
        glint: 1.0,
        calm: false,
    };
    match expression {
        E::Asleep => ExpressionDef {
            eye: Eye::Sleep,
            weight: 1.2,
            look: Look {
                pitch: 0.25,
                bob: 0.8,
                roll: 3.0,
                sy: 0.97,
                ..REST
            },
            idle: Idle::Breathe,
            glint: 0.35,
            calm: true,
            ..lively
        },
        E::Thinking => ExpressionDef {
            eye: Eye::Soft,
            look: Look {
                yaw: -0.12,
                roll: -3.0,
                gx: 0.38,
                gy: -0.55,
                ..REST
            },
            idle: Idle::Ponder,
            blink: Some(([2.4, 6.5], 0.15)),
            ..lively
        },
        E::Busy => ExpressionDef {
            eye: Eye::Focus,
            look: Look {
                pitch: 0.18,
                gy: 0.5,
                ..REST
            },
            idle: Idle::Scan,
            // As thinking's: busy is a working bot's face, in every row of working bots, and
            // each blink is a frame (`docs/bots.md`, "Its face").
            blink: Some(([2.4, 6.5], 0.15)),
            ..lively
        },
        E::Asking => ExpressionDef {
            eye: Eye::Wide,
            look: Look {
                pitch: -0.15,
                roll: -8.0,
                bob: -0.4,
                ..REST
            },
            idle: Idle::Ask,
            blink: Some(([2.2, 5.2], 0.3)),
            glint: 1.25,
            ..lively
        },
        E::Offline => ExpressionDef {
            eye: Eye::Sleep,
            weight: 1.2,
            look: Look {
                pitch: 0.3,
                bob: 1.0,
                sy: 0.96,
                ..REST
            },
            alpha: 0.5,
            grey: 0.85,
            glint: 0.2,
            calm: true,
            ..lively
        },
        E::Loading => ExpressionDef {
            look: Look { load: 1.0, ..REST },
            idle: Idle::Wave,
            ..lively
        },
        E::Done => ExpressionDef {
            eye: Eye::Happy,
            look: Look {
                pitch: -0.1,
                ..REST
            },
            idle: Idle::Sway,
            glint: 1.2,
            ..lively
        },
        E::Error => ExpressionDef {
            eye: Eye::Sad,
            look: Look {
                pitch: 0.15,
                bob: 0.3,
                drop: 0.5,
                ..REST
            },
            idle: Idle::Tremble,
            blink: Some(([3.5, 7.0], 0.1)),
            ..lively
        },
        E::Blocked => ExpressionDef {
            eye: Eye::Angry,
            look: Look {
                pitch: 0.2,
                bob: 0.4,
                drop: 0.7,
                ..REST
            },
            idle: Idle::Fume,
            glint: 0.8,
            ..lively
        },
        // Flottille's and not the prototype's: a bot at rest is always on, so its face is
        // awake, the eyes open on the resting look, blinking calmly and glancing now and then.
        E::Awake => ExpressionDef {
            idle: Idle::Glance,
            blink: Some(([2.8, 7.0], 0.15)),
            ..lively
        },
    }
}

/// How long a change takes, by where it goes.
pub(crate) fn change_length(from: super::Expression, to: super::Expression) -> f64 {
    use super::Expression as E;
    use timing::*;
    match (from, to) {
        (_, E::Asleep) => TO_ASLEEP,
        (_, E::Offline) => TO_OFFLINE,
        (E::Asleep | E::Offline, _) => FROM_SLEEP,
        (_, E::Error) => TO_ERROR,
        (_, E::Loading) => TO_LOADING,
        _ => CHANGE,
    }
}

// ── Sizes, ink, glints ─────────────────────────────────────────────────────────────────────────

/// The tuning of one size, 22 px first: eyes × `eye`, spread × `spread`, strokes × `weight`,
/// yaw, pitch and roll × `gain`, lid cuts × `lid`, glints × `glint` (none at 16 px), the second
/// glint only with `glint2`, the mouth × `mouth` and its waves × `mouth_wave` (a short line at
/// 16 px).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Detail {
    pub eye: f64,
    pub spread: f64,
    pub weight: f64,
    pub gain: f64,
    pub lid: f64,
    pub glint: f64,
    pub glint2: bool,
    pub mouth: f64,
    pub mouth_wave: f64,
}

pub(crate) const fn detail(size: super::FaceSize) -> Detail {
    use super::FaceSize as S;
    match size {
        // 14 px is tuned as 16: no glint, the eyes and the stroke as large.
        S::Mini | S::Tiny => Detail {
            eye: 1.19,
            spread: 1.0,
            weight: 1.5,
            gain: 1.2,
            lid: 0.8,
            glint: 0.0,
            glint2: false,
            mouth: 1.25,
            mouth_wave: 0.35,
        },
        S::Small => Detail {
            eye: 1.2,
            spread: 1.04,
            weight: 1.32,
            gain: 1.12,
            lid: 0.85,
            glint: 1.3,
            glint2: false,
            mouth: 1.35,
            mouth_wave: 0.8,
        },
        // 28 px keeps the features of 22 (its eyes, their spread, its lids, its moves and its
        // mouth); its strokes and its glint come a third of the way to 40's.
        S::Row => Detail {
            eye: 1.2,
            spread: 1.04,
            weight: 1.24,
            gain: 1.12,
            lid: 0.85,
            glint: 1.2,
            glint2: false,
            mouth: 1.35,
            mouth_wave: 0.8,
        },
        S::Medium => Detail {
            eye: 1.05,
            spread: 1.0,
            weight: 1.08,
            gain: 1.04,
            lid: 0.95,
            glint: 1.0,
            glint2: true,
            mouth: 1.3,
            mouth_wave: 1.0,
        },
        S::Large => Detail {
            eye: 1.0,
            spread: 1.0,
            weight: 1.0,
            gain: 1.0,
            lid: 1.0,
            glint: 1.0,
            glint2: true,
            mouth: 1.25,
            mouth_wave: 1.0,
        },
    }
}

/// The eyes' near-black, and the grey a head goes towards (offline), in 0–255 sRGB.
pub(crate) const EYE_INK: [f64; 3] = [17.0, 19.0, 24.0];

/// The part of the plane a face's element shows, in units: its left, its top and its side. The
/// head's square is 32 units, but its moves carry it beyond (a done hop lifts it 4 units, a sway
/// or a shake about 1 to each side); the element shows them all, so that a row that cuts to its
/// box never cuts the head. The square sits low in it, the room above for the hop.
pub(crate) const VIEW: [f64; 3] = [-2.85, -4.5, 37.7];
pub(crate) const NEUTRAL: [f64; 3] = [138.0, 143.0, 152.0];

/// The band a free colour's lightness (HSL's, 0 to 1) is held in, the palette's own: under it the
/// near-black eyes would sink into the head, over it the white glints would. Every shade of the
/// palette is within it, and, as they are, one shade serves every theme.
pub(crate) const FREE_LIGHTNESS: [f64; 2] = [0.45, 0.72];

/// The shade a face takes for a free colour `rgb` (`#rrggbb`, 0–255 sRGB), in every theme: its
/// hue and saturation kept, its lightness held in [`FREE_LIGHTNESS`]. A colour already in the
/// band is its own shade.
pub(crate) fn free_shade(rgb: [f64; 3]) -> [f64; 3] {
    let hi = rgb[0].max(rgb[1]).max(rgb[2]) / 255.0;
    let lo = rgb[0].min(rgb[1]).min(rgb[2]) / 255.0;
    let l = (hi + lo) / 2.0;
    let to = l.clamp(FREE_LIGHTNESS[0], FREE_LIGHTNESS[1]);
    if to == l {
        return rgb;
    }
    // HSL's chroma is the saturation times this span: kept in proportion, the saturation stays.
    let span = 1.0 - (2.0 * l - 1.0).abs();
    let k = if span > 0.0 {
        (1.0 - (2.0 * to - 1.0).abs()) / span
    } else {
        0.0
    };
    rgb.map(|v| (to + (v / 255.0 - l) * k) * 255.0)
}
/// The stroke of a closed eye.
pub(crate) const CLOSED_WEIGHT: f64 = 1.7;

/// The glints, in eye radii from the round eye's centre: the light is up and to the right.
pub(crate) mod glint {
    pub(crate) const AT: [f64; 2] = [0.34, -0.4];
    pub(crate) const RADIUS: f64 = 0.22;
    pub(crate) const OPACITY: f64 = 0.88;
    pub(crate) const FOLLOW: f64 = 0.18;
    pub(crate) const LID_POWER: f64 = 0.7;
    pub(crate) const DIM_SIZE: f64 = 0.75;
    pub(crate) const SECOND_AT: [f64; 2] = [-0.3, 0.42];
    pub(crate) const SECOND_RADIUS: f64 = 0.42;
    pub(crate) const SECOND_OPACITY: f64 = 0.5;
    /// A glint on an eye the lids cut is fitted to what is visible of it: it clears the edge by
    /// `FIT_MARGIN` × the eye's horizontal radius, pushed at most `FIT_STEPS` times, each by
    /// `FIT_PUSH` of what is missing, and fades out as its room falls under `FIT_FADE_FROM` of its
    /// radius, over `FIT_FADE_BAND`.
    pub(crate) const FIT_MARGIN: f64 = 0.09;
    pub(crate) const FIT_STEPS: usize = 8;
    pub(crate) const FIT_PUSH: f64 = 0.8;
    pub(crate) const FIT_FADE_FROM: f64 = 0.35;
    pub(crate) const FIT_FADE_BAND: f64 = 0.3;
}

// ── Mouths ─────────────────────────────────────────────────────────────────────────────────────

/// A mouth: a band about a centre line, 24 points in the eyes' order, so that any mouth morphs
/// into any other point by point. u runs −1 → 1 across: the centre line is
/// `curve·u² + tilt·u + wave·sin(freq·π·u + phase)` (curve > 0 turns the corners down), the top
/// edge `top·sin s` above it and the bottom edge `bottom·sin s` below, at x = w·u. With
/// curve = wave = 0 and top = bottom it is an ellipse: the "o".
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MouthShape {
    pub w: f64,
    pub curve: f64,
    pub tilt: f64,
    pub top: f64,
    pub bottom: f64,
    pub wave: f64,
    pub freq: f64,
    pub phase: f64,
}

pub(crate) const MOUTH_BASE: MouthShape = MouthShape {
    w: 1.0,
    curve: 0.0,
    tilt: 0.0,
    top: 0.1,
    bottom: 0.1,
    wave: 0.0,
    freq: 2.0,
    phase: 0.0,
};

impl MouthShape {
    pub(crate) fn outline(&self) -> [P; EYE_POINTS] {
        let mid = |u: f64| {
            self.curve * u * u + self.tilt * u + self.wave * (self.freq * PI * u + self.phase).sin()
        };
        let mut points = [[0.0; 2]; EYE_POINTS];
        for (i, point) in points.iter_mut().enumerate() {
            *point = if i <= TOP {
                let s = PI * i as f64 / TOP as f64;
                let u = -s.cos();
                [self.w * u, mid(u) - self.top * s.sin()]
            } else {
                let s = PI * (i - TOP) as f64 / TOP as f64;
                let u = s.cos();
                [self.w * u, mid(u) + self.bottom * s.sin()]
            };
        }
        points
    }
}

/// How an expression's mouth moves, with every number it uses (seconds and units).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum MouthMotion {
    /// Asleep: with the head's breath, top and bottom × (1 + open·b), w × (1 − narrow·b).
    Breathe { open: f64, narrow: f64 },
    /// Thinking: pushed by `follow`·gaze; now and then, on noise, pursed into a small "o".
    Purse {
        follow: f64,
        rate: f64,
        from: f64,
        band: f64,
        pursed_w: f64,
        pursed_h: f64,
    },
    /// Busy: pushed by `follow`·gaze; parts for `tick` at each stop of the eyes.
    Mutter {
        follow: f64,
        tick: f64,
        open: f64,
        narrow: f64,
    },
    /// Asking: pops from `from` on outBack(s) at the alert, a little at each tilt of the head, and
    /// breathes.
    Pop {
        from: f64,
        duration: f64,
        s: f64,
        flip: f64,
        flip_duration: f64,
        breath: f64,
        breathe: f64,
    },
    /// Offline: its width drifts by `narrow` over `period`.
    Still { narrow: f64, period: f64 },
    /// Loading: bobs `lag` behind the eyes' wave, and opens at the top.
    Ride { lag: f64, bob: f64, open: f64 },
    /// Error: its wave drifts, grows with the shake and with each tremble.
    Wobble {
        drift: f64,
        shake: f64,
        tremble: f64,
        tremble_for: f64,
    },
    /// Blocked: jitters at `jitter_hz` with the fume's tremble, shortens at its puff.
    Clench {
        jitter: f64,
        jitter_hz: f64,
        squeeze: f64,
        press: f64,
    },
    /// Done: its candidate's ([`DONE`]).
    Settle,
}

/// An expression's mouth: its resting shape, stroke weight, opacity and motion.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MouthDef {
    pub shape: MouthShape,
    pub weight: f64,
    pub alpha: f64,
    pub motion: MouthMotion,
}

const fn line(w: f64, top: f64, weight: f64, motion: MouthMotion) -> MouthDef {
    MouthDef {
        shape: MouthShape {
            w,
            top,
            bottom: top,
            ..MOUTH_BASE
        },
        weight,
        alpha: 1.0,
        motion,
    }
}

pub(crate) const fn mouth_def(expression: super::Expression) -> MouthDef {
    use super::Expression as E;
    match expression {
        E::Asleep => line(
            0.8,
            0.5,
            1.0,
            MouthMotion::Breathe {
                open: 0.45,
                narrow: 0.1,
            },
        ),
        E::Thinking => MouthDef {
            shape: MouthShape {
                w: 1.2,
                tilt: -0.22,
                ..MOUTH_BASE
            },
            weight: 1.1,
            alpha: 1.0,
            motion: MouthMotion::Purse {
                follow: 2.2,
                rate: 0.3,
                from: 0.05,
                band: 0.35,
                pursed_w: 0.6,
                pursed_h: 0.5,
            },
        },
        E::Busy => line(
            1.8,
            0.08,
            1.1,
            MouthMotion::Mutter {
                follow: 0.8,
                tick: 0.2,
                open: 0.35,
                narrow: 0.18,
            },
        ),
        E::Asking => line(
            1.1,
            1.25,
            1.1,
            MouthMotion::Pop {
                from: 0.45,
                duration: 0.38,
                s: 2.4,
                flip: 0.14,
                flip_duration: 0.42,
                breath: 1.7,
                breathe: 0.06,
            },
        ),
        E::Offline => MouthDef {
            alpha: 0.6,
            ..line(
                1.4,
                0.04,
                0.8,
                MouthMotion::Still {
                    narrow: 0.08,
                    period: 9.0,
                },
            )
        },
        E::Loading => line(
            0.7,
            0.65,
            1.0,
            MouthMotion::Ride {
                lag: 0.075,
                bob: 0.7,
                open: 0.35,
            },
        ),
        E::Done => {
            let done = DONE.def();
            MouthDef {
                shape: done.shape,
                weight: done.weight,
                alpha: 1.0,
                motion: MouthMotion::Settle,
            }
        }
        E::Error => MouthDef {
            shape: MouthShape {
                w: 2.1,
                curve: 0.7,
                top: 0.08,
                bottom: 0.08,
                wave: 0.2,
                ..MOUTH_BASE
            },
            weight: 1.1,
            alpha: 1.0,
            motion: MouthMotion::Wobble {
                drift: 0.55,
                shake: 0.4,
                tremble: 0.25,
                tremble_for: 0.45,
            },
        },
        E::Blocked => MouthDef {
            shape: MouthShape {
                w: 1.75,
                curve: 0.25,
                top: 0.06,
                bottom: 0.06,
                wave: 0.11,
                freq: 4.0,
                ..MOUTH_BASE
            },
            weight: 1.2,
            alpha: 1.0,
            motion: MouthMotion::Clench {
                jitter: 0.24,
                jitter_hz: 9.0,
                squeeze: 0.35,
                press: 0.25,
            },
        },
        // Flottille's, as awake is: a short calm line, almost still (alive, its width drifts a
        // little), following the head and its glances.
        E::Awake => line(
            1.3,
            0.06,
            1.0,
            MouthMotion::Still {
                narrow: 0.06,
                period: 7.0,
            },
        ),
    }
}

/// Done has no smile and no surprised "o": the whole face says "finished, and fine". Four
/// candidates, each a mouth, its motion and what the rest of the face does; [`DONE`] is the one
/// drawn, the maintainer's pick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
// The candidates not drawn are kept for the maintainer to pick, and in the phone's fixture.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) enum Done {
    /// After the hop the head nods while the mouth lets out a short breath, the lower lids rise
    /// into a content squint, and the mouth rests as a short soft line, corners lifted a hair.
    Settled,
    /// A "phew": the mouth puffs as the head sinks with the breath out; the lids lift a touch.
    Exhale,
    /// The lower lids rise into a happy squint; the mouth, almost flat, breathes.
    Squint,
    /// The head dips once, firmly; the mouth, pressed, relaxes and widens as it comes back up.
    Nod,
}

/// The done candidate drawn.
pub(crate) const DONE: Done = Done::Settled;

/// The content squint: the lower lid's line in eye units, `y + curve·x²`, rising towards the
/// centre (a cheek pushing up).
pub(crate) const DONE_SQUINT: [f64; 2] = [-0.55, 0.11];

/// A bump of the time since done began: from `at`, over `len`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Beat {
    pub at: f64,
    pub len: f64,
    /// What it moves: the mouth's w and h (puff), w and h's factors (press), the head's pitch
    /// and bob (nod), sy and bob (sigh).
    pub a: f64,
    pub b: f64,
}

/// A done candidate. After the hop (0.95 s), `d` seconds since done began: the mouth puffs by
/// bump((d − at) / len) to a small round `a` × `b`, its curve to 0; or starts pressed (w × a,
/// height × b) and relaxes on 1 − smoothstep; it widens on the hop's squash (× 1 − squash·sy) and
/// breathes. The lower lids rise by squint·smoothstep((d − squint_at) / squint_in); the head nods
/// (pitch + a·bump, bob + b·bump) or sighs (sy − a·bump, bob + b·bump).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DoneDef {
    pub shape: MouthShape,
    pub weight: f64,
    pub squash: f64,
    pub breathe: f64,
    pub narrow: f64,
    pub puff: Option<Beat>,
    pub press: Option<Beat>,
    pub squint: f64,
    pub squint_at: f64,
    pub squint_in: f64,
    pub nod: Option<Beat>,
    pub sigh: Option<Beat>,
}

const fn soft(w: f64, h: f64, curve: f64) -> MouthShape {
    MouthShape {
        w,
        top: h,
        bottom: h,
        curve,
        ..MOUTH_BASE
    }
}

impl Done {
    pub(crate) const fn def(self) -> DoneDef {
        let base = DoneDef {
            shape: soft(1.0, 0.1, -0.16),
            weight: 1.1,
            squash: 0.6,
            breathe: 0.25,
            narrow: 0.05,
            puff: None,
            press: None,
            squint: 0.75,
            squint_at: 0.8,
            squint_in: 0.5,
            nod: None,
            sigh: None,
        };
        match self {
            Self::Settled => DoneDef {
                puff: Some(Beat {
                    at: 0.78,
                    len: 0.5,
                    a: 0.62,
                    b: 0.34,
                }),
                nod: Some(Beat {
                    at: 0.85,
                    len: 0.75,
                    a: 0.22,
                    b: 0.35,
                }),
                ..base
            },
            Self::Exhale => DoneDef {
                shape: soft(1.05, 0.1, -0.2),
                breathe: 0.3,
                puff: Some(Beat {
                    at: 0.72,
                    len: 0.6,
                    a: 0.68,
                    b: 0.42,
                }),
                squint: 0.35,
                squint_at: 0.9,
                sigh: Some(Beat {
                    at: 0.72,
                    len: 0.9,
                    a: 0.035,
                    b: 0.4,
                }),
                ..base
            },
            Self::Squint => DoneDef {
                shape: soft(0.95, 0.09, -0.12),
                breathe: 0.22,
                narrow: 0.04,
                squint: 1.0,
                squint_at: 0.75,
                squint_in: 0.55,
                ..base
            },
            Self::Nod => DoneDef {
                shape: soft(1.1, 0.09, -0.1),
                breathe: 0.22,
                press: Some(Beat {
                    at: 0.85,
                    len: 0.7,
                    a: 0.78,
                    b: 0.8,
                }),
                squint: 0.3,
                squint_at: 0.9,
                nod: Some(Beat {
                    at: 0.85,
                    len: 0.8,
                    a: 0.32,
                    b: 0.5,
                }),
                ..base
            },
        }
    }

    /// When the last of its beats ends, after done began.
    pub(crate) fn length(self) -> f64 {
        let d = self.def();
        let end = |b: Option<Beat>| b.map_or(0.0, |b| b.at + b.len);
        end(d.puff)
            .max(end(d.press))
            .max(end(d.nod))
            .max(end(d.sigh))
            .max(d.squint_at + d.squint_in)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Expression, FaceSize, Head};
    use super::*;

    const PROTOTYPE: &str = include_str!("../../../../docs/research/face.html");

    /// The line of the prototype's script that starts with `start`, trimmed.
    fn line(start: &str) -> &'static str {
        PROTOTYPE
            .lines()
            .map(str::trim)
            .find(|line| line.starts_with(start))
            .unwrap_or_else(|| panic!("the prototype has a line starting {start:?}"))
    }

    /// The number after `key: ` in `line`.
    fn number(line: &str, key: &str) -> f64 {
        let at = line
            .find(&format!("{key}: "))
            .unwrap_or_else(|| panic!("{key} in {line}"))
            + key.len()
            + 2;
        let rest = &line[at..];
        let end = rest
            .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'))
            .unwrap_or(rest.len());
        rest[..end].parse().unwrap()
    }

    #[test]
    fn the_prototypes_numbers_are_the_components() {
        use timing::*;
        let change = line("change:");
        assert_eq!(
            [
                CHANGE, TO_ASLEEP, TO_OFFLINE, FROM_SLEEP, TO_ERROR, TO_LOADING
            ],
            [
                "default",
                "toAsleep",
                "toOffline",
                "fromSleep",
                "toError",
                "toLoading"
            ]
            .map(|key| number(change, key))
        );
        let blink = line("blink: { close");
        assert_eq!(
            [BLINK_CLOSE, BLINK_HOLD, BLINK_OPEN, BLINK_DOUBLE_GAP],
            ["close", "hold", "open", "doubleGap"].map(|key| number(blink, key))
        );
        let wave = line("wave:   { period");
        assert_eq!(
            [
                WAVE_PERIOD,
                WAVE_AMPLITUDE,
                WAVE_RIGHT_LAG,
                SHIMMER,
                SHIMMER_ALPHA,
                SHIMMER_WIDTH
            ],
            [
                "period",
                "amplitude",
                "rightLag",
                "shimmer",
                "shimmerAlpha",
                "shimmerWidth"
            ]
            .map(|key| number(wave, key))
        );
        let fume = line("fume: { trembleFrom");
        assert_eq!(
            [FUME_TREMBLE_FROM, FUME_TREMBLE_TO, FUME_YAW_HZ, FUME_POP],
            ["trembleFrom", "trembleTo", "yawHz", "pop"].map(|key| number(fume, key))
        );

        let round = line("round: { kind");
        assert_eq!(
            [Eye::Round.def().rx, Eye::Round.def().ry],
            [number(round, "rx"), number(round, "ry")]
        );
        let angry = line("angry: { kind");
        assert_eq!(
            [Eye::Angry.def().top.unwrap(), Eye::Angry.def().top_slope],
            [number(angry, "top"), number(angry, "topSlope")]
        );

        let squircle = line("squircle: {");
        let def = head_def(Head::Squircle);
        assert_eq!(
            [def.cy, def.eyes_y, def.spread, def.base],
            ["cy", "eyesY", "spread", "base"].map(|key| number(squircle, key))
        );
        let egg = line("egg:      {");
        let def = head_def(Head::Egg);
        assert_eq!(
            [def.eyes_y, def.spread, def.base],
            ["eyesY", "spread", "base"].map(|key| number(egg, key))
        );

        let blocked = line("blocked:  {");
        let def = expression_def(Expression::Blocked);
        assert_eq!(
            [def.look.pitch, def.look.drop, def.glint],
            ["pitch", "drop", "glint"].map(|key| number(blocked, key))
        );

        let main = line("22:  { key: 22");
        let d = detail(FaceSize::Small);
        assert_eq!(
            [d.eye, d.spread, d.weight, d.gain, d.lid, d.glint],
            ["eye", "spread", "weight", "gain", "lid", "glint"].map(|key| number(main, key))
        );

        let g = line("const GLINT");
        assert_eq!(
            [
                glint::RADIUS,
                glint::OPACITY,
                glint::FOLLOW,
                glint::LID_POWER
            ],
            ["radius", "opacity", "follow", "lidPower"].map(|key| number(g, key))
        );
    }

    #[test]
    fn every_head_has_its_points_clockwise_from_the_top_centre() {
        for head in Head::ALL {
            let points = head_def(head).outline();
            let [x, y] = points[0];
            assert!(
                (x - 16.0).abs() < 0.8,
                "{head:?} starts at the top centre: {x}"
            );
            // The bean dips at its top centre: the start is near the top, not on it.
            assert!(
                points.iter().all(|p| p[1] >= y - 3.0),
                "{head:?} starts at the top"
            );
            assert!(points[1][0] > x, "{head:?} goes clockwise");
            assert!(
                points
                    .iter()
                    .all(|p| (0.0..=32.0).contains(&p[0]) && (0.0..=32.0).contains(&p[1])),
                "{head:?} is in its square"
            );
        }
    }

    #[test]
    fn the_noise_drifts_and_the_generator_is_seeded() {
        let (mut a, mut b) = (Rng::new(7), Rng::new(7));
        assert_eq!(
            (0..5).map(|_| a.next()).collect::<Vec<_>>(),
            (0..5).map(|_| b.next()).collect::<Vec<_>>()
        );
        assert!((0..100).all(|i| fbm(i as f64 * 0.37, 3).abs() <= 1.0));
        assert_ne!(fbm(1.5, 3), fbm(1.5, 4), "a seed per face");
    }

    /// The lightness of `rgb` (0–255), HSL's.
    fn lightness(rgb: [f64; 3]) -> f64 {
        let (hi, lo) = (
            rgb.iter().copied().fold(0.0, f64::max),
            rgb.iter().copied().fold(255.0, f64::min),
        );
        (hi + lo) / 2.0 / 255.0
    }

    #[test]
    fn a_free_colour_keeps_its_hue_with_its_lightness_in_the_palettes_band() {
        let [lo, hi] = FREE_LIGHTNESS;
        // The palette's shades are within the band: the rule leaves them as they are.
        for (_, _, hex) in crate::machines::COLOURS {
            let rgb = [(hex >> 16) & 0xff, (hex >> 8) & 0xff, hex & 0xff].map(f64::from);
            assert!((lo..=hi).contains(&lightness(rgb)), "{hex:06x}");
            assert_eq!(free_shade(rgb), rgb, "{hex:06x}");
        }
        // Too dark: lifted to the band, the hue kept (green the strongest, red the weakest).
        let dark = free_shade([10.0, 40.0, 20.0]);
        assert!((lightness(dark) - lo).abs() < 1e-9, "{dark:?}");
        assert!(dark[1] > dark[2] && dark[2] > dark[0], "{dark:?}");
        // Too light: brought down to it.
        let light = free_shade([230.0, 240.0, 255.0]);
        assert!((lightness(light) - hi).abs() < 1e-9, "{light:?}");
        assert!(light[2] > light[1] && light[1] > light[0], "{light:?}");
        // Black and white: a grey at the band's ends.
        let black = free_shade([0.0; 3]);
        assert!(
            black.iter().all(|v| (v - lo * 255.0).abs() < 1e-9),
            "{black:?}"
        );
        let white = free_shade([255.0; 3]);
        assert!(
            white.iter().all(|v| (v - hi * 255.0).abs() < 1e-9),
            "{white:?}"
        );
    }
}

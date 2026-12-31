//! The face's numbers, as `docs/research/face.html` gives them ("The model"): the outlines of
//! the eyes and of the heads, the expressions, the timing, the glint and the tuning of each size.
//! Everything is in a square of 32 units, y down. What a face does over time is `acts.rs`.

use std::f64::consts::{PI, TAU};

use super::acts::Act;

/// A point of an outline, in units of the 32-unit square.
pub type P = [f64; 2];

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

// ── Chance ───────────────────────────────────────────────────────────────────────────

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

// ── Timing (seconds) ───────────────────────────────────────────────────────────────────────────

pub(crate) mod timing {
    /// How long a change takes, by where it goes.
    pub(crate) const CHANGE: f64 = 0.5;
    pub(crate) const TO_ASLEEP: f64 = 1.6;
    pub(crate) const TO_OFFLINE: f64 = 1.3;
    pub(crate) const FROM_SLEEP: f64 = 0.9;
    pub(crate) const TO_ERROR: f64 = 0.42;
    /// The head and the gaze move on inOutBack(c); the eye outlines on outBack(s).
    pub(crate) const POSE_C: f64 = 1.0;
    pub(crate) const SHAPE_S: f64 = 1.3;

    pub(crate) const BLINK_CLOSE: f64 = 0.07;
    pub(crate) const BLINK_HOLD: f64 = 0.03;
    pub(crate) const BLINK_OPEN: f64 = 0.16;
    pub(crate) const BLINK_DOUBLE_GAP: f64 = 0.12;
    pub(crate) const BLINK_INTERVAL_BIAS: f64 = 1.5;
    /// One eye blinks up to this late after the other.
    pub(crate) const BLINK_LAG: f64 = 0.035;

    pub(crate) const SACCADE: f64 = 0.09;
    pub(crate) const SACCADE_S: f64 = 1.0;
    pub(crate) const HEAD_FOLLOW_DELAY: f64 = 0.08;
    pub(crate) const HEAD_FOLLOW: f64 = 0.7;
    /// How long the head follows the eyes in an act, and what is added to it for how long one
    /// moves.
    pub(crate) const FOLLOW_ACT: f64 = 0.42;
    pub(crate) const GLANCE_MOVES: f64 = 0.17;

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

    /// Asking's glance: every 3 to 8 s, the eyes to a point of this area around their resting
    /// gaze, the head following and tilting a little towards it, in degrees per unit of gaze.
    pub(crate) const GLANCE_EVERY: [f64; 2] = [3.0, 8.0];
    pub(crate) const GLANCE_AREA: [[f64; 2]; 2] = [[-0.45, 0.45], [-0.3, 0.25]];
    pub(crate) const GLANCE_ROLL: f64 = 5.0;

    pub(crate) const WAKE: f64 = 0.6;

    /// How long a message is unread before its face is tired, which it is from then on, and how
    /// long it takes to sink.
    pub(crate) const TIRED_AFTER: f64 = 600.0;
    pub(crate) const TIRED_IN: f64 = 1.4;

    /// How long a reaction plays over the state.
    pub(crate) const DONE_PLAYS: f64 = 3.4;
    pub(crate) const ERROR_PLAYS: f64 = 3.8;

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
/// outward): `top_slope > 0` drops the outer corner (sad), `< 0` the inner one (stuck).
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
    /// Lids at ease.
    Ease,
    /// A little larger than round.
    Keen,
    Focus,
    Sad,
    /// A frown, softer than anger.
    Stuck,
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

/// The outline an eye starts from, which the lids cut the same way whatever it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Form {
    Round,
    Square,
    /// Pointed, the outer corner up.
    Almond,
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
            Self::Keen => EyeDef {
                rx: 3.85,
                ry: 4.1,
                top: None,
                top_slope: 0.0,
                bottom: None,
            },
            Self::Ease => lidded(Some(-1.85), 0.0, None),
            Self::Focus => lidded(Some(-1.4), 0.0, None),
            Self::Sad => lidded(Some(-1.0), 0.42, None),
            Self::Stuck => lidded(Some(-1.1), -0.3, None),
            Self::Happy => lidded(None, 0.0, Some(0.5)),
            Self::Sleep => lidded(Some(0.7), 0.0, Some(1.5)),
        }
    }

    /// The outline at a size: every lid cut moved towards the centre by `lid` (< 1: deeper).
    #[cfg(test)]
    pub(crate) fn outline(self, lid: f64) -> [P; EYE_POINTS] {
        self.formed(Form::Round, lid)
    }

    /// The outline of an eye of this form.
    pub(crate) fn formed(self, form: Form, lid: f64) -> [P; EYE_POINTS] {
        let d = self.def();
        let mut points = [[0.0; 2]; EYE_POINTS];
        for (i, point) in points.iter_mut().enumerate() {
            let [u, v] = if i <= TOP {
                let s = PI * i as f64 / TOP as f64;
                [-s.cos(), -s.sin()]
            } else {
                let s = PI * (i - TOP) as f64 / TOP as f64;
                [s.cos(), s.sin()]
            };
            let [x, mut y] = match form {
                Form::Round => [d.rx * u, d.ry * v],
                Form::Square => [d.rx * spow(u, 0.38), d.ry * spow(v, 0.38)],
                Form::Almond => {
                    let point = (1.0 - u * u).max(0.0).powf(0.3);
                    [1.08 * d.rx * u, 0.98 * d.ry * v * point - 0.8 * u]
                }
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
    /// A box whose corners are arcs, from the top right one round.
    Corners {
        a: f64,
        b: f64,
        r: [f64; 4],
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
        // Of the new faces alone (`composed.rs`).
        Head::TallPill => (
            HeadKind::Corners {
                a: 11.0,
                b: 13.8,
                r: [11.0; 4],
            },
            16.0,
            16.2,
            15.6,
            5.2,
            21.4,
            30.0,
        ),
        Head::Deckhand => (
            HeadKind::Egg {
                a: 12.9,
                b: 12.2,
                n: 3.0,
                taper: -0.06,
            },
            16.0,
            16.5,
            15.9,
            6.0,
            21.7,
            28.7,
        ),
        Head::SeaDog => (
            HeadKind::Egg {
                a: 13.6,
                b: 11.7,
                n: 3.2,
                taper: 0.05,
            },
            16.0,
            17.0,
            16.0,
            6.1,
            22.0,
            28.7,
        ),
        Head::Dandy => (
            HeadKind::Egg {
                a: 11.8,
                b: 13.1,
                n: 2.7,
                taper: -0.09,
            },
            16.0,
            16.6,
            15.7,
            5.5,
            21.9,
            29.7,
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
            HeadKind::Corners { a, b, r } => cornered(a, b, r, cx, cy),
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

/// A box `a` by `b` on each side of its middle, an arc of `r` at each corner, from the top right one.
fn cornered(a: f64, b: f64, r: [f64; 4], cx: f64, cy: f64) -> Vec<P> {
    let corners = [(1.0, -1.0), (1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0)];
    let at = |i: usize, turn: f64| {
        let ((x, y), r) = (corners[i], r[i]);
        let (s, c) = (PI / 2.0 * (i as f64 - 1.0 + turn)).sin_cos();
        [cx + x * (a - r) + r * c, cy + y * (b - r) + r * s]
    };
    let mut dense = Vec::new();
    for i in 0..4 {
        dense.extend((0..=60).map(|j| at(i, f64::from(j) / 60.0)));
        let (from, to) = (at(i, 1.0), at((i + 1) % 4, 0.0));
        dense.extend((1..40).map(|j| {
            let k = f64::from(j) / 40.0;
            [lerp(from[0], to[0], k), lerp(from[1], to[1], k)]
        }));
    }
    dense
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

/// Where the head and the eyes rest: yaw, pitch in [-1, 1]; roll in degrees; gx, gy the gaze in
/// [-1, 1]; bob in units; sy the head's height; drop the eyes pressed down; squint the lower lids
/// raised; eyes each eye moved up or down.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Look {
    pub yaw: f64,
    pub pitch: f64,
    pub roll: f64,
    pub gx: f64,
    pub gy: f64,
    pub bob: f64,
    pub sy: f64,
    pub drop: f64,
    pub squint: f64,
    pub eyes: [f64; 2],
}

pub(crate) const REST: Look = Look {
    yaw: 0.0,
    pitch: 0.0,
    roll: 0.0,
    gx: 0.0,
    gy: 0.0,
    bob: 0.0,
    sy: 1.0,
    drop: 0.0,
    squint: 0.0,
    eyes: [0.0, 0.0],
};

/// What an expression does over time: one act among `acts`, by weight, `every` so many seconds,
/// the first `first` seconds after its change ended; `start` opens it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ActDef {
    pub every: [f64; 2],
    pub first: f64,
    pub start: Option<Act>,
    pub acts: &'static [(Act, f64)],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ExpressionDef {
    pub eye: Eye,
    pub weight: f64,
    pub look: Look,
    /// Asking has none (it glances), nor has offline (it is still).
    pub life: Option<ActDef>,
    /// The bounds of the time between two blinks, and the chance of a double blink.
    pub blink: Option<([f64; 2], f64)>,
    pub alpha: f64,
    pub grey: f64,
    pub glint: f64,
    /// Falling asleep or going offline: everything on smoothstep, no anticipation nor overshoot.
    pub calm: bool,
}

const fn lives(every: [f64; 2], first: f64, acts: &'static [(Act, f64)]) -> Option<ActDef> {
    Some(ActDef {
        every,
        first,
        start: None,
        acts,
    })
}

const fn opens(
    start: Act,
    every: [f64; 2],
    first: f64,
    acts: &'static [(Act, f64)],
) -> Option<ActDef> {
    Some(ActDef {
        every,
        first,
        start: Some(start),
        acts,
    })
}

pub(crate) const fn expression_def(expression: super::Expression) -> ExpressionDef {
    use super::Expression as E;
    let lively = ExpressionDef {
        eye: Eye::Round,
        weight: 0.6,
        look: REST,
        life: None,
        blink: None,
        alpha: 1.0,
        grey: 0.0,
        glint: 1.0,
        calm: false,
    };
    match expression {
        E::Awake => ExpressionDef {
            look: Look {
                pitch: -0.08,
                roll: 2.5,
                squint: 0.3,
                ..REST
            },
            life: lives(
                [3.2, 7.5],
                1.2,
                &[
                    (Act::Aside, 4.0),
                    (Act::Hum, 2.4),
                    (Act::SlowBlink, 2.0),
                    (Act::Breath, 2.0),
                    (Act::LookUp, 1.5),
                    (Act::Yawn, 0.6),
                    (Act::Sneeze, 0.4),
                ],
            ),
            blink: Some(([2.8, 6.5], 0.2)),
            glint: 1.1,
            ..lively
        },
        E::Asleep => ExpressionDef {
            eye: Eye::Sleep,
            weight: 1.2,
            look: Look {
                pitch: 0.25,
                bob: 0.8,
                roll: 4.0,
                sy: 0.97,
                ..REST
            },
            life: lives(
                [6.0, 12.0],
                0.8,
                &[
                    (Act::SleepBreath, 5.0),
                    (Act::DeepBreath, 3.0),
                    (Act::Shift, 1.6),
                    (Act::Snort, 0.7),
                ],
            ),
            glint: 0.35,
            calm: true,
            ..lively
        },
        E::Busy => ExpressionDef {
            eye: Eye::Focus,
            look: Look {
                pitch: 0.18,
                gy: 0.5,
                ..REST
            },
            life: lives(
                [0.05, 0.35],
                0.0,
                &[
                    (Act::Phrase, 4.0),
                    (Act::Rush, 2.4),
                    (Act::Grumble, 2.2),
                    (Act::List, 1.6),
                    (Act::Exclaim, 1.8),
                    (Act::Hm2, 1.7),
                    (Act::Nono, 1.2),
                    (Act::Aha, 0.8),
                    (Act::Sneeze, 0.35),
                ],
            ),
            blink: Some(([1.8, 4.8], 0.2)),
            ..lively
        },
        E::Waiting => ExpressionDef {
            eye: Eye::Ease,
            look: Look {
                yaw: -0.34,
                gx: -0.66,
                gy: 0.12,
                roll: -1.5,
                ..REST
            },
            life: lives(
                [3.0, 6.2],
                0.5,
                &[
                    (Act::GoesBy, 5.0),
                    (Act::Zips, 2.0),
                    (Act::PassesOver, 2.4),
                    (Act::FollowsNod, 1.8),
                    (Act::GlanceBack, 1.8),
                    (Act::Yawn, 0.7),
                ],
            ),
            blink: Some(([2.6, 6.0], 0.15)),
            ..lively
        },
        E::Unread => ExpressionDef {
            eye: Eye::Keen,
            look: Look {
                roll: 1.0,
                sy: 1.01,
                ..REST
            },
            // Its acts are drawn by how far it is in its crescendo (`Acts::impatient`).
            life: lives([0.0, 0.3], 0.3, &[]),
            blink: Some(([1.6, 4.0], 0.4)),
            glint: 1.3,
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
            look: Look {
                eyes: [0.45, -0.75],
                ..REST
            },
            life: lives(
                [0.7, 1.3],
                0.1,
                &[
                    (Act::Wave, 3.0),
                    (Act::WaveBack, 3.0),
                    (Act::Juggle, 2.0),
                    (Act::Swap, 2.4),
                    (Act::Yawn, 1.0),
                ],
            ),
            ..lively
        },
        E::Done => ExpressionDef {
            eye: Eye::Happy,
            look: Look {
                pitch: -0.1,
                squint: 0.25,
                ..REST
            },
            life: opens(
                Act::Joy,
                [6.0, 12.0],
                0.42,
                &[(Act::Nod, 3.0), (Act::SlowBlink, 2.0), (Act::Hum, 2.0)],
            ),
            glint: 1.25,
            ..lively
        },
        E::Error => ExpressionDef {
            eye: Eye::Sad,
            look: Look {
                pitch: 0.2,
                bob: 0.5,
                drop: 0.5,
                ..REST
            },
            life: opens(
                Act::Ohno,
                [4.0, 8.0],
                -0.25,
                &[(Act::Tremble, 2.0), (Act::Sigh, 3.0), (Act::LookDown, 2.4)],
            ),
            blink: Some(([3.5, 7.0], 0.1)),
            ..lively
        },
        E::Blocked => ExpressionDef {
            eye: Eye::Stuck,
            look: Look {
                pitch: 0.2,
                bob: 0.4,
                drop: 0.7,
                ..REST
            },
            life: lives(
                [4.0, 8.0],
                2.5,
                &[
                    (Act::Huff, 3.0),
                    (Act::Sulk, 2.4),
                    (Act::Sigh, 1.5),
                    (Act::TapTap, 0.6),
                ],
            ),
            blink: Some(([4.0, 8.0], 0.05)),
            glint: 0.9,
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
        // 36 px is seven ninths of the way from 22 to 40, and so is all of its tuning; the
        // second glint, under a pixel wide here, waits for 40.
        S::Row => Detail {
            eye: 1.083,
            spread: 1.009,
            weight: 1.133,
            gain: 1.058,
            lid: 0.928,
            glint: 1.067,
            glint2: false,
            mouth: 1.311,
            mouth_wave: 0.956,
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
pub const EYE_INK: [f64; 3] = [17.0, 19.0, 24.0];

/// The part of the plane a face's element shows, in units: its left, its top and its side. The
/// head's square is 32 units, but its moves carry it beyond (a done hop lifts it 4 units, a sway
/// or a shake about 1 to each side); the element shows them all, so that a row that cuts to its
/// box never cuts the head. The square sits low in it, the room above for the hop.
pub const VIEW: [f64; 3] = [-2.85, -4.5, 37.7];
/// How far round the head each eye sits, in radians: turned aside, one comes nearer the middle and
/// the other goes round, narrower. The face turns by `TURN` a unit of yaw.
pub(crate) const EYE_ANGLE: f64 = 0.55;
pub(crate) const TURN: f64 = 0.5;
pub(crate) const NEUTRAL: [f64; 3] = [138.0, 143.0, 152.0];

/// The band a free colour's lightness (HSL's, 0 to 1) is held in, the palette's own: under it the
/// near-black mouth and shut eyes would sink into the head, over it the white of the eyes would.
/// Every shade of the palette is within it, and, as they are, one shade serves every theme.
pub(crate) const FREE_LIGHTNESS: [f64; 2] = [0.45, 0.72];

/// The shade a face takes for a free colour `rgb` (`#rrggbb`, 0–255 sRGB), in every theme: its
/// hue and saturation kept, its lightness held in [`FREE_LIGHTNESS`]. A colour already in the
/// band is its own shade.
pub fn free_shade(rgb: [f64; 3]) -> [f64; 3] {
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

/// How an expression's mouth moves by itself, beside what its acts do to it (seconds and units).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum MouthMotion {
    Still,
    /// Pushed by so much of the gaze.
    Follow(f64),
    /// Asking: pops from `from` on outBack(s) at the alert.
    Pop {
        from: f64,
        duration: f64,
        s: f64,
    },
    /// Error: its wave grows and drifts with the shake.
    Wobble(f64),
    /// Blocked: jitters at `hz` with the fume's tremble.
    Clench {
        jitter: f64,
        hz: f64,
    },
    /// Done: lets out a short breath after the hop ([`DONE`]).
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

/// A band `w` wide, `h` high above and under its line.
const fn band(w: f64, h: f64) -> MouthShape {
    MouthShape {
        w,
        top: h,
        bottom: h,
        ..MOUTH_BASE
    }
}

const fn mouth(shape: MouthShape, weight: f64, motion: MouthMotion) -> MouthDef {
    MouthDef {
        shape,
        weight,
        alpha: 1.0,
        motion,
    }
}

pub(crate) const fn mouth_def(expression: super::Expression) -> MouthDef {
    use super::Expression as E;
    match expression {
        E::Awake => mouth(
            MouthShape {
                w: 1.15,
                top: 0.1,
                bottom: 0.12,
                curve: -0.2,
                ..MOUTH_BASE
            },
            1.05,
            MouthMotion::Still,
        ),
        E::Asleep => mouth(band(0.8, 0.5), 1.0, MouthMotion::Still),
        E::Busy => mouth(band(1.8, 0.08), 1.1, MouthMotion::Follow(0.8)),
        E::Waiting => mouth(
            MouthShape {
                curve: -0.06,
                ..band(1.05, 0.1)
            },
            1.1,
            MouthMotion::Follow(0.9),
        ),
        E::Unread => mouth(
            MouthShape {
                tilt: -0.18,
                ..band(1.05, 0.1)
            },
            1.2,
            MouthMotion::Still,
        ),
        E::Asking => mouth(
            band(1.1, 1.25),
            1.1,
            MouthMotion::Pop {
                from: 0.45,
                duration: 0.38,
                s: 2.4,
            },
        ),
        E::Offline => MouthDef {
            alpha: 0.6,
            ..mouth(band(1.4, 0.04), 0.8, MouthMotion::Still)
        },
        E::Loading => mouth(band(0.7, 0.5), 1.0, MouthMotion::Still),
        E::Done => mouth(
            MouthShape {
                w: 1.4,
                top: 0.12,
                bottom: 0.16,
                curve: -0.27,
                ..MOUTH_BASE
            },
            1.1,
            MouthMotion::Settle,
        ),
        E::Error => mouth(
            MouthShape {
                curve: 0.95,
                wave: 0.3,
                ..band(2.3, 0.12)
            },
            1.1,
            MouthMotion::Wobble(0.4),
        ),
        E::Blocked => mouth(
            MouthShape {
                curve: 0.25,
                wave: 0.11,
                freq: 4.0,
                ..band(1.75, 0.06)
            },
            1.2,
            MouthMotion::Clench {
                jitter: 0.24,
                hz: 9.0,
            },
        ),
    }
}

/// The content squint: the lower lid's line in eye units, `y + curve·x²`, rising towards the
/// centre (a cheek pushing up).
pub(crate) const SQUINT: [f64; 2] = [-0.55, 0.11];

/// What the whole face does in done, `d` seconds after it began: past the hop (0.95 s) the mouth
/// lets out a breath, going to a small round `puff_w` × `puff_h` by bump((d − puff_at) / puff_for);
/// the lower lids rise by squint·smoothstep((d − squint_at) / squint_in) and the head nods (pitch
/// and bob by bump((d − nod_at) / nod_for)). The mouth widens on the hop's squash
/// (× 1 − squash·sy).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DoneDef {
    pub squash: f64,
    pub puff_at: f64,
    pub puff_for: f64,
    pub puff_w: f64,
    pub puff_h: f64,
    pub squint: f64,
    pub squint_at: f64,
    pub squint_in: f64,
    pub nod_at: f64,
    pub nod_for: f64,
    pub nod_pitch: f64,
    pub nod_bob: f64,
}

pub(crate) const DONE: DoneDef = DoneDef {
    squash: 0.6,
    puff_at: 0.78,
    puff_for: 0.5,
    puff_w: 0.62,
    puff_h: 0.34,
    squint: 0.75,
    squint_at: 0.8,
    squint_in: 0.5,
    nod_at: 0.85,
    nod_for: 0.75,
    nod_pitch: 0.22,
    nod_bob: 0.35,
};

/// How long done's start moves, its nod the last.
pub(crate) const START: f64 = 1.75;

#[cfg(test)]
mod tests {
    use super::super::{Expression, FaceSize, Head};
    use super::*;

    const PROTOTYPE: &str = include_str!("../../../docs/research/face.html");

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
            [CHANGE, TO_ASLEEP, TO_OFFLINE, FROM_SLEEP, TO_ERROR],
            ["default", "toAsleep", "toOffline", "fromSleep", "toError"]
                .map(|key| number(change, key))
        );
        let blink = line("blink: { close");
        assert_eq!(
            [BLINK_CLOSE, BLINK_HOLD, BLINK_OPEN, BLINK_DOUBLE_GAP],
            ["close", "hold", "open", "doubleGap"].map(|key| number(blink, key))
        );
        let reactions = line("const REACTIONS");
        assert_eq!(
            [DONE_PLAYS, ERROR_PLAYS],
            ["done", "error"].map(|key| number(reactions, key))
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
        let stuck = line("stuck: { kind");
        assert_eq!(
            [Eye::Stuck.def().top.unwrap(), Eye::Stuck.def().top_slope],
            [number(stuck, "top"), number(stuck, "topSlope")]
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

        let blocked = line("blocked: { eye");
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
    fn the_generator_is_seeded() {
        let (mut a, mut b) = (Rng::new(7), Rng::new(7));
        assert_eq!(
            (0..5).map(|_| a.next()).collect::<Vec<_>>(),
            (0..5).map(|_| b.next()).collect::<Vec<_>>()
        );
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
        for (_, hex) in crate::PALETTE {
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

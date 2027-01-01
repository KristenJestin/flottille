//! What a face is at a time: its expression's pose, a change under way, the entry beat of the new
//! expression, the blinks and the acts it lives by (`acts.rs`), as the prototype's model says. Time
//! is in seconds since the face was first drawn. [`Life::build`] gives the outlines to paint, in the
//! 32-unit square of the head, and the head's transform. A mouth, when the look has one, is part of
//! it: each expression's own, mixed from the mouth on screen as the eyes are.

use super::acts::{Act, Acts, BACK_KEYS, KEYS, Key, POSE_KEYS, Playing};
use super::composed::{self, white};
use super::geometry::{circle, fit_glint, grow, oval_within, smooth};
use super::look::{Beard, Eyes, Glasses, Hair, HairColour, Mark, Outfit, Spacing, Style, Top};
use super::model::{
    CLOSED_WEIGHT, DONE, Detail, EYE_ANGLE, EYE_INK, EYE_POINTS, ExpressionDef, Eye, Form,
    HEAD_POINTS, MouthMotion, NEUTRAL, P, Rng, SQUINT, START, TURN, VIEW, bump, change_length,
    clamp01, detail, expression_def, glint, head_def, in_cubic, in_out_back, lerp, mouth_def,
    out_back, out_cubic, smooth as smoothstep, timing::*,
};
use super::temper::{self, Habit, Posture};
use super::told::Move;
use super::worn::redrawn::{self, Dress, hair_ink};
use super::worn::{self, Fill, How, MouthBox, Spots};
use super::{COVER, Expression, FaceSize, Head, ease_out_cubic};

const TAU: f64 = std::f64::consts::TAU;

/// The numbers of a pose, by their [`Key`]. A resting pose has `Sx = Sy = 1`; an offset (an act,
/// an entry beat) is added to it, zero where it says nothing.
type Pose = [f64; POSE_KEYS];

fn pose_of(e: &ExpressionDef) -> Pose {
    let l = e.look;
    let mut p = [0.0; POSE_KEYS];
    for (key, value) in [
        (Key::Yaw, l.yaw),
        (Key::Pitch, l.pitch),
        (Key::Roll, l.roll),
        (Key::Gx, l.gx),
        (Key::Gy, l.gy),
        (Key::Bob, l.bob),
        (Key::Sx, 1.0),
        (Key::Sy, l.sy),
        (Key::Drop, l.drop),
        (Key::Alpha, e.alpha),
        (Key::Grey, e.grey),
        (Key::Weight, e.weight),
        (Key::Glint, e.glint),
        (Key::Squint, l.squint),
        (Key::EyL, l.eyes[0]),
        (Key::EyR, l.eyes[1]),
    ] {
        p[key as usize] = value;
    }
    p
}

type EyeShape = [P; EYE_POINTS];

/// An expression's eye in each form ([`FORMS`]), which the eyes of a look mix.
type Forms = [EyeShape; 3];

const FORMS: [Form; 3] = [Form::Round, Form::Square, Form::Almond];

fn forms(eye: Eye, lid: f64) -> Forms {
    FORMS.map(|form| eye.formed(form, lid))
}

fn mix_forms(from: &Forms, to: &Forms, k: f64) -> Forms {
    std::array::from_fn(|i| mix_points(&from[i], &to[i], k))
}

/// The round eye, so much square and so much almond.
fn formed([round, square, almond]: &Forms, to_square: f64, to_almond: f64) -> EyeShape {
    if to_square <= 0.001 && to_almond <= 0.001 {
        return *round;
    }
    std::array::from_fn(|i| {
        [0, 1].map(|axis| {
            let v = round[i][axis];
            v + to_square * (square[i][axis] - v) + to_almond * (almond[i][axis] - v)
        })
    })
}

fn mix_points<const N: usize>(from: &[P; N], to: &[P; N], k: f64) -> [P; N] {
    std::array::from_fn(|i| [lerp(from[i][0], to[i][0], k), lerp(from[i][1], to[i][1], k)])
}

/// A mouth as a change mixes it: its outline about its centre, in units, its opacity and its
/// stroke's weight.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Mouth {
    points: [P; EYE_POINTS],
    alpha: f64,
    weight: f64,
}

/// A pose, the eye outline and the mouth it has.
#[derive(Clone, Copy, Debug)]
struct Target {
    pose: Pose,
    eye: Forms,
    mouth: Mouth,
}

fn target(expression: Expression, d: &Detail, redrawn: bool) -> Target {
    let e = expression_def(expression);
    let m = mouth_def(expression);
    let mut shape = match redrawn {
        true => composed::mouth_at_rest(&m),
        false => m.shape,
    };
    shape.wave *= d.mouth_wave;
    Target {
        pose: pose_of(&e),
        eye: forms(e.eye, d.lid),
        mouth: Mouth {
            points: shape.outline().map(|[x, y]| [x * d.mouth, y * d.mouth]),
            alpha: m.alpha,
            weight: m.weight,
        },
    }
}

/// What the face is at a time but the blink: its pose, its eyes, what its act and its temper do to
/// its mouth, and how far the change is, `ko` for the outlines, `ks` for the tones.
struct Now {
    pose: Pose,
    eye: Forms,
    act: [f64; KEYS],
    ko: f64,
    ks: f64,
}

/// A number of the look that eases to a new one from wherever it was, over `len` on smoothstep, as
/// the prototype's do: the mouth turned on or off, done's face, a tired one that sinks.
#[derive(Clone, Copy, Debug)]
struct Ease {
    from: f64,
    to: f64,
    t0: f64,
    len: f64,
}

impl Ease {
    fn at_rest(value: f64, len: f64) -> Self {
        Self {
            from: value,
            to: value,
            t0: f64::NEG_INFINITY,
            len,
        }
    }

    fn value(&self, t: f64) -> f64 {
        lerp(self.from, self.to, smoothstep((t - self.t0) / self.len))
    }

    fn set(&mut self, to: f64, t: f64, jump: bool) {
        if to == self.to {
            return;
        }
        self.from = self.value(t);
        self.to = to;
        self.t0 = if jump { f64::NEG_INFINITY } else { t };
    }

    fn running(&self, t: f64) -> bool {
        t - self.t0 < self.len
    }
}

/// Numbers of the look that ease together to new ones, as [`Ease`] does one.
#[derive(Clone, Copy, Debug)]
struct Slide<const N: usize> {
    from: [f64; N],
    to: [f64; N],
    share: Ease,
}

impl<const N: usize> Slide<N> {
    fn at_rest(values: [f64; N], len: f64) -> Self {
        Self {
            from: values,
            to: values,
            share: Ease::at_rest(1.0, len),
        }
    }

    fn values(&self, t: f64) -> [f64; N] {
        let k = self.share.value(t);
        std::array::from_fn(|i| lerp(self.from[i], self.to[i], k))
    }

    fn set(&mut self, to: [f64; N], t: f64, jump: bool) {
        *self = Self {
            from: self.values(t),
            to,
            share: Ease {
                from: 0.0,
                t0: if jump { f64::NEG_INFINITY } else { t },
                ..self.share
            },
        };
    }

    fn running(&self, t: f64) -> bool {
        self.share.running(t)
    }
}

/// How long a thing worn takes to shrink away, then the one that takes its place to grow, and how
/// far that one overshoots.
const SHRINKS: f64 = 0.14;
const GROWS: f64 = 0.36;
const GROWS_S: f64 = 1.6;

/// A thing that is put on or taken off: the old one shrinks away, then the new one grows.
#[derive(Clone, Copy, Debug)]
struct Worn<T> {
    was: T,
    is: T,
    t0: f64,
}

impl<T: Copy> Worn<T> {
    fn at_rest(is: T) -> Self {
        Self {
            was: is,
            is,
            t0: f64::NEG_INFINITY,
        }
    }

    fn set(&mut self, is: T, t: f64, jump: bool) {
        *self = Self {
            was: self.is,
            is,
            t0: if jump { f64::NEG_INFINITY } else { t },
        };
    }

    /// What is worn at `t`, and how large it is, 1 at rest.
    fn at(&self, t: f64) -> (T, f64) {
        let d = t - self.t0;
        if d < SHRINKS {
            (self.was, 1.0 - smoothstep(d / SHRINKS))
        } else {
            (self.is, out_back((d - SHRINKS) / GROWS, GROWS_S))
        }
    }

    fn running(&self, t: f64) -> bool {
        t - self.t0 < SHRINKS + GROWS
    }
}

/// What is on the head trails its moves: a spring behind the head's tilt and one behind its hop.
/// It is on until it settles, and starts again from rest after a while with no frame.
#[derive(Clone, Copy, Debug)]
struct Spring {
    t: f64,
    tilt: [f64; 2],
    hop: [f64; 2],
    on: bool,
}

impl Spring {
    const REST: Self = Self {
        t: f64::NEG_INFINITY,
        tilt: [0.0; 2],
        hop: [0.0; 2],
        on: false,
    };

    /// How far it is behind at `t`, the head tilted by `tilt` degrees and thrown by `hop`: in
    /// degrees, and in units. `loose` is stiffer over 1.
    fn trail(&mut self, t: f64, tilt: f64, hop: f64, loose: f64) -> [f64; 2] {
        const STEP: f64 = 1.0 / 120.0;
        if t - self.t > 0.25 {
            *self = Self {
                t,
                tilt: [tilt, 0.0],
                hop: [hop, 0.0],
                on: false,
            };
        }
        let steps = ((t - self.t) / STEP + 0.5).floor();
        if steps > 0.0 {
            let follow = |[at, speed]: &mut [f64; 2], to: f64, stiff: f64, damped: f64| {
                *speed += (stiff * (to - *at) - damped * *speed) * STEP;
                *at += *speed * STEP;
            };
            for _ in 0..(steps as usize).min(30) {
                follow(&mut self.tilt, tilt, 230.0 * loose, 12.0);
                follow(&mut self.hop, hop, 300.0, 13.0);
            }
            self.t = t;
        }
        let ([a, va], [b, vb]) = (self.tilt, self.hop);
        self.on =
            (tilt - a).abs() + va.abs() * 0.05 > 0.12 || (hop - b).abs() + vb.abs() * 0.05 > 0.02;
        match self.on {
            true => [(a - tilt).clamp(-20.0, 20.0), (hop - b).clamp(-1.2, 1.6)],
            false => [0.0; 2],
        }
    }
}

/// The eyes of a look, as the numbers every expression's are drawn with: width, height, gap, place,
/// how much larger the right one is, how far the upper lid hangs (a share of what the expression
/// leaves open) and its slope, how square, how almond, how glossy, lashes, a coloured iris, and how
/// much its slope goes away with a lid that lifts.
type EyeLook = [f64; 13];

/// Where in it is how far apart they are, how far the lid hangs, and the lashes.
const GAP: usize = 2;
const LID: usize = 5;
const LASHES: usize = 10;

fn eye_look(eyes: Eyes) -> EyeLook {
    match eyes {
        Eyes::Round => [1., 1., 1., 0., 0., 0., 0., 0., 0., 0., 0., 0., 0.],
        Eyes::Tall => [0.72, 1.2, 0.95, -0.3, 0., 0., 0., 0., 0., 0., 0., 0., 0.],
        Eyes::Dots => [0.6, 0.6, 0.98, 0.2, 0., 0., 0., 0., 0., 0., 0., 0., 0.],
        Eyes::Glossy => [1.09, 1.09, 1.04, 0., 0., 0., 0., 0., 0., 1., 0., 0., 0.],
        Eyes::CloseSet => [0.8, 0.98, 0.66, 0., 0., 0., 0., 0., 0., 0., 0., 0., 0.],
        Eyes::WideSet => [0.74, 0.74, 1.32, 0.9, 0., 0., 0., 0., 0., 0., 0., 0., 0.],
        Eyes::Sleepy => [1.06, 1.02, 1.02, 0.3, 0., 0.36, 0.1, 0., 0., 0., 0., 0., 0.],
        Eyes::Almond => [1., 1., 1.02, 0., 0., 0., 0., 0., 1., 0., 0., 0., 0.],
        Eyes::Square => [0.86, 0.84, 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 0.],
        Eyes::Lashes => [0.94, 0.98, 0.97, 0.1, 0., 0., 0., 0., 0., 0., 1., 0., 0.],
        Eyes::Iris => [1.06, 1.06, 1.02, 0., 0., 0., 0., 0., 0., 0., 0., 1., 0.],
        Eyes::Mismatched => [0.86, 0.86, 1., 0., 0.33, 0., 0., 0., 0., 0., 0., 0., 0.],
        Eyes::FarSighted => [
            1.08, 0.94, 1.04, 0., 0., 0.27, 0.13, 0., 0.5, 0., 0., 0., 1.,
        ],
        Eyes::Calm => [0.78, 1.14, 0.98, -0.1, 0., 0.3, 0., 0., 0., 0., 0., 0., 0.],
        Eyes::Half => [0.96, 0.96, 1., 0.2, 0., 0.5, 0., 0., 0., 0., 0., 0., 0.],
    }
}

/// Those of a new face, how far apart they are and their lashes with them.
fn redrawn_eyes(style: &Style) -> EyeLook {
    let mut look = match style.eyes {
        Eyes::Round => [0.9, 0.92, 1., 0., 0., 0.17, 0., 0., 0., 0., 0., 0., 0.],
        eyes => eye_look(eyes),
    };
    look[GAP] *= match style.spacing {
        Spacing::Close => 0.88,
        Spacing::Normal => 1.0,
        Spacing::Wide => 1.12,
    };
    look[LASHES] = if style.lashes { 1.0 } else { 0.0 };
    look
}

/// How much of a hanging lid an expression keeps: it lifts in those that look at the user, which
/// must stay told.
fn hangs(eyes: Eyes, expression: Expression) -> f64 {
    // Narrowed by habit, wide open to ask.
    if eyes == Eyes::FarSighted {
        return match expression {
            Expression::Asking => 0.1,
            Expression::Unread => 0.35,
            Expression::Done => 0.4,
            Expression::Error => 0.2,
            Expression::Blocked => 0.08,
            _ => 1.0,
        };
    }
    match expression {
        Expression::Asking => 0.3,
        Expression::Unread => 0.45,
        Expression::Done => 0.6,
        Expression::Error => 0.7,
        _ => 1.0,
    }
}

/// How far what is on the head stands up (1) or droops (-1).
fn perks(expression: Expression) -> f64 {
    match expression {
        Expression::Asking => 1.0,
        Expression::Unread => 0.8,
        Expression::Done => 0.6,
        Expression::Awake | Expression::Busy | Expression::Waiting => 0.1,
        Expression::Loading => 0.0,
        Expression::Blocked => -0.4,
        Expression::Asleep | Expression::Error => -0.8,
        Expression::Offline => -1.0,
    }
}

/// How long the temper's posture, what is on the head and a hanging lid take to follow a change.
const POSTURE_IN: f64 = 0.6;
const PERK_IN: f64 = 0.5;
const HANG_IN: f64 = 0.4;

/// The head's outline and where its eyes sit, mixed as a whole when the head changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Shape {
    pub points: [P; HEAD_POINTS],
    pub eyes_y: f64,
    spread: f64,
    pub mouth_y: f64,
    pub base: f64,
}

impl Shape {
    fn of(head: Head, redrawn: bool) -> Self {
        let def = match redrawn {
            true => composed::redrawn_head(head),
            false => head_def(head),
        };
        Self {
            points: def.outline(),
            eyes_y: def.eyes_y,
            spread: def.spread,
            mouth_y: def.mouth_y,
            base: def.base,
        }
    }

    fn mix(&self, other: &Self, k: f64) -> Self {
        Self {
            points: mix_points(&self.points, &other.points, k),
            eyes_y: lerp(self.eyes_y, other.eyes_y, k),
            spread: lerp(self.spread, other.spread, k),
            mouth_y: lerp(self.mouth_y, other.mouth_y, k),
            base: lerp(self.base, other.base, k),
        }
    }

    /// The segments of its outline that `axis` crosses at `at`, each with the other coordinate
    /// there.
    fn crossed(&self, axis: usize, at: f64) -> impl Iterator<Item = f64> {
        (0..HEAD_POINTS).filter_map(move |i| {
            let (a, b) = (self.points[i], self.points[(i + 1) % HEAD_POINTS]);
            ((a[axis] - at) * (b[axis] - at) <= 0.0 && a[axis] != b[axis]).then(|| {
                let k = (at - a[axis]) / (b[axis] - a[axis]);
                lerp(a[1 - axis], b[1 - axis], k)
            })
        })
    }

    /// The y of its upper edge at `x`.
    pub(crate) fn top_at(&self, x: f64) -> f64 {
        self.crossed(0, x).fold(f64::INFINITY, f64::min)
    }

    /// The y of its lower edge at `x`, if it has one there.
    pub(crate) fn chin_at(&self, x: f64) -> Option<f64> {
        self.crossed(0, x).reduce(f64::max)
    }

    /// Its half width at `y`.
    pub(crate) fn half_at(&self, y: f64) -> f64 {
        self.crossed(1, y).fold(0.0, |w, x| w.max((x - 16.0).abs()))
    }
}

/// A value that eases to a new one from wherever it was: a head that morphs, a colour that
/// changes. They move as the window's palette does when the theme changes (the kit's
/// [`COVER`], on its ease-out), so a colour that follows the
/// theme moves with it, never behind. The kit's `Motion` holds one number on the executor's
/// clock; a face's life is a pure function of its own seconds, which its tests drive, so it
/// takes the kit's duration and curve and not the struct. It replaces the prototype's 0.4 s
/// smoothstep.
#[derive(Clone, Copy, Debug)]
struct Tween<T> {
    from: T,
    to: T,
    t0: f64,
}

impl<T: Copy> Tween<T> {
    fn at_rest(value: T) -> Self {
        Self {
            from: value,
            to: value,
            t0: f64::NEG_INFINITY,
        }
    }

    /// How far it is at `t`, eased, 0 to 1.
    fn share(&self, t: f64) -> f64 {
        f64::from(ease_out_cubic(
            clamp01((t - self.t0) / COVER.as_secs_f64()) as f32
        ))
    }

    fn running(&self, t: f64) -> bool {
        t - self.t0 < COVER.as_secs_f64()
    }
}

#[derive(Clone, Copy, Debug)]
struct Blink {
    next: f64,
    start: f64,
    double: bool,
    /// Which eye (0 the left one) blinks `lag` seconds after the other.
    late: usize,
    lag: f64,
}

/// One blink's lid, `d` seconds after it began.
fn one_blink(d: f64) -> f64 {
    if d < 0.0 {
        0.0
    } else if d < BLINK_CLOSE {
        in_cubic(d / BLINK_CLOSE)
    } else if d < BLINK_CLOSE + BLINK_HOLD {
        1.0
    } else if d < ONE_BLINK {
        1.0 - out_cubic((d - BLINK_CLOSE - BLINK_HOLD) / BLINK_OPEN)
    } else {
        0.0
    }
}

const ONE_BLINK: f64 = BLINK_CLOSE + BLINK_HOLD + BLINK_OPEN;

impl Blink {
    /// The lid of each eye at `t`.
    fn lids(&self, t: f64) -> [f64; 2] {
        let lid = |d: f64| {
            let second = if self.double {
                one_blink(d - (ONE_BLINK + BLINK_DOUBLE_GAP))
            } else {
                0.0
            };
            one_blink(d).max(second)
        };
        let d = t - self.start;
        let mut lids = [lid(d); 2];
        lids[self.late] = lid(d - self.lag);
        lids
    }

    fn running(&self, t: f64) -> bool {
        let second = if self.double {
            BLINK_DOUBLE_GAP + ONE_BLINK
        } else {
            0.0
        };
        t - self.start < ONE_BLINK + second + self.lag
    }
}

/// Where the eyes look and where the head follows: a saccade, then the head after it.
#[derive(Clone, Copy, Debug)]
struct Gaze {
    from: [f64; 2],
    to: [f64; 2],
    head_from: [f64; 2],
    t0: f64,
}

impl Gaze {
    fn eyes(&self, t: f64) -> [f64; 2] {
        let k = out_back((t - self.t0) / SACCADE, SACCADE_S);
        [0, 1].map(|i| lerp(self.from[i], self.to[i], k))
    }

    fn head(&self, t: f64) -> [f64; 2] {
        let k = smoothstep((t - self.t0 - HEAD_FOLLOW_DELAY) / HEAD_FOLLOW);
        [0, 1].map(|i| lerp(self.head_from[i], self.to[i], k))
    }

    /// Looks at `to` from where the eyes are.
    fn retarget(&mut self, to: [f64; 2], t: f64) {
        self.head_from = self.head(t);
        self.from = self.eyes(t);
        self.to = to;
        self.t0 = t;
    }
}

/// How long the start of a change moves at the most, but done's: blocked's fume.
const STARTS: f64 = FUME_TREMBLE_TO + FUME_POP_RISE + FUME_POP_FALL;

/// How long a glance moves: the head arrives after the eyes.
const GLANCE: f64 = HEAD_FOLLOW_DELAY + HEAD_FOLLOW;

/// What a size changes of a life: the outlines of its eyes and its mouth, tuned for it, and what
/// trails its moves, which are wider on a small one. What the
/// face does, and when, is the same at every size.
#[derive(Clone, Debug)]
struct Tuned {
    size: FaceSize,
    detail: Detail,
    from: (Forms, Mouth),
    to: (Forms, Mouth),
    mouth_now: Mouth,
    spring: Spring,
}

/// What a face is, over time.
#[derive(Clone, Debug)]
pub struct Life {
    rand: Rng,
    size: FaceSize,
    detail: Detail,
    state: Expression,
    prev: Expression,
    from: Target,
    to: Target,
    /// The mouth as it was last drawn, which a change starts from.
    mouth_now: Mouth,
    /// The other sizes it is drawn at ([`Life::tune`]).
    others: Vec<Tuned>,
    t0: f64,
    len: f64,
    /// Until when the last change moves.
    busy_till: f64,
    blink: Blink,
    /// Asking's glance, and when it glances next.
    gaze: Gaze,
    glance_at: f64,
    acts: Acts,
    playing: Option<Playing>,
    act_at: f64,
    opening: Option<Act>,
    /// How far and to which side the start of this change goes: never quite the same.
    start: Option<(f64, f64)>,
    /// When the expression began: for an unread message, when it came, which may be before the
    /// face was drawn.
    since: f64,
    head: Tween<Shape>,
    head_now: Head,
    colour: Tween<[f64; 3]>,
    /// The mouth's share, 0 (none) to 1, eased when it is turned on or off.
    mouth: Ease,
    /// Done's share of the face (its squint and nod), eased in on entering done and out on
    /// leaving it, and when done began.
    done: Ease,
    done_t0: f64,
    tired: Ease,
    /// What tells it from another, and each part of it as it eases in.
    style: Style,
    eyes: Slide<13>,
    top: Worn<Top>,
    mark: Worn<Mark>,
    /// How it is set in its box for what it wears ([`worn::fit`]).
    fit: Slide<2>,
    postures: [Slide<KEYS>; 2],
    perk: Ease,
    hang: Ease,
    spring: Spring,
    /// What it wears is a little stiffer or looser from one face to the next.
    loose: f64,
    /// The state said, which a reaction plays over, when it began, and until when the reaction
    /// plays.
    said: Expression,
    said_since: f64,
    reacts_till: Option<f64>,
    /// It does only what it is given ([`Life::quieten`]).
    told: bool,
    /// What a new face alone has; none on a face of today's drawing.
    new: Option<New>,
}

/// What a new face has beside today's: what it wears, and how much its eyes are asking's.
#[derive(Clone, Copy, Debug)]
struct New {
    hair: Worn<Hair>,
    ink: Slide<3>,
    glasses: Worn<Glasses>,
    beard: Worn<Beard>,
    outfit: Worn<Outfit>,
    brows: Ease,
    asks: Ease,
}

impl New {
    fn at_rest(state: Expression) -> Self {
        Self {
            hair: Worn::at_rest(Hair::None),
            ink: Slide::at_rest(hair_ink(HairColour::default()), VARIANT),
            glasses: Worn::at_rest(Glasses::None),
            beard: Worn::at_rest(Beard::None),
            outfit: Worn::at_rest(Outfit::None),
            brows: Ease::at_rest(0.0, VARIANT),
            asks: Ease::at_rest(asks(state), VARIANT),
        }
    }

    /// Puts on what `style` has and `was` had not.
    fn wear(&mut self, was: &Style, style: &Style, t: f64, jump: bool) {
        fn put<T: Copy + PartialEq>(worn: &mut Worn<T>, was: T, is: T, t: f64, jump: bool) {
            if was != is {
                worn.set(is, t, jump);
            }
        }
        put(&mut self.hair, was.hair, style.hair, t, jump);
        put(&mut self.glasses, was.glasses, style.glasses, t, jump);
        put(&mut self.beard, was.beard, style.beard, t, jump);
        put(&mut self.outfit, was.outfit, style.outfit, t, jump);
        self.brows.set(if style.brows { 1.0 } else { 0.0 }, t, jump);
        if was.hair_colour != style.hair_colour {
            self.ink.set(hair_ink(style.hair_colour), t, jump);
        }
    }

    fn running(&self, t: f64) -> bool {
        self.hair.running(t)
            || self.glasses.running(t)
            || self.beard.running(t)
            || self.outfit.running(t)
            || self.ink.running(t)
            || self.brows.running(t)
            || self.asks.running(t)
    }

    /// What it wears at `t`, or at rest when `still`.
    fn dress(&self, t: f64, still: bool) -> Dress {
        fn at<T: Copy>(worn: &Worn<T>, t: f64, still: bool) -> (T, f64) {
            if still { (worn.is, 1.0) } else { worn.at(t) }
        }
        Dress {
            hair: at(&self.hair, t, still),
            ink: if still {
                self.ink.to
            } else {
                self.ink.values(t)
            },
            glasses: at(&self.glasses, t, still),
            beard: at(&self.beard, t, still),
            outfit: at(&self.outfit, t, still),
            brows: if still {
                self.brows.to
            } else {
                self.brows.value(t)
            },
        }
    }
}

/// How much of asking's eyes an expression has.
fn asks(state: Expression) -> f64 {
    if state == Expression::Asking {
        1.0
    } else {
        0.0
    }
}

/// What a face's drawing is built from at one time: two equal sketches build the same drawing,
/// so a face whose sketch did not change keeps the drawing it has.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sketch {
    pose: Pose,
    eye: EyeShape,
    blink: [f64; 2],
    shape: Shape,
    rgb: Rgb,
    /// The mouth, and its share, while it shows or its mark or its beard follows it.
    mouth: Option<(Mouth, f64)>,
    eyes: EyeLook,
    /// How much of done's face it has.
    done: f64,
    /// How far the upper lids hang.
    hang: f64,
    /// What is on the head, how far it trails and is thrown up, and how far it stands up.
    top: (Top, f64),
    trail: [f64; 2],
    perk: f64,
    mark: (Mark, f64),
    dress: Option<Dress>,
    fit: [f64; 2],
}

impl Sketch {
    /// The same, `up` as far from `rest` in what lifts, sinks or stretches the face, and `aside` as
    /// far in what sways it: a hop that is lower, a tilt that is less.
    pub(crate) fn nearer(&self, rest: &Self, [up, aside]: [f64; 2]) -> Self {
        let mut out = *self;
        for (key, k) in [
            (Key::Bob, up),
            (Key::Pitch, up),
            (Key::Sx, up),
            (Key::Sy, up),
            (Key::Hx, aside),
            (Key::Roll, aside),
        ] {
            let i = key as usize;
            out.pose[i] = lerp(rest.pose[i], self.pose[i], k);
        }
        out.trail = [self.trail[0] * aside, self.trail[1] * up];
        out
    }

    /// The same, its head turned aside by `yaw`, from -1 to 1, for the tests.
    #[cfg(test)]
    pub(crate) fn turned(&self, yaw: f64) -> Self {
        let mut out = *self;
        out.pose[Key::Yaw as usize] = yaw;
        out
    }

    /// Its numbers that move, for the tests: each group apart, a pose, the lids, the mouth and what
    /// trails.
    #[cfg(test)]
    pub(crate) fn numbers(&self) -> [Vec<f64>; 4] {
        let mouth = self.mouth.iter().flat_map(|(mouth, _)| mouth.points);
        [
            self.pose.to_vec(),
            self.blink.to_vec(),
            mouth.flatten().collect(),
            self.trail.to_vec(),
        ]
    }
}

/// What the face is drawn as at one time: outlines in the 32-unit square of the head, before the
/// head's transform, which [`Drawing::place`] applies.
#[derive(Clone, Debug, Default)]
pub struct Drawing {
    pub head: Vec<P>,
    /// The head's colour, 0–255 sRGB, and the opacity of the whole face.
    pub rgb: [f64; 3],
    pub alpha: f64,
    /// Each eye as filled and stroked, its colour (white, or the ink of one that is dark), and its
    /// glints with their white's opacity (none once faded out) and their eye.
    pub eyes: [Vec<P>; 2],
    pub eye_rgb: [Rgb; 2],
    pub glints: Vec<(Vec<P>, f64, usize)>,
    /// What the lids leave of each eye, inside its stroke: what a glint is fitted to.
    pub visible: [Vec<P>; 2],
    /// The mouth as filled and stroked, empty when there is none, and its ink's opacity.
    pub mouth: Vec<P>,
    pub mouth_alpha: f64,
    /// What is on the head, behind it; its mark and what is on it, over it; and with each eye, what
    /// is under it (a brow, lashes, its lids) and in it (a pupil, an iris); then what is over the
    /// eyes and the mouth (a hat's brim, the rims of glasses). None on a face of before that wears
    /// nothing.
    pub back: Vec<Fill>,
    pub over: Vec<Fill>,
    pub front: Vec<Fill>,
    pub under: [Vec<Fill>; 2],
    pub within: [Vec<Fill>; 2],
    /// The blink's lid, for the tests.
    pub blink: f64,
    translate: [f64; 2],
    roll: f64,
    scale: [f64; 2],
    base: f64,
    fit: [f64; 2],
}

/// One thing to fill, even-odd, before the face's own opacity.
#[derive(Clone, Debug, PartialEq)]
pub struct Layer<'a> {
    /// What it is: `head`, `eye`, `glint`, `mouth`; `back`, `over`, `under`, `within` and `front` for
    /// what is worn.
    pub part: &'static str,
    pub outlines: Vec<&'a [P]>,
    pub rgb: Rgb,
    pub alpha: f64,
}

impl Drawing {
    /// Whether anything is drawn beside the head, the eyes and the mouth: the lids of a new face are.
    pub fn wears(&self) -> bool {
        let eyes = self.under.iter().chain(&self.within);
        let mut fills = eyes.chain([&self.back, &self.over, &self.front]);
        fills.any(|fills| !fills.is_empty())
    }

    /// Whether it is to be dimmed as a whole, once drawn: it lets what is behind it show, and its
    /// layers cover one another. The features of one that wears nothing are cut out of its head
    /// instead ([`Drawing::ground`]).
    pub fn dims_whole(&self) -> bool {
        self.alpha < 1.0 && self.wears()
    }

    /// Everything to fill, back to front.
    pub fn layers(&self) -> Vec<Layer<'_>> {
        fn put<'a>(out: &mut Vec<Layer<'a>>, part: &'static str, fills: &'a [Fill]) {
            out.extend(fills.iter().map(|fill| Layer {
                part,
                outlines: vec![&fill.points[..]],
                rgb: fill.rgb,
                alpha: fill.alpha,
            }));
        }
        let mut out = Vec::new();
        put(&mut out, "back", &self.back);
        out.push(Layer {
            part: "head",
            outlines: self.ground(),
            rgb: self.rgb,
            alpha: 1.0,
        });
        put(&mut out, "over", &self.over);
        for (slot, eye) in self.eyes.iter().enumerate() {
            put(&mut out, "under", &self.under[slot]);
            out.push(Layer {
                part: "eye",
                outlines: vec![&eye[..]],
                rgb: self.eye_rgb[slot],
                alpha: 1.0,
            });
            put(&mut out, "within", &self.within[slot]);
        }
        out.extend(self.glints.iter().map(|(glint, share, _)| Layer {
            part: "glint",
            outlines: vec![&glint[..]],
            rgb: [255.0; 3],
            alpha: *share,
        }));
        if !self.mouth.is_empty() {
            let (rgb, alpha) = self.mouth_ink();
            out.push(Layer {
                part: "mouth",
                outlines: vec![&self.mouth[..]],
                rgb,
                alpha,
            });
        }
        put(&mut out, "front", &self.front);
        out
    }

    /// How far past each edge of its box ([`VIEW`]) it goes, in units, less than 0 within: the
    /// top, the bottom, the left and the right.
    pub(crate) fn past(&self) -> [f64; 4] {
        let [left, top, side] = VIEW;
        let layers = self.layers();
        let points = layers.iter().flat_map(|layer| &layer.outlines);
        let points = points.flat_map(|outline| outline.iter());
        points.fold([f64::NEG_INFINITY; 4], |past, &p| {
            let [x, y] = self.place(p);
            let here = [top - y, y - top - side, left - x, x - left - side];
            std::array::from_fn(|i| past[i].max(here[i]))
        })
    }

    /// How far the head is tilted, in degrees.
    pub fn tilt(&self) -> f64 {
        self.roll
    }

    /// How the head is moved, scaled and tilted, for the tests.
    #[cfg(test)]
    pub(crate) fn moved(&self) -> ([f64; 2], f64, [f64; 2]) {
        (self.translate, self.roll, self.scale)
    }

    /// The head as it is filled, even-odd: whole, or, of a face that lets what is behind it show,
    /// with its eyes and its mouth cut out of it, so that they are as dim as it is and not dimmer.
    pub fn ground(&self) -> Vec<&[P]> {
        let mut outlines = vec![&self.head[..]];
        if self.alpha < 1.0 && !self.wears() {
            outlines.extend(self.eyes.iter().map(|eye| &eye[..]));
            outlines.extend((!self.mouth.is_empty()).then_some(&self.mouth[..]));
        }
        outlines
    }

    /// The mouth's colour and opacity: over a head cut out under it, its ink is mixed with the
    /// head's colour.
    pub fn mouth_ink(&self) -> (Rgb, f64) {
        if self.alpha < 1.0 && !self.wears() {
            let mixed = [0, 1, 2].map(|i| lerp(self.rgb[i], EYE_INK[i], self.mouth_alpha));
            (mixed, 1.0)
        } else {
            (EYE_INK, self.mouth_alpha)
        }
    }

    /// A point of the head's square where it is drawn: scaled and tilted about the base, moved, and
    /// set in the box with what is worn.
    pub fn place(&self, [x, y]: P) -> P {
        let (cx, cy) = (16.0, self.base);
        let (x, y) = ((x - cx) * self.scale[0], (y - cy) * self.scale[1]);
        let (s, c) = self.roll.to_radians().sin_cos();
        let (x, y) = (
            cx + x * c - y * s + self.translate[0],
            cy + x * s + y * c + self.translate[1],
        );
        let [size, lower] = self.fit;
        if size == 1.0 {
            return [x, y + lower];
        }
        let bottom = VIEW[1] + VIEW[2];
        [cx + (x - cx) * size, bottom + (y - bottom) * size + lower]
    }
}

/// The 0–255 sRGB of a colour.
pub type Rgb = [f64; 3];

/// A seed for a face from its name: the same face, the same life.
pub fn seed_of(name: &str) -> u32 {
    name.bytes().fold(0x811c_9dc5_u32, |h, b| {
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    })
}

impl Life {
    /// The life of a whole look, there at once: a new face, or one of the three sailors, drawn as
    /// they were.
    pub fn of(
        seed: u32,
        state: Expression,
        (head, rgb): (Head, Rgb),
        mouth: bool,
        style: Style,
        size: FaceSize,
    ) -> Self {
        let mut life = Self::new(seed, state, head, rgb, size);
        if !head.is_a_sailors() {
            life = life.redrawn();
        }
        life.set_mouth(mouth, 0.0, true);
        life.set_style(style, 0.0, true);
        life
    }

    /// The same life, drawn as the new faces are.
    fn redrawn(mut self) -> Self {
        self.new = Some(New::at_rest(self.state));
        self.to = target(self.state, &self.detail, true);
        self.from = self.to;
        self.mouth_now = self.to.mouth;
        self.head = Tween::at_rest(Shape::of(self.head_now, true));
        self.eyes = Slide::at_rest(redrawn_eyes(&self.style), VARIANT);
        self.refit(0.0, true);
        self
    }

    /// A face of today's drawing, the phone's until #2717.
    pub fn new(seed: u32, state: Expression, head: Head, rgb: Rgb, size: FaceSize) -> Self {
        let d = detail(size);
        let mut rand = Rng::new(seed);
        let first = target(state, &d, false);
        let next = if expression_def(state).blink.is_some() {
            rand.within([0.4, 3.0])
        } else {
            f64::INFINITY
        };
        let mut life = Self {
            rand,
            size,
            detail: d,
            state,
            prev: state,
            from: first,
            to: first,
            mouth_now: first.mouth,
            others: Vec::new(),
            t0: -100.0,
            len: 0.001,
            busy_till: 0.0,
            blink: Blink {
                next,
                start: -10.0,
                double: false,
                late: 1,
                lag: 0.0,
            },
            gaze: Gaze {
                from: [0.0; 2],
                to: [0.0; 2],
                head_from: [0.0; 2],
                t0: -10.0,
            },
            glance_at: 0.0,
            acts: Acts::new(),
            playing: None,
            act_at: f64::INFINITY,
            opening: None,
            start: None,
            since: 0.0,
            head: Tween::at_rest(Shape::of(head, false)),
            head_now: head,
            colour: Tween::at_rest(rgb),
            mouth: Ease::at_rest(0.0, VARIANT),
            done: Ease::at_rest(if state == Expression::Done { 1.0 } else { 0.0 }, VARIANT),
            done_t0: -100.0,
            tired: Ease::at_rest(0.0, TIRED_IN),
            style: Style::default(),
            eyes: Slide::at_rest(eye_look(Eyes::Round), VARIANT),
            top: Worn::at_rest(Top::None),
            mark: Worn::at_rest(Mark::None),
            fit: Slide::at_rest(worn::fit(Top::None, Mark::None, head), SHRINKS + GROWS),
            postures: temper::postures(None).map(|p| Slide::at_rest(p, POSTURE_IN)),
            perk: Ease::at_rest(perks(state), PERK_IN),
            hang: Ease::at_rest(hangs(Eyes::Round, state), HANG_IN),
            spring: Spring::REST,
            // Of a generator of its own: what a face wears changes none of its acts.
            loose: Rng::new(seed ^ 0x6c6f_6f73).within([0.8, 1.25]),
            said: state,
            said_since: 0.0,
            reacts_till: None,
            told: false,
            new: None,
        };
        life.begin(0.0, true);
        life
    }

    /// The expression's life from `t`: its first act and its glances drawn anew.
    fn begin(&mut self, t: f64, first: bool) {
        let r = &mut self.rand;
        self.gaze = Gaze {
            from: [0.0; 2],
            to: [0.0; 2],
            head_from: [0.0; 2],
            // Long settled: a fresh gaze is at rest where it is.
            t0: t - 10.0,
        };
        self.glance_at = t + r.within(GLANCE_EVERY);
        self.playing = None;
        self.acts.changed();
        self.since = t;
        // Asking's start is always the same.
        self.start = (self.state != Expression::Asking).then(|| {
            let size = r.within([0.75, 1.2]);
            (size, if r.next() < 0.5 { -1.0 } else { 1.0 })
        });
        self.opening = None;
        self.act_at = match expression_def(self.state).life {
            Some(life) if first => t + r.within([0.3, life.every[1]]),
            Some(life) => {
                self.opening = life.start;
                let more = match life.start {
                    Some(_) => 0.1,
                    None => (life.every[1] * 0.6).min(1.6),
                };
                t + self.len + life.first + r.within([0.0, more])
            }
            None => f64::INFINITY,
        };
    }

    /// Draws it at `size` from here on: one life is drawn at each size its faces have, one after
    /// the other at the same time.
    pub fn tune(&mut self, size: FaceSize) {
        if size == self.size {
            return;
        }
        let next = match self.others.iter().position(|other| other.size == size) {
            Some(at) => self.others.swap_remove(at),
            None => {
                let detail = detail(size);
                let [from, to] =
                    [self.prev, self.state].map(|e| target(e, &detail, self.new.is_some()));
                Tuned {
                    size,
                    detail,
                    from: (from.eye, from.mouth),
                    to: (to.eye, to.mouth),
                    mouth_now: to.mouth,
                    spring: Spring::REST,
                }
            }
        };
        self.others.push(Tuned {
            size: self.size,
            detail: self.detail,
            from: (self.from.eye, self.from.mouth),
            to: (self.to.eye, self.to.mouth),
            mouth_now: self.mouth_now,
            spring: self.spring,
        });
        (self.size, self.detail) = (next.size, next.detail);
        (self.from.eye, self.from.mouth) = next.from;
        (self.to.eye, self.to.mouth) = next.to;
        self.mouth_now = next.mouth_now;
        self.spring = next.spring;
    }

    /// What it shows now: the state said, or the reaction that plays over it.
    pub fn shows(&self) -> Expression {
        self.state
    }

    /// The state said is `state`, since `since` (which only an unread message's face reads). A
    /// reaction that plays holds it back, but asking and what stops the bot are shown at once.
    /// `jump` (reduced motion) is there at once.
    pub fn say(&mut self, state: Expression, since: f64, t: f64, jump: bool) {
        let same = state == self.said;
        self.said = state;
        if state == Expression::Unread && since != self.said_since {
            self.said_since = since;
            if self.state == state {
                self.since = since;
            }
        }
        if same {
            return;
        }
        let at_once = matches!(
            state,
            Expression::Asking | Expression::Offline | Expression::Loading
        );
        if self.reacts_till.is_some_and(|till| t < till) && !at_once {
            return;
        }
        self.reacts_till = None;
        self.set(state, t, jump);
    }

    /// Something of the bot's went well ([`Expression::Done`]) or wrong ([`Expression::Error`]): a
    /// few seconds of it over its state, never over asking, nor a bot that is off.
    pub fn react(&mut self, kind: Expression, t: f64, jump: bool) {
        if matches!(self.said, Expression::Asking | Expression::Offline) {
            return;
        }
        self.set(kind, t, jump);
        let plays = match kind {
            Expression::Done => DONE_PLAYS,
            _ => ERROR_PLAYS,
        };
        self.reacts_till = Some(t + plays);
    }

    /// A reaction that is over leaves the state it played over.
    pub fn settle(&mut self, t: f64, jump: bool) {
        if self.reacts_till.is_some_and(|till| t >= till) {
            self.reacts_till = None;
            self.set(self.said, t, jump);
        }
    }

    /// Changes to `state` at `t`, from what is on screen.
    fn set(&mut self, state: Expression, t: f64, jump: bool) {
        if state == self.state {
            return;
        }
        if !jump {
            let now = self.now(t);
            self.from = Target {
                pose: now.pose,
                eye: now.eye,
                mouth: self.mouth_now,
            };
            for other in &mut self.others {
                let eye = mix_forms(&other.from.0, &other.to.0, now.ko);
                other.from = (eye, other.mouth_now);
            }
        }
        self.prev = self.state;
        self.state = state;
        self.to = target(state, &self.detail, self.new.is_some());
        for other in &mut self.others {
            let to = target(state, &other.detail, self.new.is_some());
            other.to = (to.eye, to.mouth);
        }
        self.t0 = if jump { -100.0 } else { t };
        self.len = change_length(self.prev, state);
        self.begin(t, false);
        if state == Expression::Unread {
            self.since = self.said_since;
        }
        self.blink.next = if expression_def(state).blink.is_some() {
            t + self.rand.within([0.5, 1.8])
        } else {
            f64::INFINITY
        };
        let done = state == Expression::Done;
        if done {
            self.done_t0 = if jump { -100.0 } else { t };
        }
        self.done.set(if done { 1.0 } else { 0.0 }, t, jump);
        // Done's nod outlasts its hop; no other start is as long.
        let start = if done { START } else { STARTS };
        self.busy_till = self.busy_till.max(t + self.len.max(start));
    }

    /// Turns the mouth on or off at `t`: it grows in and fades in, or out, while the eyes rise or
    /// sink; `jump` (reduced motion) is there at once.
    pub fn set_mouth(&mut self, on: bool, t: f64, jump: bool) {
        self.mouth.set(if on { 1.0 } else { 0.0 }, t, jump);
    }

    pub fn set_head(&mut self, head: Head, t: f64, jump: bool) {
        if head == self.head_now {
            return;
        }
        self.head_now = head;
        self.refit(t, jump);
        let now = self.head.from.mix(&self.head.to, self.head.share(t));
        self.head = Tween {
            from: now,
            to: Shape::of(head, self.new.is_some()),
            t0: if jump { f64::NEG_INFINITY } else { t },
        };
    }

    pub fn set_colour(&mut self, rgb: Rgb, t: f64, jump: bool) {
        if rgb == self.colour.to {
            return;
        }
        let k = self.colour.share(t);
        let now = [0, 1, 2].map(|i| lerp(self.colour.from[i], self.colour.to[i], k));
        self.colour = Tween {
            from: now,
            to: rgb,
            t0: if jump { f64::NEG_INFINITY } else { t },
        };
    }

    /// Gives it the eyes, the things worn and the temper of `style` at `t`: the eyes and the posture
    /// ease to the new ones; what it wore shrinks away, then what it wears grows. `jump` (reduced
    /// motion) is there at once.
    pub fn set_style(&mut self, style: Style, t: f64, jump: bool) {
        let was = std::mem::replace(&mut self.style, style);
        let eyes = match self.new {
            Some(_) => redrawn_eyes(&style),
            None => eye_look(style.eyes),
        };
        if eyes != self.eyes.to {
            self.eyes.set(eyes, t, jump);
        }
        if let Some(new) = &mut self.new {
            new.wear(&was, &style, t, jump);
        }
        if was.top != style.top {
            self.top.set(style.top, t, jump);
        }
        if was.mark != style.mark {
            self.mark.set(style.mark, t, jump);
        }
        self.refit(t, jump);
        if was.temper != style.temper {
            let to = temper::postures(style.temper);
            for (posture, to) in self.postures.iter_mut().zip(to) {
                posture.set(to, t, jump);
            }
        }
    }

    /// Sets it in its box for its head and what it wears.
    fn refit(&mut self, t: f64, jump: bool) {
        let Style { top, mark, .. } = self.style;
        let fit = match &self.new {
            Some(new) => {
                let head = Shape::of(self.head_now, true);
                redrawn::fit(top, mark, &new.dress(t, true), &head)
            }
            None => worn::fit(top, mark, self.head_now),
        };
        if fit != self.fit.to {
            self.fit.set(fit, t, jump);
        }
    }

    /// Whether its look is changing at `t`: the parts of its style, or what follows them.
    fn restyles(&self, t: f64) -> bool {
        self.eyes.running(t)
            || self.top.running(t)
            || self.mark.running(t)
            || self.fit.running(t)
            || self.new.is_some_and(|new| new.running(t))
            || self.postures.iter().any(|posture| posture.running(t))
            || (self.top.is != Top::None && self.perk.running(t))
            || (self.eyes.to[LID] > 0.0 && self.hang.running(t))
    }

    fn habit(&self) -> Habit {
        temper::habit(self.style.temper, self.state)
    }

    /// What its temper adds to its pose and its mouth at `t`.
    fn posture(&self, t: f64) -> Posture {
        match temper::place(self.state) {
            Some(at) => self.postures[at].values(t),
            None => [0.0; KEYS],
        }
    }

    /// How far the change under way is, 0 to 1.
    pub fn progress(&self, t: f64) -> f64 {
        clamp01((t - self.t0) / self.len)
    }

    /// How far the head's last change is, 0 to 1.
    pub fn head_progress(&self, t: f64) -> f64 {
        self.head.share(t)
    }

    /// Whether anything moves at `t` and needs the next frame. Nothing does between two acts, nor
    /// while a glance or a held part of an act holds.
    pub fn moving(&self, t: f64) -> bool {
        let acts = self.playing.as_ref().is_some_and(|act| {
            let d = (t - act.t0) * act.speed;
            act.score.moves.iter().any(|m| (m[0]..=m[1]).contains(&d))
        });
        acts || self.changing(t)
            || self.blink.running(t)
            || (self.glances() && t - self.gaze.t0 < GLANCE)
            || self.tired.running(t)
            || self.trails()
    }

    /// Whether a change is under way at `t`, which ends: of its expression, or of its look.
    pub fn changing(&self, t: f64) -> bool {
        t < self.busy_till
            || self.head.running(t)
            || self.colour.running(t)
            || self.mouth.running(t)
            || self.done.running(t)
            || self.restyles(t)
    }

    /// Whether what is on the head has not settled behind it.
    pub(crate) fn trails(&self) -> bool {
        self.top.is != Top::None && self.spring.on
    }

    /// Whether what moves at `t` is only an act of an expression that lasts, at rest or stuck: a
    /// slow one (a look aside, a breath), of which fewer frames are drawn. A blink, a change, what
    /// a bot at work does and the start of an unread message are quick, and so are asking's glance,
    /// a temper's quick acts and what trails the head.
    pub fn at_ease(&self, t: f64) -> bool {
        let quick = self
            .playing
            .as_ref()
            .is_some_and(|act| act.act.quick() && (t - act.t0) * act.speed < act.score.len);
        let lasts = match self.state {
            Expression::Awake
            | Expression::Asleep
            | Expression::Waiting
            | Expression::Blocked
            | Expression::Error => true,
            Expression::Unread => self.is_tired(t),
            _ => false,
        };
        lasts && !quick && !self.trails() && !self.blink.running(t) && !self.changing(t)
    }

    /// When the next event of a face at rest is due (a blink, an act or the next move of one, a
    /// glance, the end of a reaction), if it has one. With reduced motion only a reaction ends.
    pub fn next_event(&self, t: f64, still: bool) -> Option<f64> {
        let reacts = self.reacts_till.unwrap_or(f64::INFINITY);
        if still {
            return reacts.is_finite().then_some(reacts);
        }
        let moves = self.playing.iter().flat_map(|act| {
            let starts = act.score.moves.iter();
            starts.map(|m| act.t0 + m[0] / act.speed)
        });
        let glance = match self.glances() {
            true => self.glance_at,
            false => f64::INFINITY,
        };
        let tires = match self.state {
            Expression::Unread => self.since + TIRED_AFTER,
            _ => f64::INFINITY,
        };
        let next = moves
            .chain([tires])
            .filter(|at| *at > t)
            .fold(reacts, f64::min)
            .min(self.blink.next)
            .min(self.act_at)
            .min(glance);
        next.is_finite().then_some(next)
    }

    /// It is seen again after a while: its events start again from now, not all at once.
    pub fn wake(&mut self, t: f64) {
        let e = expression_def(self.state);
        let r = &mut self.rand;
        if let Some(life) = e.life
            && t > self.act_at
        {
            self.act_at = t + r.within([0.2, life.every[1]]);
        }
        if e.blink.is_some() && t > self.blink.next {
            self.blink.next = t + r.within([0.3, 3.0]);
        }
        if t > self.glance_at {
            self.glance_at = t + r.within([0.5, 6.0]);
        }
    }

    /// Its next act comes at once, whatever it waited for.
    pub fn hurry(&mut self, t: f64) {
        self.act_at = t + self.rand.within([0.1, 0.4]);
    }

    /// Nothing comes to it by itself in the expression it has, no blink nor act: a picture, which
    /// moves only as it changes. A new expression brings its own again.
    pub fn rest(&mut self) {
        (self.act_at, self.glance_at) = (f64::INFINITY, f64::INFINITY);
        self.blink.next = f64::INFINITY;
    }

    /// It does what it is given ([`Life::give`]) and nothing by itself, for a face that is told.
    pub(crate) fn quieten(&mut self) {
        self.rest();
        self.start = None;
        self.told = true;
    }

    /// It does `given` from `t`, for as many seconds as it says.
    pub(crate) fn give(&mut self, given: Move, t: f64) -> f64 {
        match given {
            Move::Act(act, way, side) => {
                let playing = Playing::told(act, way, side, t, self.habit());
                let len = playing.score.len / playing.speed;
                self.playing = Some(playing);
                len
            }
            Move::Blink => {
                self.blink.start = t;
                ONE_BLINK
            }
            Move::Look(to) => {
                self.gaze.retarget(to, t);
                GLANCE
            }
            // From itself to itself: what is left of the change is its start.
            Move::Beat => {
                (self.prev, self.t0) = (self.state, t);
                self.len = change_length(self.state, self.state);
                match self.state {
                    Expression::Asking => ALERT,
                    _ => START,
                }
            }
        }
    }

    /// Whether it glances instead of playing acts: asking, which lives as it always did.
    fn glances(&self) -> bool {
        self.state == Expression::Asking
    }

    fn is_tired(&self, t: f64) -> bool {
        self.state == Expression::Unread && t - self.since >= TIRED_AFTER
    }

    /// Everything the face is at `t` but the blink: what a change starts from.
    fn now(&mut self, t: f64) -> Now {
        let calm = expression_def(self.state).calm;
        let x = (t - self.t0) / self.len;
        let ks = smoothstep(x);
        let (kb, ko) = match calm || self.new.is_some() {
            true => (ks, ks),
            false => (in_out_back(x, POSE_C), out_back(x, SHAPE_S)),
        };
        let act = self.idle(t);
        let mut entry = entry_beat(self.prev, self.state, t - self.t0);
        if let Some((size, side)) = self.start {
            entry[Key::Bob as usize] *= size;
            entry[Key::Hx as usize] *= size * side;
            entry[Key::Roll as usize] *= size * side;
        }
        let posture = self.posture(t);
        // What a change eases in is there already when it begins again from itself.
        let eased = |k: f64| if self.told { 1.0 } else { k };
        let pose = std::array::from_fn(|i| {
            let k = if i < BACK_KEYS { kb } else { ks };
            lerp(self.from.pose[i], self.to.pose[i], k)
                + act[i] * eased(ks)
                + entry[i]
                + posture[i] * eased(k)
        });
        Now {
            pose,
            eye: mix_forms(&self.from.eye, &self.to.eye, ko),
            act: std::array::from_fn(|i| act[i] + posture[i]),
            ko,
            ks,
        }
    }

    /// What moves over the resting look at `t`, the pose's keys and the mouth's: an act, or
    /// asking's glance.
    fn idle(&mut self, t: f64) -> [f64; KEYS] {
        let mut out = [0.0; KEYS];
        let mut add = |key: Key, value: f64| out[key as usize] += value;
        if self.glances() {
            if t >= self.glance_at {
                let to = GLANCE_AREA.map(|area| self.rand.within(area));
                self.gaze.retarget(to, t);
                self.glance_at = t + self.rand.within(GLANCE_EVERY);
            }
            let ([x, y], [hx, hy]) = (self.gaze.eyes(t), self.gaze.head(t));
            add(Key::Gx, x);
            add(Key::Gy, y);
            add(Key::Yaw, hx * 0.45);
            add(Key::Pitch, hy * 0.25);
            add(Key::Roll, hx * GLANCE_ROLL);
            return out;
        }
        let Some(mut life) = expression_def(self.state).life else {
            return out;
        };
        let habit = self.habit();
        if !habit.acts.is_empty() {
            life.acts = habit.acts;
        }
        if t >= self.act_at {
            let (mut playing, pause) = self.acts.next(
                self.state,
                &life,
                self.opening.take(),
                t - self.since,
                t,
                &mut self.rand,
            );
            playing.speed *= habit.speed;
            (playing.into, playing.out) = (habit.into, habit.out);
            let mut rests = pause * habit.every;
            if self.new.is_some() {
                playing.speed *= composed::TEMPO;
                if !self.is_tired(t) {
                    rests += self.rand.within(composed::MORE_REST);
                }
            }
            self.act_at = t + playing.score.len / playing.speed + rests;
            self.playing = Some(playing);
        }
        if let Some(act) = &self.playing {
            let d = (t - act.t0) * act.speed;
            if d < act.score.len {
                play(act, d, add);
            }
        }
        out
    }

    /// The expression's own mouth at `t`, with its entry, what its act does to it and the blink's
    /// nudge.
    fn mouth_goal(&self, t: f64, still: bool, gx: f64, blink: f64, act: &[f64; KEYS]) -> Mouth {
        let detail = self.detail;
        let def = mouth_def(self.state);
        let d = if still { 100.0 } else { t - self.t0 };
        let mut m = def.shape;
        let (mut dx, mut dy, mut size) = (0.0, 0.0, 1.0);
        let composed = self.new.is_some();
        // Done's is, once it let its breath out.
        if composed && def.motion != MouthMotion::Settle {
            m = composed::mouth_at_rest(&def);
        }
        match def.motion {
            MouthMotion::Still => {}
            MouthMotion::Follow(follow) => dx = follow * gx,
            MouthMotion::Pop { .. } if composed => {}
            MouthMotion::Pop { from, duration, s } => {
                size = lerp(from, 1.0, out_back(d / duration, s));
            }
            MouthMotion::Wobble(shake) => {
                if d < SHAKE {
                    m.wave += shake * (1.0 - d / SHAKE).powi(2) * smoothstep(d / SHAKE_EASE_IN);
                    m.phase = TAU * d / SHAKE;
                }
            }
            MouthMotion::Clench { jitter, hz } => {
                let on = fume_on(d);
                m.wave += jitter * on;
                m.phase = TAU * hz * (d - FUME_TREMBLE_FROM) * on;
            }
            MouthMotion::Settle => {
                let puff = bump((d - DONE.puff_at) / DONE.puff_for);
                m.w = lerp(m.w, DONE.puff_w, puff);
                m.top = lerp(m.top, DONE.puff_h, puff);
                m.bottom = lerp(m.bottom, DONE.puff_h, puff);
                m.curve *= 1.0 - puff;
                let hop = entry_beat(Expression::Done, Expression::Done, d);
                m.w *= 1.0 - DONE.squash * hop[Key::Sy as usize];
                if composed {
                    m = composed::quieter(m);
                }
            }
        }
        let of = |key: Key| {
            let share = match key {
                _ if !composed => 1.0,
                Key::MOpen | Key::MDy => composed::MOUTH,
                Key::MWide => composed::WIDE,
                Key::MRound => composed::ROUND,
                _ => 1.0,
            };
            act[key as usize] * share
        };
        let round = clamp01(of(Key::MRound));
        m.w = lerp(m.w * (1.0 + of(Key::MWide)), 0.6, round);
        m.top = lerp(m.top, 0.5, round) + of(Key::MOpen);
        m.bottom = lerp(m.bottom, 0.5, round) + of(Key::MOpen);
        m.tilt = (m.tilt + of(Key::MTilt)) * (1.0 - round);
        m.curve = (m.curve + of(Key::MCurve)) * (1.0 - round);
        m.phase += of(Key::MPhase);
        m.wave *= detail.mouth_wave;
        dx += of(Key::MDx);
        dy += of(Key::MDy) + MOUTH_BLINK_NUDGE * blink;
        let (z, squash) = (detail.mouth, 1.0 - MOUTH_BLINK_SQUASH * blink);
        Mouth {
            points: m
                .outline()
                .map(|[x, y]| [(x * size + dx) * z, (y * size * squash + dy) * z]),
            alpha: def.alpha,
            weight: def.weight * size.min(1.0),
        }
    }

    /// The blink's lids at `t`. Blinks belong to the face, not the state: a change never cuts one.
    fn blink_at(&mut self, t: f64) -> [f64; 2] {
        let e = expression_def(self.state);
        if let Some((between, double)) = e.blink
            && t >= self.blink.next
        {
            let tired = self.is_tired(t);
            let rarer = self.habit().blink;
            let r = &mut self.rand;
            self.blink.start = t;
            self.blink.lag = match e.life {
                Some(_) => r.within([0.0, BLINK_LAG]),
                None => 0.0,
            };
            self.blink.late = usize::from(r.next() >= 0.5);
            self.blink.double = r.next() < double;
            let next = lerp(between[0], between[1], r.next().powf(BLINK_INTERVAL_BIAS));
            self.blink.next = t + next * rarer * if tired { 3.0 } else { 1.0 };
        }
        self.blink.lids(t)
    }

    /// The face at `t`. `still` draws the expression at rest (reduced motion: no blink, no act).
    /// Whoever draws it sketches and builds apart, to keep a drawing whose sketch did not change.
    #[cfg(test)]
    pub(crate) fn draw(&mut self, t: f64, still: bool) -> Drawing {
        let sketch = self.sketch(t, still);
        self.build(&sketch)
    }

    /// The act played last, which of its ways, from 1 (0 for one written on the spot), and when it
    /// began.
    #[cfg(test)]
    pub(crate) fn act(&self) -> Option<(Act, usize, f64)> {
        let act = self.playing.as_ref()?;
        let way = if act.act.is_written() { 0 } else { act.way + 1 };
        Some((act.act, way, act.t0))
    }

    /// What the face is at `t`, cheaply: the numbers its drawing is built from. The life moves
    /// on (blinks and acts drawn) as it is asked.
    pub fn sketch(&mut self, t: f64, still: bool) -> Sketch {
        let now = match still {
            true => {
                let posture = match temper::place(self.state) {
                    Some(at) => self.postures[at].to,
                    None => [0.0; KEYS],
                };
                Now {
                    pose: std::array::from_fn(|i| self.to.pose[i] + posture[i]),
                    eye: self.to.eye,
                    act: posture,
                    ko: 1.0,
                    ks: 1.0,
                }
            }
            false => self.now(t),
        };
        let eyes = match still {
            true => self.eyes.to,
            false => self.eyes.values(t),
        };
        let [.., to_square, to_almond, _, _, _, _] = eyes;
        let mut pose = now.pose;
        let mut open = now.eye;
        if let Some(new) = &mut self.new {
            for (key, share) in composed::MOVES {
                pose[key as usize] *= share;
            }
            for key in [Key::Sx, Key::Sy] {
                pose[key as usize] = lerp(1.0, pose[key as usize], composed::STRETCH);
            }
            new.asks.set(asks(self.state), t, still);
            let asks = if still {
                new.asks.to
            } else {
                new.asks.value(t)
            };
            if asks > 0.001 {
                let round = forms(Eye::Round, self.detail.lid);
                open = mix_forms(&open, &round, asks * composed::ASKING_EYES);
            }
        }
        let mut eye = formed(&open, to_square, to_almond);
        let mut add = |key: Key, value: f64| pose[key as usize] += value;
        // Tired: the whole face sinks and stays down, the lids half closed.
        let tired = self.is_tired(t) && !still;
        self.tired.set(if tired { 1.0 } else { 0.0 }, t, still);
        let low = self.tired.value(t);
        if low > 1e-4 {
            add(Key::Bob, 1.3 * low);
            add(Key::Sy, -0.06 * low);
            add(Key::Sx, 0.02 * low);
            add(Key::Roll, 3.0 * low);
            add(Key::Pitch, 0.3 * low);
            add(Key::Lid, 0.38 * low);
        }
        // Done's face: the head nods, the lower lids rise into a squint.
        let done = if still {
            self.done.to
        } else {
            self.done.value(t)
        };
        if done > 1e-4 {
            let d = if still { 100.0 } else { t - self.done_t0 };
            let nod = done * bump((d - DONE.nod_at) / DONE.nod_for);
            add(Key::Pitch, DONE.nod_pitch * nod);
            add(Key::Bob, DONE.nod_bob * nod);
            let rises = smoothstep((d - DONE.squint_at) / DONE.squint_in);
            add(Key::Squint, done * DONE.squint * rises);
        }
        let squint = pose[Key::Squint as usize];
        if squint > 1e-4 {
            let [y0, curve] = SQUINT;
            for p in &mut eye {
                p[1] -= squint.min(1.0) * (p[1] - (y0 + curve * p[0] * p[0])).max(0.0);
            }
        }
        let blink = if still { [0.0; 2] } else { self.blink_at(t) };

        // The mouth follows the first eye's lid.
        let gx = pose[Key::Gx as usize].clamp(-1.0, 1.0);
        let lid = blink[1 - self.blink.late];
        let goal = self.mouth_goal(t, still, gx, lid, &now.act);
        let from = &self.from.mouth;
        self.mouth_now = if still {
            goal
        } else {
            Mouth {
                points: mix_points(&from.points, &goal.points, now.ko),
                alpha: lerp(from.alpha, goal.alpha, now.ks),
                weight: lerp(from.weight, goal.weight, now.ks),
            }
        };
        let share = if still {
            self.mouth.to
        } else {
            self.mouth.value(t)
        };
        let shape = if still {
            self.head.to
        } else {
            self.head.from.mix(&self.head.to, self.head.share(t))
        };
        let rgb = if still {
            self.colour.to
        } else {
            let k = self.colour.share(t);
            [0, 1, 2].map(|i| lerp(self.colour.from[i], self.colour.to[i], k))
        };
        // What is worn: how large it is, and how far what is on the head trails its moves.
        self.perk.set(perks(self.state), t, still);
        self.hang.set(hangs(self.style.eyes, self.state), t, still);
        let (top, mark) = match still {
            true => ((self.top.is, 1.0), (self.mark.is, 1.0)),
            false => (self.top.at(t), self.mark.at(t)),
        };
        let (mut trail, mut perk) = ([0.0; 2], 0.0);
        if top.0 != Top::None {
            perk = if still {
                self.perk.to
            } else {
                self.perk.value(t)
            };
            if still {
                self.spring = Spring::REST;
            } else {
                let q = |key: Key| pose[key as usize];
                let gain = self.detail.gain;
                let yaw = (q(Key::Yaw) * gain).clamp(-1.0, 1.0);
                let tilt = q(Key::Roll) * gain + yaw * 16.0 + q(Key::Hx) * 5.0;
                let hop = q(Key::Bob) - (q(Key::Sy) - 1.0) * 12.0;
                trail = self.spring.trail(t, tilt, hop, self.loose);
            }
        }
        let dress = self.new.map(|new| new.dress(t, still));
        let bearded = dress.is_some_and(|dress| dress.beard.0 == Beard::Short);
        Sketch {
            pose,
            eye,
            blink,
            shape,
            rgb,
            mouth: (share > 0.0 || mark.0.follows_the_mouth() || bearded)
                .then_some((self.mouth_now, share)),
            eyes,
            done,
            hang: match eyes[LID] > 0.0 {
                true if still => eyes[LID] * self.hang.to,
                true => eyes[LID] * self.hang.value(t),
                false => 0.0,
            },
            top,
            trail,
            perk,
            mark,
            dress,
            fit: if still {
                self.fit.to
            } else {
                self.fit.values(t)
            },
        }
    }

    /// The drawing of `sketch`: the outlines, smoothed and stroked, which costs.
    pub fn build(&self, sketch: &Sketch) -> Drawing {
        let Sketch {
            pose,
            eye: eye_shape,
            blink,
            shape,
            rgb,
            mouth,
            ..
        } = sketch;
        let [
            wide,
            tall,
            gap,
            eyes_at,
            odd,
            _,
            lid_slope,
            to_square,
            to_almond,
            gloss,
            lashes,
            iris,
            soft_slope,
        ] = sketch.eyes;
        let q = |key: Key| pose[key as usize];
        let d = self.detail;
        let grey = clamp01(q(Key::Grey));
        // Every colour is made from the head's own, then greyed as it is.
        let own = *rgb;
        let greyed = |rgb: Rgb| [0, 1, 2].map(|i| lerp(rgb[i], NEUTRAL[i], grey));
        let rgb = greyed(own);
        let lids = [(blink[0], 0.0), (blink[1], q(Key::Wink))]
            .map(|(blink, wink)| clamp01(q(Key::Lid) + blink + wink));

        let yaw = (q(Key::Yaw) * d.gain).clamp(-1.0, 1.0);
        let pitch = (q(Key::Pitch) * d.gain).clamp(-1.0, 1.0);
        let roll = q(Key::Roll) * d.gain;
        let (gx, gy) = (q(Key::Gx).clamp(-1.0, 1.0), q(Key::Gy).clamp(-1.0, 1.0));
        let share = mouth.map_or(0.0, |(_, share)| share);

        // The eyes sit round the head: turned aside, one comes nearer the middle, the other goes
        // round it, narrower.
        let turned = yaw * TURN;
        let reach = shape.spread * gap * d.spread / EYE_ANGLE.sin();
        // Where an eye is when it looks straight ahead, and how narrow: what the face is marked with
        // is put there, and does not follow the gaze.
        let eyes_y = shape.eyes_y - MOUTH_EYES_UP * share + eyes_at;
        let straight = |side: f64| {
            let angle = side * EYE_ANGLE + turned;
            let narrow = (angle.cos() / EYE_ANGLE.cos()).max(0.3);
            ([16.0 + angle.sin() * reach, eyes_y + pitch * 1.6], narrow)
        };
        let stroke = |lid: f64| lerp(q(Key::Weight), CLOSED_WEIGHT, lid) * d.weight;
        let widest = stroke(lids[0].max(lids[1]));
        let round = formed(&forms(Eye::Round, 1.0), to_square, to_almond);
        let whites = sketch.dress.is_some();
        let (larger, follows) = match whites {
            true => (white::GROW, white::FOLLOWS),
            false => (1.0, [1.6, 1.3, 1.0]),
        };
        let half = eye_shape.iter().fold((f64::MAX, f64::MIN), |(lo, hi), p| {
            (lo.min(p[0]), hi.max(p[0]))
        });
        // Each eye's outline, the place its glints are put from and its radii, what a brow follows (its
        // upper lid as the expression has it, before the blink), and the ball behind its lids.
        let mut eyes = [-1.0, 1.0].map(|side: f64| {
            let slot = usize::from(side > 0.0);
            let own = |keys: [Key; 2]| q(keys[slot]);
            let size = (1.0 + q(Key::Grow)) * (1.0 + odd * side) * d.eye * larger;
            let ([x, y], narrow) = straight(side);
            let cx = x + gx * follows[0] + own([Key::LagL, Key::LagR]);
            let sinks = q(Key::Drop) * follows[2];
            let cy = y + gy * follows[1] + sinks + own([Key::EyL, Key::EyR]);
            // A lid that lifts: this eye goes towards the open one.
            let lifts = clamp01(own([Key::OpL, Key::OpR]));
            let mut open = mix_points(eye_shape, &round, lifts);
            // A lid that hangs takes its share of what the expression leaves open: at work he is
            // still at work.
            let hung = (sketch.hang + own([Key::CutL, Key::CutR])).min(0.62) * (1.0 - 0.8 * lifts);
            if hung > 0.001 {
                let [_, lo, _, hi] = worn::bounds(&open);
                let line = lo + hung * (hi - lo);
                let slope = lid_slope * lerp(1.0, (hung / 0.25).min(1.0), soft_slope);
                for p in &mut open {
                    p[1] = p[1].max(line + slope * p[0]);
                }
            }
            let scaled = open.map(|[x, y]| [x * side * wide * size, y * tall * size]);
            let (lo, hi) = scaled.iter().fold((f64::MAX, f64::MIN), |(lo, hi), p| {
                (lo.min(p[1]), hi.max(p[1]))
            });
            let mid = lo + 0.62 * (hi - lo);
            let lid = lids[slot];
            let mut outline =
                scaled.map(|[x, y]| [cx + x * narrow, cy + mid + (y - mid) * (1.0 - lid)]);
            // Nor over the top of a low head, when an eye hops.
            let highest = outline.iter().fold(f64::MAX, |y, p| y.min(p[1]));
            let sink = (shape.top_at(cx.clamp(8.0, 24.0)) + 0.5 + widest / 2.0 - highest).max(0.0);
            for p in &mut outline {
                p[1] += sink;
            }
            let rx = 0.5 * (half.1 - half.0) * wide * size;
            let centre = [cx, cy + sink + mid * lid];
            // Where a brow follows it: how far out, how high over it, and how low a blink takes it.
            let (at, [out, along, over, sinks]) = match sketch.dress {
                Some(_) => ([3, 5, 7, 9, 10], [1.16, 0.9, 1.9, 0.8]),
                None => ([2, 4, 6, 8, 10], [1.12, 0.92, 2.0, 1.1]),
            };
            let upper = at.map(|i: usize| {
                let [x, y]: P = open[i];
                [
                    cx + x * side * wide * size * narrow * out,
                    cy + sink + y * tall * size * along - over + sinks * lid,
                ]
            });
            let ry = rx * 1.03 * tall / wide * (1.0 - lid);
            let past = widest * 0.35;
            let high = 3.6 / 3.5 * rx * tall / wide + past;
            let [_, top, _, low] = worn::bounds(&outline);
            let ball = Ball {
                at: [cx, cy + sink],
                radii: [rx * narrow + past, high],
                open: clamp01((low - top) / (2.0 * high)),
            };
            (outline, centre, rx * narrow, ry, upper, ball)
        });
        // Whatever the head and the gaze, the eyes stay inside the outline: both slide back by what
        // would leave it.
        let mut over: f64 = 0.0;
        for (outline, ..) in &eyes {
            for [x, y] in outline {
                let by = (x - 16.0).abs() - (shape.half_at(*y) - widest / 2.0 - 0.3);
                if by > over.abs() {
                    over = by * (x - 16.0).signum();
                }
            }
        }
        for (outline, centre, _, _, upper, ball) in &mut eyes {
            centre[0] -= over;
            ball.at[0] -= over;
            for p in outline.iter_mut().chain(upper) {
                p[0] -= over;
            }
        }

        // The mouth: inside the head's transform, so it turns, tilts, bobs and squashes with it;
        // it grows in with its share. Known before what sits round it, which follows it.
        let mouth_y = shape.mouth_y + pitch * 2.2;
        let mouth = mouth.map(|(m, share)| {
            let grown = lerp(MOUTH_GROW_FROM, 1.0, share);
            let mx = 16.0 + turned.sin() * shape.spread * 1.15 + gx * 0.6;
            let narrow = turned.cos().max(0.6);
            let outline = m
                .points
                .map(|[x, y]| [mx + x * grown * narrow, mouth_y + y * grown]);
            let width = (m.weight * grown).max(0.1) * d.weight;
            (outline, width, clamp01(share * m.alpha))
        });

        // What is worn: on the head, trailing it, and on the face, under the eyes.
        let ((top, top_k), (mark, mark_k)) = (sketch.top, sketch.mark);
        let little = matches!(self.size, FaceSize::Mini | FaceSize::Tiny | FaceSize::Small);
        let how = How {
            lean: sketch.trail[0],
            lift: sketch.trail[1],
            perk: sketch.perk,
            k: top_k,
            cap: q(Key::Cap),
            turn: turned,
            pitch,
        };
        let spots = Spots {
            eyes: [-1.0, 1.0].map(straight),
            radius: 3.5 * d.eye * wide.max(tall * if sketch.dress.is_some() { 0.92 } else { 0.95 }),
            mouth_y,
            k: mark_k,
            little,
            mouth: mouth.map_or_else(MouthBox::default, |(outline, width, _)| {
                MouthBox::of(&outline, width / 2.0)
            }),
            turn: turned,
        };
        let mut worn = match &sketch.dress {
            Some(dress) => {
                let on = redrawn::On {
                    head: shape,
                    rgb: own,
                    eyes: eyes_y,
                    roll,
                    how,
                    spots: &spots,
                };
                let mut worn = redrawn::worn(top, mark, dress, &on);
                for fills in [&mut worn.back, &mut worn.over, &mut worn.front] {
                    fills.retain(seen);
                }
                worn
            }
            None => {
                let on_head = worn::on_head(top, shape, own, eyes_y, how);
                let mut over = worn::marks(mark, shape, own, &spots);
                over.extend(on_head.front);
                redrawn::Worn {
                    back: drawn(on_head.back),
                    head: smooth(&shape.points),
                    over: drawn(over),
                    front: Vec::new(),
                }
            }
        };
        for fill in [&mut worn.back, &mut worn.over, &mut worn.front]
            .into_iter()
            .flatten()
        {
            fill.rgb = greyed(fill.rgb);
        }
        let mut under: [Vec<Fill>; 2] = Default::default();
        let mut within: [Vec<Fill>; 2] = Default::default();
        for (slot, (outline, _, _, _, upper, _)) in eyes.iter().enumerate() {
            let side = if slot == 0 { -1.0 } else { 1.0 };
            if mark == Mark::Brows {
                // A band over the upper lid, whatever the lid does: it slopes with it, and sinks a
                // little in a blink.
                let thick = mark_k * if little { 0.95 } else { 0.8 };
                let line = upper.map(|[x, y]| [x, y.max(shape.top_at(x) + 1.6)]);
                let edge = |way: f64| {
                    let points = line.iter().enumerate();
                    points.map(move |(i, [x, y])| {
                        let end = if i % 4 == 0 { 0.6 } else { 1.0 };
                        [*x, y + way * thick * end]
                    })
                };
                under[slot].push(Fill {
                    points: edge(-1.0).chain(edge(1.0).rev()).collect(),
                    rgb: greyed(worn::brow(own)),
                    alpha: 1.0,
                });
            }
            if let Some(dress) = sketch.dress.filter(|dress| dress.brows > 0.01) {
                // Thick inside and thin outside, in the colour of its hair: it follows the lid, so it
                // never says another mood.
                let thick = dress.brows * if little { 1.0 } else { 0.85 };
                let line = upper.map(|[x, y]| [x, y.max(shape.top_at(x) + 1.2)]);
                let edge = |way: f64| {
                    let shares = [0.75, 1.0, 0.9, 0.6, 0.15];
                    let points = line.iter().zip(shares);
                    points.map(move |([x, y], share)| [*x, y + way * thick * share])
                };
                under[slot].push(Fill {
                    points: edge(-1.0).chain(edge(0.7).rev()).collect(),
                    rgb: greyed(dress.ink),
                    alpha: 1.0,
                });
            }
            if lashes > 0.01 && sketch.dress.is_some() {
                // Three fine ones, the same length, that open like a fan.
                let (long, w) = match little {
                    true => (lashes * 2.7, 0.62),
                    false => (lashes * 2.3, 0.42),
                };
                for (i, u, v) in [(8, 0.3, -0.95), (10, 0.68, -0.74), (11, 0.94, -0.36)] {
                    let ([x, y], u) = (outline[i], u * side);
                    let (tip, foot) = ([x + u * long, y + v * long], [x - u * 0.8, y - v * 0.8]);
                    under[slot].push(Fill {
                        points: vec![
                            [foot[0] + v * w, foot[1] - u * w],
                            [tip[0] + v * w * 0.4, tip[1] - u * w * 0.4],
                            [tip[0] - v * w * 0.4, tip[1] + u * w * 0.4],
                            [foot[0] - v * w, foot[1] + u * w],
                        ],
                        rgb: EYE_INK,
                        alpha: 1.0,
                    });
                }
            } else if lashes > 0.01 {
                let (long, w) = match little {
                    true => (lashes * 3.5, 1.0),
                    false => (lashes * 3.1, 0.8),
                };
                for (i, u, v) in [(9, 0.5, -0.87), (11, 0.88, -0.48)] {
                    let ([x, y], u) = (outline[i], u * side);
                    let tip = [x + u * long, y + v * long];
                    let foot = [x - u * 0.8, y - v * 0.8];
                    under[slot].push(Fill {
                        points: vec![
                            [foot[0] + v * w, foot[1] - u * w],
                            tip,
                            tip,
                            [foot[0] - v * w, foot[1] + u * w],
                        ],
                        rgb: EYE_INK,
                        alpha: 1.0,
                    });
                }
            }
            if iris > 0.01 {
                // The eye's own outline again, smaller: the lids cut the iris as they cut the eye.
                let [x0, y0, x1, y1] = worn::bounds(outline);
                let (cx, cy) = ((x0 + x1) / 2.0 + gx * 0.35, (y0 + y1) / 2.0 + gy * 0.3);
                for (k, rgb) in [(0.84, greyed(worn::iris(own))), (0.5, EYE_INK)] {
                    let k = k * iris;
                    let points = outline.map(|[x, y]| [cx + (x - cx) * k, cy + (y - cy) * k]);
                    within[slot].push(Fill {
                        points: points.to_vec(),
                        rgb,
                        alpha: 1.0,
                    });
                }
            }
        }

        let (mut under, mut within) = (under.map(drawn), within.map(drawn));
        let mut eye_rgb = [EYE_INK; 2];
        let mut glints = Vec::new();
        let mut visible: [Vec<P>; 2] = Default::default();
        let mut inked: [Vec<P>; 2] = Default::default();
        for (slot, (controls, [cx, cy], rx, ry, _, ball)) in eyes.iter().enumerate() {
            let (lid, outline) = (lids[slot], smooth(controls));
            inked[slot] = grow(&outline, stroke(lid).max(0.1));
            // Just finished, its eyes smile: one dark arch each, with the light of a dark eye.
            let smiles = clamp01(sketch.done * 1.6);
            if whites {
                // What the lids leave of the ball is white; nearly shut, it is one dark line.
                let [from, over] = white::SHUT;
                let seen = smoothstep((ball.open - from) / over) * (1.0 - smiles);
                eye_rgb[slot] = [0, 1, 2].map(|i| lerp(EYE_INK[i], white::PAPER[i], seen));
                let of = |sizes: [f64; 2]| sizes[usize::from(!little)];
                // The lids are the head's skin: they end where it does.
                let skin = ball.radii.map(|r| r + of(white::RIM));
                under[slot].push(Fill {
                    points: oval_within(&worn.head, ball.at, skin),
                    rgb: greyed([0, 1, 2].map(|i| lerp(own[i], EYE_INK[i], white::SHADE))),
                    alpha: 1.0,
                });
                if seen > 0.001 {
                    let side = if slot == 0 { -1.0 } else { 1.0 };
                    let [_, top, _, low] = worn::bounds(controls);
                    let (at, radii) = ball.pupil([gx, gy], side, of(white::PUPIL), [top, low]);
                    let points = oval_within(&outline, at, radii);
                    if !points.is_empty() {
                        let pupil = Fill {
                            points,
                            rgb: EYE_INK,
                            alpha: seen,
                        };
                        within[slot].insert(0, pupil);
                    }
                    if d.glint > 0.0 {
                        let light = [0, 1].map(|i| at[i] + radii[i] * white::LIGHT_AT[i]);
                        let r = radii[0] * of(white::LIGHT);
                        let light = oval_within(&outline, light, [r; 2]);
                        if !light.is_empty() {
                            glints.push((light, white::LIGHT_OPACITY * seen, slot));
                        }
                    }
                }
            }

            // The glints: up and right on the round eye, sliding a little against the gaze,
            // smaller as the lids close, fitted to what the lids leave of the eye
            // ([`fit_glint`]): moved off the edge, shrunk to the room left, faded when too
            // little shows. Never a sliver cut by a lid.
            let amount = clamp01(q(Key::Glint));
            let mut size = lerp(glint::DIM_SIZE, 1.0, amount) * q(Key::Glint).max(1.0) * d.glint;
            if sketch.dress.is_some() {
                size *= composed::GLINT;
            }
            let open = (1.0 - lid).powf(glint::LID_POWER);
            let show = if d.glint > 0.0 {
                let dark = if whites { smiles } else { 1.0 };
                glint::OPACITY * amount * clamp01(open * 3.0) * dark
            } else {
                0.0
            };
            let r = rx * glint::RADIUS * size * open * (1.0 + 0.38 * gloss);
            let mut put = |at: [f64; 2], r: f64, share: f64| {
                let at = [
                    cx + rx * (at[0] - gx * glint::FOLLOW),
                    cy + ry * (at[1] - gy * glint::FOLLOW),
                ];
                let (c, radius, shown) = fit_glint(&outline, at, r, rx * glint::FIT_MARGIN);
                glints.push((circle(c, radius), show * share * shown, slot));
            };
            if show > 0.0 && r > 0.0 {
                put(glint::AT, r, 1.0);
                let second = match d.glint2 {
                    _ if sketch.dress.is_some() => 0.0,
                    true => glint::SECOND_OPACITY,
                    false => 0.85 * gloss,
                };
                if second > 0.0 {
                    put(glint::SECOND_AT, r * glint::SECOND_RADIUS, second);
                }
            }
            visible[slot] = outline;
        }

        let (mouth, mouth_alpha) = match mouth {
            Some((outline, width, alpha)) if alpha > 0.001 => {
                (grow(&smooth(&outline), width), alpha)
            }
            _ => (Vec::new(), 0.0),
        };

        Drawing {
            head: worn.head,
            rgb,
            alpha: clamp01(q(Key::Alpha)),
            eyes: inked,
            eye_rgb,
            glints,
            visible,
            mouth,
            mouth_alpha,
            back: worn.back,
            over: worn.over,
            front: worn.front,
            under,
            within,
            blink: blink[0].max(blink[1]),
            translate: [q(Key::Hx) + yaw * 0.9, q(Key::Bob) + pitch * 0.6],
            roll,
            scale: [q(Key::Sx), q(Key::Sy)],
            base: shape.base,
            fit: sketch.fit,
        }
    }
}

/// The ball of an eye, behind its lids: its middle, its radii, and how much of its height the lids
/// leave open.
struct Ball {
    at: P,
    radii: [f64; 2],
    open: f64,
}

impl Ball {
    /// The middle and the radii of the pupil that looks at `gaze`, `size` of the ball, in the eye of
    /// that `side` whose lids are at the heights `lids`: it stays in what they leave open, never a
    /// sliver of black under one.
    fn pupil(&self, gaze: [f64; 2], side: f64, size: f64, lids: [f64; 2]) -> (P, [f64; 2]) {
        let [wide, high] = self.radii;
        let a = wide.min(high) * size;
        let c = a * white::TALLER;
        let room = |radius: f64| (radius - a - white::ROOM).max(0.0);
        let x = self.at[0] + (gaze[0] - side * white::CROSS) * room(wide);
        let y = self.at[1] + gaze[1] * room(high) * white::DOWN;
        let ([top, low], keep) = (lids, white::KEEP * c);
        let y = match low - top > 2.0 * keep {
            true => y.clamp(top + keep, low - keep),
            false => (top + low) / 2.0,
        };
        ([x, y], [a, c])
    }
}

/// Whether a part of what is worn can be seen: not faded out, nor folded flat.
fn seen(fill: &Fill) -> bool {
    let [x0, y0, x1, y1] = worn::bounds(&fill.points);
    fill.alpha > 0.001 && x1 - x0 > 0.01 && y1 - y0 > 0.01
}

/// The curves of what is worn, but of what cannot be seen.
fn drawn(fills: Vec<Fill>) -> Vec<Fill> {
    curves(fills.into_iter().filter(seen).collect())
}

/// The curves of shapes said by their controls.
pub(crate) fn curves(fills: Vec<Fill>) -> Vec<Fill> {
    let curve = |fill: Fill| Fill {
        points: smooth(&fill.points),
        ..fill
    };
    fills.into_iter().map(curve).collect()
}

/// What the act `act` adds at `d` of its own seconds.
fn play(act: &Playing, d: f64, mut add: impl FnMut(Key, f64)) {
    let (score, side) = (&act.score, act.side);
    if !score.gaze.is_empty() {
        let look = |d: f64| {
            let (mut eyes, mut head) = ([0.0; 2], [0.0; 2]);
            for &[at, x, y] in score.gaze.iter().filter(|look| d >= look[0]) {
                let to = match score.aside {
                    true => [x * 0.5 * side, if x != 0.0 { score.height } else { 0.0 }],
                    false => [x * side, y],
                };
                let k = out_back((d - at) / SACCADE, SACCADE_S);
                let q = (act.into)((d - at - act.follow) / FOLLOW_ACT);
                eyes = [0, 1].map(|i| lerp(eyes[i], to[i], k));
                head = [0, 1].map(|i| lerp(head[i], to[i], q));
            }
            (eyes, head)
        };
        let (eyes, head) = look(d);
        let (slow, _) = look(d - act.lag);
        add(Key::Gx, eyes[0]);
        add(Key::Gy, eyes[1]);
        add(act.late, (slow[0] - eyes[0]) * 1.6);
        add(Key::Yaw, head[0] * 0.45);
        add(Key::Pitch, head[1] * 0.25);
        add(Key::Roll, head[0] * if score.aside { 6.0 } else { 2.0 });
    }
    let mut put = |key: Key, v: f64| add(key, if key == Key::Roll { v * side } else { v });
    for &(key, at, rise, hold, fall, v) in &score.env {
        let u = d - at;
        if u <= 0.0 || u >= rise + hold + fall {
            continue;
        }
        let share = if u < rise {
            (act.into)(u / rise)
        } else if u < rise + hold {
            1.0
        } else {
            1.0 - (act.out)((u - rise - hold) / fall)
        };
        put(key, v * share);
    }
    for &(key, at, len, hz, v) in &score.osc {
        let u = d - at;
        if u > 0.0 && u < len {
            let dies = (1.0 - u / len).powi(2) * smoothstep(u / 0.08);
            put(key, v * (TAU * hz * u).sin() * dies);
        }
    }
}

/// How much the fume's tremble is on, `d` seconds into it.
fn fume_on(d: f64) -> f64 {
    smoothstep((d - FUME_TREMBLE_FROM) / FUME_TREMBLE_IN)
        * (1.0 - smoothstep((d - FUME_TREMBLE_TO + FUME_TREMBLE_OUT) / FUME_TREMBLE_OUT))
}

/// The fume's puff, `d` seconds into it.
fn fume_pop(d: f64) -> f64 {
    let u = d - FUME_TREMBLE_TO;
    if u < 0.0 {
        0.0
    } else if u < FUME_POP_RISE {
        smoothstep(u / FUME_POP_RISE)
    } else {
        1.0 - out_cubic((u - FUME_POP_RISE) / FUME_POP_FALL)
    }
}

fn sleepy(e: Expression) -> bool {
    matches!(e, Expression::Asleep | Expression::Offline)
}

/// What a change says on the way, `d` seconds after it began: offsets that are nothing at both
/// ends.
fn entry_beat(from: Expression, to: Expression, d: f64) -> Pose {
    let mut out = [0.0; POSE_KEYS];
    if d < 0.0 {
        return out;
    }
    let (mut sx, mut sy, mut bob, mut hx, mut yaw, mut roll) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    match to {
        Expression::Done => {
            let a = HOP_ANTICIPATE;
            let r = a + HOP_RISE;
            let f = r + HOP_FALL;
            let l = f + HOP_LAND;
            let s = l + HOP_SETTLE;
            if d < a {
                let e = smoothstep(d / a);
                (sy, sx, bob) = (-0.12 * e, 0.08 * e, 0.4 * e);
            } else if d < r {
                let e = out_cubic((d - a) / HOP_RISE);
                (sy, sx, bob) = (
                    lerp(-0.12, 0.08, e),
                    lerp(0.08, -0.05, e),
                    lerp(0.4, -HOP_HEIGHT, e),
                );
            } else if d < f {
                let e = in_cubic((d - r) / HOP_FALL);
                (sy, sx, bob) = (
                    lerp(0.08, 0.0, e),
                    lerp(-0.05, 0.0, e),
                    lerp(-HOP_HEIGHT, 0.0, e),
                );
            } else if d < l {
                let e = out_cubic((d - f) / HOP_LAND);
                (sy, sx) = (-0.1 * e, 0.07 * e);
            } else if d < s {
                let e = out_back((d - l) / HOP_SETTLE, 1.6);
                (sy, sx) = (lerp(-0.1, 0.0, e), lerp(0.07, 0.0, e));
            }
        }
        Expression::Error => {
            let x = d / SHAKE;
            if x < 1.0 {
                let w =
                    (TAU * SHAKE_HZ * d).sin() * (1.0 - x).powi(2) * smoothstep(d / SHAKE_EASE_IN);
                (hx, roll) = (SHAKE_X * w, SHAKE_ROLL * w);
            }
        }
        Expression::Asking => {
            let x = d / ALERT;
            if x < 1.0 {
                let dip = if x < 0.17 {
                    smoothstep(x / 0.17)
                } else {
                    1.0 - smoothstep((x - 0.17) / 0.2)
                };
                let up = if x < 0.17 {
                    0.0
                } else {
                    bump((x - 0.17) / 0.83)
                };
                sy = -0.05 * dip + 0.07 * up;
                sx = 0.04 * dip - 0.03 * up;
                bob = -1.3 * up;
            }
        }
        // A tremble while the eyes settle, then a quick puff.
        Expression::Blocked => {
            let (on, pop) = (fume_on(d), fume_pop(d));
            yaw = FUME_YAW * (TAU * FUME_YAW_HZ * d).sin() * on;
            roll = FUME_ROLL * (TAU * FUME_ROLL_HZ * d).sin() * on;
            (sx, sy) = (FUME_POP * pop, FUME_POP * pop);
        }
        _ => {}
    }
    if sleepy(from) && !sleepy(to) {
        let q = bump(d / WAKE);
        sy += 0.07 * q;
        sx -= 0.03 * q;
    }
    for (key, value) in [
        (Key::Sx, sx),
        (Key::Sy, sy),
        (Key::Bob, bob),
        (Key::Hx, hx),
        (Key::Yaw, yaw),
        (Key::Roll, roll),
    ] {
        out[key as usize] = value;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::geometry::{edge_distance, inside};
    use super::*;

    const SIZES: [FaceSize; 6] = [
        FaceSize::Mini,
        FaceSize::Tiny,
        FaceSize::Small,
        FaceSize::Row,
        FaceSize::Medium,
        FaceSize::Large,
    ];
    const TEAL: Rgb = [46.0, 196.0, 182.0];

    /// What of `drawing` is drawn outside its head, if anything: a point of an eye with its
    /// stroke, a point of the head inside an eye (a concave head's edge cutting through it, its
    /// points all inside), or a point of a glint outside its own eye.
    fn outside(drawing: &Drawing) -> Option<(&'static str, P)> {
        let bounds = |points: &[P]| {
            points.iter().fold(
                [f64::MAX, f64::MAX, f64::MIN, f64::MIN],
                |[x0, y0, x1, y1], p| [x0.min(p[0]), y0.min(p[1]), x1.max(p[0]), y1.max(p[1])],
            )
        };
        for eye in &drawing.eyes {
            if let Some(&p) = eye.iter().find(|&&p| !inside(p, &drawing.head)) {
                return Some(("an eye", p));
            }
            let [x0, y0, x1, y1] = bounds(eye);
            if let Some(&p) = drawing.head.iter().find(|p| {
                (x0..=x1).contains(&p[0]) && (y0..=y1).contains(&p[1]) && inside(**p, eye)
            }) {
                return Some(("the head's edge through an eye", p));
            }
        }
        for (points, _, eye) in &drawing.glints {
            if let Some(&p) = points.iter().find(|&&p| !inside(p, &drawing.eyes[*eye])) {
                return Some(("a glint", p));
            }
        }
        None
    }

    /// A point of the head placed outside the face's element (what it shows of the plane,
    /// [`VIEW`](super::super::model::VIEW)), if any: a list's row may cut to that box. The
    /// impatient one swings past it at the peak of his crescendo, as the prototype draws him: by
    /// 3.5 units at most, three pixels at 36.
    fn out_of_its_box(drawing: &Drawing, unread: bool) -> Option<P> {
        let [left, top, side] = super::super::model::VIEW;
        let past = if unread { 3.5 } else { 0.2 };
        let within = |v: f64, from: f64| (from - past..=from + side + past).contains(&v);
        drawing
            .head
            .iter()
            .map(|&p| drawing.place(p))
            .find(|p| !within(p[0], left) || !within(p[1], top))
    }

    #[test]
    fn a_shut_eye_is_round_at_both_ends() {
        // Whatever the eyes, the head they sit in and the size: the line of a shut one is as wide
        // at its ends as in its middle, rounded there.
        for (i, eyes) in Eyes::ALL.iter().enumerate() {
            for (j, expression) in Expression::ALL.into_iter().enumerate() {
                let head = Head::ALL[(i + j) % Head::ALL.len()];
                let mut life = Life::new(3, expression, head, TEAL, SIZES[(i + j) % 6]);
                life.set_style(
                    Style {
                        eyes: *eyes,
                        ..Style::default()
                    },
                    0.0,
                    true,
                );
                for lid in [1.0, 0.9999] {
                    let mut sketch = life.sketch(0.0, true);
                    sketch.blink = [lid; 2];
                    let drawing = life.build(&sketch);
                    for slot in 0..2 {
                        let what =
                            format!("{eyes:?}, {expression:?}, {head:?}, eye {slot} at {lid}");
                        let [x0, y0, x1, y1] = worn::bounds(&drawing.visible[slot]);
                        let ink = &drawing.eyes[slot];
                        let [left, top, right, bottom] = worn::bounds(ink);
                        let r = (bottom - top - (y1 - y0)) / 2.0;
                        assert!(
                            (x0 - r - left).abs() < 0.05,
                            "{what}: {left}, not {}",
                            x0 - r
                        );
                        assert!(
                            (x1 + r - right).abs() < 0.05,
                            "{what}: {right}, not {}",
                            x1 + r
                        );
                        // Its corners are off, and it has no hole.
                        let y = (y0 + y1) / 2.0;
                        for (x, out) in [(x0, -1.0), (x1, 1.0)] {
                            for up in [-0.85, 0.85] {
                                assert!(!inside([x + out * r * 0.85, y + up * r], ink), "{what}");
                            }
                        }
                        for step in 1..40 {
                            let x = x0 + (x1 - x0) * f64::from(step) / 40.0;
                            for up in [-0.7, 0.0, 0.7] {
                                assert!(inside([x, y + up * r], ink), "{what}: a hole at {x}");
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn nothing_ever_leaves_the_heads_outline() {
        // Each change of each head, from a face in motion, through the change frame by frame;
        // one change in three then lives for eight seconds more, long enough for its idle
        // events to come again (glances, fumes, blinks). The size and the seed
        // turn with the changes, so that each is met many times, in under a minute.
        const SEEDS: [&str; 4] = ["bounds", "ada", "row-7", "page"];
        let mut checked = 0;
        let mut combo = 0usize;
        for head in Head::ALL {
            for from in Expression::ALL {
                for to in Expression::ALL {
                    combo += 1;
                    let size = SIZES[combo % SIZES.len()];
                    let seed = seed_of(SEEDS[combo % SEEDS.len()]);
                    let lives = if combo.is_multiple_of(3) { 10.0 } else { 1.8 };
                    let mut life = Life::new(seed, from, head, TEAL, size);
                    let mut t = 0.0;
                    while t < 1.0 {
                        life.draw(t, false);
                        t += 0.2;
                    }
                    life.set(to, t, false);
                    let change = t;
                    while t < change + lives {
                        let drawing = life.draw(t, false);
                        let wrong = outside(&drawing).or_else(|| {
                            out_of_its_box(
                                &drawing,
                                to == Expression::Unread || from == Expression::Unread,
                            )
                            .map(|p| ("the head", p))
                        });
                        if let Some((what, p)) = wrong {
                            panic!(
                                "{what} at {p:?}: {head:?} at {size:?}, {from:?} to {to:?}, \
                                 {:.2} s in",
                                t - change
                            );
                        }
                        checked += 1;
                        // Each frame's worth through the change, coarser once it is over.
                        t += if t - change < 1.8 { 0.05 } else { 0.4 };
                    }
                }
            }
        }
        assert!(checked > 30_000, "{checked}");
    }

    #[test]
    fn any_head_morphs_into_any_other_within_its_outline() {
        for from in Head::ALL {
            for to in Head::ALL {
                for expression in [Expression::Asking, Expression::Loading, Expression::Blocked] {
                    let mut life = Life::new(1, expression, from, TEAL, FaceSize::Tiny);
                    life.set_head(to, 0.0, false);
                    for step in 0..=8 {
                        let t = COVER.as_secs_f64() * step as f64 / 8.0;
                        let drawing = life.draw(t, false);
                        assert_eq!(outside(&drawing), None, "{from:?} to {to:?} at {t}");
                        if step == 8 {
                            let there = smooth(&head_def(to).outline());
                            assert!(
                                drawing.head.iter().zip(&there).all(|(a, b)| {
                                    (a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9
                                }),
                                "{from:?} became {to:?}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_eyes_stay_round_only_the_lids_cut_them() {
        for expression in Expression::ALL {
            let e = expression_def(expression).eye.def();
            assert!(
                [(3.5, 3.6), (3.85, 4.1), (4.1, 4.4)].contains(&(e.rx, e.ry)),
                "{expression:?} has a round eye"
            );
        }
    }

    #[test]
    fn a_glint_shows_from_22_px_and_a_second_from_40_px() {
        let glints = |size| {
            let mut life = Life::new(3, Expression::Busy, Head::Pill, TEAL, size);
            life.draw(0.0, true).glints.len()
        };
        assert_eq!(glints(FaceSize::Tiny), 0, "none at 16 px");
        assert_eq!(glints(FaceSize::Small), 2, "one in each eye at 22 px");
        assert_eq!(glints(FaceSize::Row), 2, "and at 36 px");
        assert_eq!(glints(FaceSize::Medium), 4, "two in each eye from 40 px");
        assert_eq!(glints(FaceSize::Large), 4);
    }

    #[test]
    fn what_lasts_is_at_ease_and_what_is_quick_is_not() {
        // How much of what moves, over two minutes, is at ease.
        let eased = |state, since: f64| {
            let mut life = Life::new(5, Expression::Offline, Head::Dome, TEAL, FaceSize::Row);
            life.say(state, since, 0.0, false);
            let (mut moving, mut eased) = (0, 0);
            for k in 0..3600 {
                let t = f64::from(k) / 30.0;
                life.sketch(t, false);
                if life.moving(t) {
                    moving += 1;
                    eased += i32::from(life.at_ease(t));
                }
            }
            f64::from(eased) / f64::from(moving.max(1))
        };
        for state in [
            Expression::Awake,
            Expression::Asleep,
            Expression::Waiting,
            Expression::Blocked,
            Expression::Error,
        ] {
            assert!(eased(state, 0.0) > 0.5, "{state:?}: {}", eased(state, 0.0));
        }
        let tired = eased(Expression::Unread, -TIRED_AFTER);
        assert!(tired > 0.5, "unread, tired: {tired}");
        for state in [Expression::Busy, Expression::Asking, Expression::Loading] {
            assert_eq!(eased(state, 0.0), 0.0, "{state:?}");
        }
        assert_eq!(eased(Expression::Unread, 0.0), 0.0, "unread, just come");
    }

    #[test]
    fn a_life_drawn_at_two_sizes_is_at_each_what_it_would_be_alone() {
        let new = |size| Life::new(7, Expression::Awake, Head::Dome, TEAL, size);
        let sizes = [FaceSize::Row, FaceSize::Medium];
        let mut shared = new(sizes[0]);
        let mut alone = sizes.map(new);
        for k in 0..2400 {
            let t = f64::from(k) / 30.0;
            // Changes, one of them before the last is over.
            let said = match k {
                0..300 => Expression::Awake,
                300..306 => Expression::Busy,
                306..900 => Expression::Asking,
                900..1500 => Expression::Error,
                _ => Expression::Waiting,
            };
            shared.say(said, 0.0, t, false);
            if k == 1800 {
                shared.react(Expression::Done, t, false);
            }
            shared.settle(t, false);
            for (size, alone) in sizes.into_iter().zip(&mut alone) {
                alone.say(said, 0.0, t, false);
                if k == 1800 {
                    alone.react(Expression::Done, t, false);
                }
                alone.settle(t, false);
                shared.tune(size);
                assert_eq!(
                    shared.sketch(t, false),
                    alone.sketch(t, false),
                    "{size:?} at {t}"
                );
            }
        }
    }

    #[test]
    fn a_36_px_face_is_tuned_between_22_and_40_px_as_near_40_as_its_size() {
        use super::super::model::detail;
        let (small, row, medium) = (
            detail(FaceSize::Small),
            detail(FaceSize::Row),
            detail(FaceSize::Medium),
        );
        // Where 36 px stands between the two sizes: seven ninths of the way.
        let share = (36. - 22.) / (40. - 22.);
        for (name, at, from, to) in [
            ("eyes", row.eye, small.eye, medium.eye),
            ("spread", row.spread, small.spread, medium.spread),
            ("stroke", row.weight, small.weight, medium.weight),
            ("moves", row.gain, small.gain, medium.gain),
            ("lids", row.lid, small.lid, medium.lid),
            ("glint", row.glint, small.glint, medium.glint),
            ("mouth", row.mouth, small.mouth, medium.mouth),
            ("wave", row.mouth_wave, small.mouth_wave, medium.mouth_wave),
        ] {
            let due = from + (to - from) * share;
            assert!((at - due).abs() < 1e-3, "its {name}: {at}, not {due}");
        }
        assert!(!row.glint2, "a second glint only from 40 px");
        assert_eq!(FaceSize::Row.side(), 36.);
    }

    /// The scenarios of a glint on an eye the lids cut: the cut expressions, at 22 px and at
    /// 64 px (tuned as the large face).
    const CUT: [Expression; 4] = [
        Expression::Blocked,
        Expression::Error,
        Expression::Asleep,
        Expression::Waiting,
    ];

    /// The first point of a glint of `drawing` that comes closer to the edge of what is
    /// visible of its eye than the margin, unless it is faded out.
    fn a_glint_point_too_near_the_edge(drawing: &Drawing) -> Option<(P, f64)> {
        for (points, share, eye) in &drawing.glints {
            if *share < 1e-3 {
                continue;
            }
            let outline = &drawing.visible[*eye];
            let xs = outline.iter().map(|p| p[0]);
            let rx = (xs.clone().fold(f64::MIN, f64::max) - xs.fold(f64::MAX, f64::min)) / 2.0;
            let margin = glint::FIT_MARGIN * rx;
            for &p in points {
                let d = edge_distance(outline, p).0;
                if d < margin * 0.8 {
                    return Some((p, d));
                }
            }
        }
        None
    }

    fn a_glint_stays_whole_on(expression: Expression) {
        for size in [FaceSize::Small, FaceSize::Large] {
            let mut life = Life::new(11, expression, Head::Circle, TEAL, size);
            let still = life.draw(0.0, true);
            assert!(
                !still.glints.is_empty() || size == FaceSize::Small,
                "{expression:?} at {size:?} keeps a glint"
            );
            if let Some((p, d)) = a_glint_point_too_near_the_edge(&still) {
                panic!("{expression:?} at {size:?}, still: a glint at {p:?}, {d:.3} in");
            }
            let mut t = 0.0;
            while t < 12.0 {
                let drawing = life.draw(t, false);
                if let Some((p, d)) = a_glint_point_too_near_the_edge(&drawing) {
                    panic!("{expression:?} at {size:?}, {t:.2} s: a glint at {p:?}, {d:.3} in");
                }
                t += 0.03;
            }
        }
    }

    #[test]
    fn a_glint_stays_whole_on_blocked() {
        a_glint_stays_whole_on(CUT[0]);
    }

    #[test]
    fn a_glint_stays_whole_on_error() {
        a_glint_stays_whole_on(CUT[1]);
    }

    #[test]
    fn a_glint_stays_whole_on_asleep() {
        a_glint_stays_whole_on(CUT[2]);
    }

    /// A glint's centre and radius, from its outline.
    fn circle_of(points: &[P]) -> (P, f64) {
        let n = points.len() as f64;
        let c = [
            points.iter().map(|p| p[0]).sum::<f64>() / n,
            points.iter().map(|p| p[1]).sum::<f64>() / n,
        ];
        let r = points
            .iter()
            .map(|p| (p[0] - c[0]).hypot(p[1] - c[1]))
            .fold(0.0, f64::max);
        (c, r)
    }

    #[test]
    fn a_round_eye_keeps_its_glint() {
        // Where the round eye's glints were before they were fitted: up and right on the eye,
        // a second down and left, as large as ever.
        let mut life = Life::new(3, Expression::Loading, Head::Circle, TEAL, FaceSize::Large);
        // Both eyes level.
        life.to.pose[Key::EyL as usize] = 0.0;
        life.to.pose[Key::EyR as usize] = 0.0;
        assert_eq!(
            expression_def(Expression::Loading).eye,
            super::super::model::Eye::Round
        );
        let drawing = life.draw(0.0, true);
        let seen: Vec<(P, f64, f64)> = drawing
            .glints
            .iter()
            .map(|(points, share, _)| {
                let (c, r) = circle_of(points);
                (c, r, *share)
            })
            .collect();
        let before = ROUND_GLINTS;
        assert_eq!(seen.len(), before.len(), "{seen:?}");
        for ((c, r, share), (c0, r0, share0)) in seen.iter().zip(before) {
            assert!(
                (c[0] - c0[0]).abs() < 1e-6
                    && (c[1] - c0[1]).abs() < 1e-6
                    && (r - r0).abs() < 1e-6
                    && (share - share0).abs() < 1e-6,
                "{seen:?}"
            );
        }
    }

    const ROUND_GLINTS: [(P, f64, f64); 4] = [
        ([11.39, 13.958], 0.77, 0.88),
        ([9.15, 16.9141], 0.3234, 0.44),
        ([22.99, 13.958], 0.77, 0.88),
        ([20.75, 16.9141], 0.3234, 0.44),
    ];

    #[test]
    fn a_glint_moves_continuously_over_a_blink() {
        // A blink sweeps the lid across the eye in a tenth of a second, and the glint follows
        // what the lid leaves: between two samples it may move, shrink or fade (for its size) as
        // fast as the eye's outline moves, never jump while the eye stays put. Where the nearest edge of a
        // thin slit switches from the lid to the outline, the fit may step by a hair: never a
        // quarter of a pixel at the size drawn. Sampled a frame apart, and a sixteenth of that
        // while a blink runs.
        const FRAME: f64 = 1.0 / 250.0;
        for expression in [Expression::Error, Expression::Waiting, Expression::Busy] {
            for size in [FaceSize::Small, FaceSize::Large] {
                let hair = 0.25 * super::super::model::VIEW[2] / f64::from(size.side());
                let mut life = Life::new(5, expression, Head::Dome, TEAL, size);
                let mut last = life.draw(0.0, false);
                let mut blinked = false;
                let mut t = 0.0;
                while t < 9.0 {
                    t += if last.blink > 0.0 {
                        FRAME / 16.0
                    } else {
                        FRAME
                    };
                    let now = life.draw(t, false);
                    blinked |= now.blink > 0.9;
                    let eye = (0..2)
                        .flat_map(|i| last.visible[i].iter().zip(&now.visible[i]))
                        .map(|(p, q)| (p[0] - q[0]).hypot(p[1] - q[1]))
                        .fold(0.0, f64::max);
                    // Each eye apart: one blinks a hair after the other.
                    for slot in 0..2 {
                        let of = |d: &Drawing| -> Vec<(Vec<P>, f64, usize)> {
                            d.glints.iter().filter(|g| g.2 == slot).cloned().collect()
                        };
                        let (a, b) = (of(&last), of(&now));
                        if a.len() == b.len() {
                            // A glint's step counts as much as it shows: one faded out may be
                            // anywhere, one squeezed out of a closing slit slides along it.
                            for (g0, g1) in a.iter().zip(&b) {
                                let ((c0, r0), (c1, r1)) = (circle_of(&g0.0), circle_of(&g1.0));
                                let shows = g0.1.max(g1.1) / glint::OPACITY;
                                let moved = shows * (c1[0] - c0[0]).hypot(c1[1] - c0[1]);
                                assert!(
                                    moved <= 3.0 * eye + hair
                                        && shows * (r1 - r0).abs() <= 3.0 * eye + hair
                                        && (g1.1 - g0.1).abs()
                                            <= 6.0 * (eye + (r1 - r0).abs()) / r0.max(r1) + 0.02,
                                    "{expression:?} at {size:?}, {t:.4} s, the eye {eye:.4}: moved \
                                 {moved:.4}, radius {r0:.4} to {r1:.4}, shown {:.4} to {:.4}",
                                    g0.1,
                                    g1.1
                                );
                            }
                        } else {
                            let more = if a.len() > b.len() { a } else { b };
                            assert!(
                                more.iter().all(|g| g.1 < 0.05),
                                "{expression:?} at {size:?}, {t:.4} s: a glint shown at once {more:?}"
                            );
                        }
                    }
                    last = now;
                }
                assert!(blinked, "{expression:?} at {size:?} blinked");
            }
        }
    }

    #[test]
    fn a_glint_is_larger_or_dimmer_by_expression() {
        let main = |expression| {
            let mut life = Life::new(3, expression, Head::Circle, TEAL, FaceSize::Large);
            let drawing = life.draw(0.0, true);
            let (points, opacity, _) = &drawing.glints[0];
            let xs = points.iter().map(|p| p[0]);
            let width = xs.clone().fold(f64::MIN, f64::max) - xs.fold(f64::MAX, f64::min);
            (width, *opacity)
        };
        let (busy, asking, asleep) = (
            main(Expression::Busy),
            main(Expression::Asking),
            main(Expression::Asleep),
        );
        assert!(asking.0 > busy.0, "asking's is larger: {asking:?} {busy:?}");
        assert!(asleep.1 < busy.1, "asleep's is dimmer: {asleep:?} {busy:?}");
    }

    #[test]
    fn a_change_starts_from_what_is_on_screen() {
        let mut life = Life::new(5, Expression::Waiting, Head::Dome, TEAL, FaceSize::Large);
        life.set(Expression::Done, 1.0, false);
        let before = life.draw(1.3, false);
        // Mid-change, another: the first frame of it is where the face was.
        life.set(Expression::Error, 1.3, false);
        let after = life.draw(1.3, false);
        for (a, b) in before.eyes[0].iter().zip(&after.eyes[0]) {
            assert!((a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9);
        }
        assert!((before.place([16.0, 16.0])[1] - after.place([16.0, 16.0])[1]).abs() < 1e-9);
    }

    /// The mouth a face has at rest in `expression`, in units about its centre.
    fn mouth_at_rest(expression: Expression, size: FaceSize) -> (Vec<P>, f64) {
        let mut life = Life::new(3, expression, Head::Squircle, TEAL, size);
        life.set_mouth(true, 0.0, true);
        let (mouth, share) = life.sketch(0.0, true).mouth.expect("a mouth");
        assert_eq!(share, 1.0);
        (mouth.points.to_vec(), mouth.alpha)
    }

    /// Its width, its height, and how far its ends are below its middle.
    fn measure(points: &[P]) -> (f64, f64, f64) {
        let (x0, x1, y0, y1) = points.iter().fold(
            (f64::MAX, f64::MIN, f64::MAX, f64::MIN),
            |(x0, x1, y0, y1), p| (x0.min(p[0]), x1.max(p[0]), y0.min(p[1]), y1.max(p[1])),
        );
        // The ends are the first point and the one after the top edge; the middle, the centre
        // line under the top edge's middle point.
        let ends = (points[0][1] + points[model_top()][1]) / 2.0;
        let middle = (points[model_top() / 2][1] + points[model_top() + model_top() / 2][1]) / 2.0;
        (x1 - x0, y1 - y0, ends - middle)
    }

    fn model_top() -> usize {
        super::super::model::TOP
    }

    #[test]
    fn each_expression_has_its_own_mouth_at_rest() {
        let size = FaceSize::Large;
        let m = |e| measure(&mouth_at_rest(e, size).0);
        let (asleep, waiting, busy, asking) = (
            m(Expression::Asleep),
            m(Expression::Waiting),
            m(Expression::Busy),
            m(Expression::Asking),
        );
        let (offline, loading, done, error, blocked) = (
            m(Expression::Offline),
            m(Expression::Loading),
            m(Expression::Done),
            m(Expression::Error),
            m(Expression::Blocked),
        );
        let round = |(w, h, _): (f64, f64, f64)| h > 0.5 * w;
        assert!(round(asleep), "asleep: a small o {asleep:?}");
        assert!(round(asking), "asking: a round open o {asking:?}");
        assert!(round(loading), "loading: a small o {loading:?}");
        assert!(
            asking.0 > asleep.0 && asking.0 > loading.0,
            "asking's o is the widest"
        );
        for (name, line) in [
            ("waiting", waiting),
            ("busy", busy),
            ("offline", offline),
            ("done", done),
            ("error", error),
            ("blocked", blocked),
        ] {
            assert!(
                line.0 > 2.0 * (line.1 - line.2.abs()),
                "{name}: a line {line:?}"
            );
        }
        let unread = mouth_at_rest(Expression::Unread, size).0;
        let (left, right) = (unread[0], unread[model_top()]);
        assert!(
            right[1] < left[1] - 0.3,
            "unread: slanted {left:?} {right:?}"
        );
        assert!(busy.1 < 0.5 && busy.2.abs() < 1e-9, "busy: flat {busy:?}");
        assert!(error.2 > 0.5, "error: drooping {error:?}");
        assert!(
            done.2 < 0.0 && done.2 > -0.5,
            "done: its corners lifted a hair {done:?}"
        );
        assert!(blocked.0 < error.0, "blocked: tight");
        assert_eq!(
            mouth_at_rest(Expression::Offline, size).1,
            0.6,
            "offline: dim"
        );
        // At 16 px a round mouth is a dot, the others a short line, their wave cut.
        let tiny = |e| measure(&mouth_at_rest(e, FaceSize::Tiny).0);
        assert!(tiny(Expression::Asleep).0 < 2.5, "a dot");
        let (wavy, cut) = (error.1, tiny(Expression::Error).1);
        assert!(cut < wavy, "the wave at 35 %: {cut} {wavy}");
    }

    /// How far the sides of the mouth's box moved between two drawings, where it is drawn. A box,
    /// not the points: a stroked outline's corners take more or fewer points from one frame to
    /// the next.
    fn step(a: &Drawing, b: &Drawing) -> f64 {
        let bounds = |d: &Drawing, points: &[P]| {
            points.iter().map(|&p| d.place(p)).fold(
                [f64::MAX, f64::MAX, f64::MIN, f64::MIN],
                |[x0, y0, x1, y1], p| [x0.min(p[0]), y0.min(p[1]), x1.max(p[0]), y1.max(p[1])],
            )
        };
        let moved = |p: &[P], q: &[P]| {
            if p.is_empty() || q.is_empty() {
                return 0.0;
            }
            let (p, q) = (bounds(a, p), bounds(b, q));
            (0..4).map(|i| (p[i] - q[i]).abs()).fold(0.0, f64::max)
        };
        moved(&a.mouth, &b.mouth)
    }

    #[test]
    fn a_change_of_expression_morphs_the_mouth_without_a_jump() {
        // Each change, sampled: from a face in motion, through the change at 240 frames a second,
        // with another change in the middle of one in three, and the mouth turned off and on
        // again in one in five. Nothing moves more than a small step between two frames.
        const DT: f64 = 1.0 / 240.0;
        let mut worst: (f64, String) = (0.0, String::new());
        let mut combo = 0usize;
        for from in Expression::ALL {
            for to in Expression::ALL {
                combo += 1;
                let mut life = Life::new(combo as u32, from, Head::Circle, TEAL, FaceSize::Large);
                life.set_mouth(true, 0.0, true);
                let mut t = 0.0;
                let mut last = life.draw(t, false);
                while t < 4.0 {
                    t += DT;
                    if (t - 1.0).abs() < DT / 2.0 {
                        life.set(to, t, false);
                    }
                    if combo.is_multiple_of(3) && (t - 1.3).abs() < DT / 2.0 {
                        life.set(Expression::ALL[combo % 9], t, false);
                    }
                    if combo.is_multiple_of(5) && (t - 1.1).abs() < DT / 2.0 {
                        life.set_mouth(false, t, false);
                    }
                    if combo.is_multiple_of(5) && (t - 1.25).abs() < DT / 2.0 {
                        life.set_mouth(true, t, false);
                    }
                    let now = life.draw(t, false);
                    let moved = step(&last, &now);
                    if moved > worst.0 {
                        worst = (moved, format!("{from:?} to {to:?} at {t:.3}"));
                    }
                    last = now;
                }
            }
        }
        // A syllable opens the mouth in some 50 ms: a third of a unit a frame.
        assert!(worst.0 < 0.6, "a jump of {:.3} units: {}", worst.0, worst.1);
    }

    #[test]
    fn the_mouth_turned_on_or_off_grows_in_and_the_eyes_rise() {
        let mut life = Life::new(2, Expression::Busy, Head::Pill, TEAL, FaceSize::Large);
        let eyes_y =
            |d: &Drawing| d.eyes[0].iter().map(|p| p[1]).sum::<f64>() / d.eyes[0].len() as f64;
        let before = life.draw(0.0, true);
        life.set_mouth(true, 1.0, false);
        let half = life.draw(1.0 + VARIANT / 2.0, false);
        assert!(life.moving(1.0 + VARIANT / 2.0), "it moves while it grows");
        assert_eq!(life.draw(1.0 + VARIANT, false).mouth_alpha, 1.0);
        let on = life.draw(1.0 + VARIANT, true);
        assert!(
            half.mouth_alpha > 0.2 && half.mouth_alpha < 0.8,
            "{}",
            half.mouth_alpha
        );
        assert_eq!(on.mouth_alpha, 1.0);
        assert!(
            (eyes_y(&before) - eyes_y(&on) - MOUTH_EYES_UP).abs() < 1e-9,
            "the eyes rise by 1"
        );
        assert!(!life.mouth.running(1.0 + VARIANT + 0.01), "then rests");
        life.set_mouth(false, 3.0, false);
        assert_eq!(life.draw(3.0 + VARIANT, false).mouth_alpha, 0.0);
        // Reduced motion: there at once.
        life.set_mouth(true, 5.0, true);
        assert_eq!(life.draw(5.0, true).mouth_alpha, 1.0);
    }

    #[test]
    fn the_mouth_never_leaves_the_head_at_22_and_64_px() {
        // Each head and each change, sampled: the size, the seed and the change
        // turn with the combination; the mouth is turned on at the start, or in the middle of the
        // change in one in four.
        const SEEDS: [&str; 3] = ["mouth", "ada", "row-2"];
        let mut checked = 0;
        let mut combo = 0usize;
        for head in Head::ALL {
            for from in Expression::ALL {
                for to in Expression::ALL {
                    combo += 1;
                    if !combo.is_multiple_of(3) {
                        continue;
                    }
                    let size = [FaceSize::Small, FaceSize::Large][combo % 2];
                    let late = combo.is_multiple_of(7);
                    let mut life = Life::new(seed_of(SEEDS[combo % 3]), from, head, TEAL, size);
                    if !late {
                        life.set_mouth(true, 0.0, true);
                    }
                    let mut t: f64 = 0.0;
                    while t < 6.0 {
                        if (t - 1.0).abs() < 1e-9 {
                            life.set(to, t, false);
                        }
                        if late && (t - 1.2).abs() < 1e-9 {
                            life.set_mouth(true, t, false);
                        }
                        let drawing = life.draw(t, false);
                        if let Some(p) = drawing.mouth.iter().find(|&&p| !inside(p, &drawing.head))
                        {
                            panic!(
                                "the mouth at {p:?}: {head:?} at {size:?}, {from:?} to {to:?} at {t:.2}"
                            );
                        }
                        if !late || t > 1.2 + VARIANT {
                            assert!(!drawing.mouth.is_empty(), "{head:?} {to:?}");
                        }
                        checked += 1;
                        t = ((t + if t < 3.0 { 0.05 } else { 0.4 }) * 1e6).round() / 1e6;
                    }
                }
            }
        }
        assert!(checked > 10_000, "{checked}");
    }

    /// The acts a face of `seed` plays in `expression` over `seconds`, drawn as a window does.
    fn acts_of(seed: u32, expression: Expression, seconds: f64) -> Vec<(Act, usize, f64)> {
        let mut life = Life::new(seed, expression, Head::Egg, TEAL, FaceSize::Row);
        let mut acts: Vec<(Act, usize, f64)> = Vec::new();
        for frame in 0..(seconds * 20.0) as usize {
            life.sketch(frame as f64 * 0.05, false);
            if let Some(act) = life.act().filter(|act| acts.last() != Some(act)) {
                acts.push(act);
            }
        }
        acts
    }

    #[test]
    fn the_same_seed_gives_the_same_acts_and_two_faces_do_not_move_together() {
        for expression in Expression::ALL {
            let one = acts_of(1, expression, 120.0);
            assert_eq!(one, acts_of(1, expression, 120.0), "{expression:?}");
            if expression_def(expression).life.is_some() {
                assert!(one.len() > 5, "{expression:?} lives: {one:?}");
                assert_ne!(one, acts_of(2, expression, 120.0), "{expression:?}");
            } else {
                assert!(one.is_empty(), "{expression:?} has no act: {one:?}");
            }
        }
    }

    #[test]
    fn an_act_never_comes_twice_in_a_row() {
        for expression in Expression::ALL {
            for seed in 0..5 {
                let acts = acts_of(seed, expression, 300.0);
                for pair in acts.windows(2) {
                    assert_ne!(pair[0].0, pair[1].0, "{expression:?}: {acts:?}");
                }
            }
        }
    }

    #[test]
    fn a_face_at_rest_draws_nothing_between_two_acts() {
        for expression in [
            Expression::Awake,
            Expression::Asleep,
            Expression::Waiting,
            Expression::Error,
            Expression::Blocked,
            Expression::Offline,
        ] {
            let mut life = Life::new(3, expression, Head::Pill, TEAL, FaceSize::Row);
            life.set_mouth(true, 0.0, true);
            let (mut moved, mut frames) = (0, 0);
            let mut last = life.sketch(1.0, false);
            for frame in 1..6000 {
                let t = 1.0 + frame as f64 / 60.0;
                let due = life.next_event(t - 1.0 / 60.0, false);
                let moving = life.moving(t - 1.0 / 60.0);
                let now = life.sketch(t, false);
                frames += 1;
                if moving || due.is_some_and(|due| due <= t) {
                    moved += 1;
                } else {
                    assert_eq!(
                        now, last,
                        "{expression:?} at {t:.2}: a move nothing asked for"
                    );
                }
                last = now;
            }
            assert!(
                moved * 2 < frames,
                "{expression:?} moves {moved} of {frames}"
            );
            assert_eq!(
                moved > 0,
                expression != Expression::Offline,
                "{expression:?}"
            );
        }
    }

    #[test]
    fn an_unread_face_is_tired_after_ten_minutes_whenever_it_is_first_drawn() {
        let lids = |since: f64, t: f64| {
            let mut life = Life::new(6, Expression::Awake, Head::Dome, TEAL, FaceSize::Row);
            life.say(Expression::Unread, since, 0.0, false);
            life.sketch(t, false);
            life.sketch(t + TIRED_IN + 0.1, false);
            life.is_tired(t)
        };
        assert!(!lids(0.0, 599.0), "impatient");
        assert!(lids(0.0, 600.0), "tired");
        assert!(lids(-900.0, 3.0), "a message that came before the window");
        // And it only sighs from then on.
        let mut life = Life::new(6, Expression::Unread, Head::Dome, TEAL, FaceSize::Row);
        life.say(Expression::Unread, -700.0, 0.0, false);
        for frame in 0..2000 {
            life.sketch(frame as f64 * 0.05, false);
            if let Some((act, ..)) = life.act() {
                assert_eq!(act, Act::BigSigh);
            }
        }
    }

    #[test]
    fn an_unread_face_after_a_turn_is_tired_ten_minutes_after_the_message_not_after_the_turn() {
        let mut life = Life::new(6, Expression::Awake, Head::Dome, TEAL, FaceSize::Row);
        // The message came 400 s before the turn ends, in the middle of it: said with the busy
        // face, which reads no time.
        life.say(Expression::Busy, -400.0, 0.0, false);
        assert!(!life.is_tired(10_000.0), "busy is never tired");
        life.say(Expression::Unread, -400.0, 100.0, false);
        assert_eq!(life.shows(), Expression::Unread);
        // Ten minutes after the message is 200 s from now, not 600 s.
        assert!(!life.is_tired(199.0));
        assert!(life.is_tired(200.0));
    }

    #[test]
    fn a_reaction_plays_once_over_a_state_and_never_over_asking() {
        let mut life = Life::new(4, Expression::Busy, Head::Tv, TEAL, FaceSize::Row);
        life.react(Expression::Done, 10.0, false);
        assert_eq!(life.shows(), Expression::Done);
        // The state may change under it: it is shown once the reaction is over.
        life.say(Expression::Unread, 11.0, 11.0, false);
        assert_eq!(life.shows(), Expression::Done);
        assert_eq!(life.next_event(12.9, true), Some(10.0 + DONE_PLAYS));
        life.settle(10.0 + DONE_PLAYS, false);
        assert_eq!(life.shows(), Expression::Unread);
        life.settle(20.0, false);
        assert_eq!(life.shows(), Expression::Unread, "once");
        // Asking cuts one short, and none starts over it.
        life.react(Expression::Error, 50.0, false);
        life.say(Expression::Asking, 51.0, 51.0, false);
        assert_eq!(life.shows(), Expression::Asking);
        life.react(Expression::Done, 90.0, false);
        assert_eq!(life.shows(), Expression::Asking);
    }

    #[test]
    fn nothing_is_drawn_beside_a_face() {
        // The drawing is the head, the eyes with their glints and the mouth: taken apart whole, so
        // that a part added to it is named here. What is drawn in it stays within the head.
        for expression in Expression::ALL {
            for size in SIZES {
                let mut life = Life::new(8, expression, Head::Squircle, TEAL, size);
                life.set_mouth(true, 0.0, true);
                let drawing = life.draw(0.0, true);
                assert_eq!(outside(&drawing), None, "{expression:?} at {size:?}");
                let Drawing {
                    head,
                    eyes,
                    eye_rgb,
                    glints,
                    mouth,
                    rgb: _,
                    alpha: _,
                    visible: _,
                    mouth_alpha: _,
                    blink: _,
                    translate: _,
                    roll: _,
                    scale: _,
                    base: _,
                    fit,
                    // What says who the bot is, never its state: none unless it is given.
                    back,
                    over,
                    under,
                    within,
                    front,
                } = drawing;
                assert_eq!(fit, [1.0, 0.0]);
                assert_eq!(eye_rgb, [EYE_INK; 2], "dark, as before");
                assert!(back.is_empty() && over.is_empty() && front.is_empty());
                assert!(under.iter().chain(&within).all(Vec::is_empty));
                assert!(!head.is_empty() && eyes.iter().all(|eye| !eye.is_empty()));
                assert!(glints.len() <= 4 && mouth.iter().all(|&p| inside(p, &head)));
            }
        }
    }

    #[test]
    fn a_face_has_no_mouth_by_default() {
        for expression in Expression::ALL {
            let mut life = Life::new(8, Expression::Busy, Head::Egg, TEAL, FaceSize::Small);
            life.set(expression, 0.5, false);
            for i in 0..60 {
                let drawing = life.draw(i as f64 * 0.05, false);
                assert!(drawing.mouth.is_empty() && drawing.mouth_alpha == 0.0);
            }
        }
    }
}

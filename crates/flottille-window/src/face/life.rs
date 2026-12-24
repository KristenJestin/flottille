//! What a face is at a time: its expression's pose, a change under way, the entry beat of the new
//! expression, the blinks and the acts it lives by (`acts.rs`), as the prototype's model says. Time
//! is in seconds since the face was first drawn. [`Life::draw`] gives the outlines to paint, in the
//! 32-unit square of the head, and the head's transform. A mouth, when the look has one, is part of
//! it: each expression's own, mixed from the mouth on screen as the eyes are.

use gpui_design_system::motion::{COVER, ease_out_cubic};

use super::acts::{Act, Acts, BACK_KEYS, KEYS, Key, POSE_KEYS, Playing};
use super::geometry::{circle, fit_glint, grow, smooth};
use super::model::{
    CLOSED_WEIGHT, DONE, Detail, EYE_ANGLE, EYE_INK, EYE_POINTS, ExpressionDef, Eye, HEAD_POINTS,
    MouthMotion, NEUTRAL, P, Rng, SQUINT, START, TURN, bump, change_length, clamp01, detail,
    expression_def, glint, head_def, in_cubic, in_out_back, lerp, mouth_def, out_back, out_cubic,
    smooth as smoothstep, timing::*,
};
use super::{Expression, FaceSize, Head};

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
    eye: EyeShape,
    mouth: Mouth,
}

fn target(expression: Expression, d: &Detail) -> Target {
    let e = expression_def(expression);
    let m = mouth_def(expression);
    let mut shape = m.shape;
    shape.wave *= d.mouth_wave;
    Target {
        pose: pose_of(&e),
        eye: e.eye.outline(d.lid),
        mouth: Mouth {
            points: shape.outline().map(|[x, y]| [x * d.mouth, y * d.mouth]),
            alpha: m.alpha,
            weight: m.weight,
        },
    }
}

/// What the face is at a time but the blink: its pose, its eyes, what its act does to its mouth,
/// and how far the change is, `ko` for the outlines, `ks` for the tones.
struct Now {
    pose: Pose,
    eye: EyeShape,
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

/// The head's outline and where its eyes sit, mixed as a whole when the head changes.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shape {
    points: [P; HEAD_POINTS],
    eyes_y: f64,
    spread: f64,
    mouth_y: f64,
    base: f64,
}

impl Shape {
    fn of(head: Head) -> Self {
        let def = head_def(head);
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
    fn top_at(&self, x: f64) -> f64 {
        self.crossed(0, x).fold(f64::INFINITY, f64::min)
    }

    /// Its half width at `y`.
    fn half_at(&self, y: f64) -> f64 {
        self.crossed(1, y).fold(0.0, |w, x| w.max((x - 16.0).abs()))
    }
}

/// A value that eases to a new one from wherever it was: a head that morphs, a colour that
/// changes. They move as the window's palette does when the theme changes (the kit's
/// [`COVER`](gpui_design_system::motion::COVER), on its ease-out), so a colour that follows the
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

/// What a size changes of a life: the outlines of its eyes and its mouth, tuned for it. What the
/// face does, and when, is the same at every size.
#[derive(Clone, Debug)]
struct Tuned {
    size: FaceSize,
    detail: Detail,
    from: (EyeShape, Mouth),
    to: (EyeShape, Mouth),
    mouth_now: Mouth,
}

/// What a face is, over time.
#[derive(Clone, Debug)]
pub(crate) struct Life {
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
    /// The state said, which a reaction plays over, when it began, and until when the reaction
    /// plays.
    said: Expression,
    said_since: f64,
    reacts_till: Option<f64>,
}

/// What a face's drawing is built from at one time: two equal sketches build the same drawing,
/// so a face whose sketch did not change keeps the drawing it has.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Sketch {
    pose: Pose,
    eye: EyeShape,
    blink: [f64; 2],
    shape: Shape,
    rgb: Rgb,
    /// The mouth, and its share, while it shows.
    mouth: Option<(Mouth, f64)>,
}

/// What the face is drawn as at one time: outlines in the 32-unit square of the head, before the
/// head's transform, which [`Drawing::place`] applies.
#[derive(Clone, Debug, Default)]
pub(crate) struct Drawing {
    pub head: Vec<P>,
    /// The head's colour, 0–255 sRGB, and the opacity of the whole face.
    pub rgb: [f64; 3],
    pub alpha: f64,
    /// Each eye as filled and stroked, and its glints with their white's opacity (none once
    /// faded out) and their eye.
    pub eyes: [Vec<P>; 2],
    pub glints: Vec<(Vec<P>, f64, usize)>,
    /// What the lids leave of each eye, inside its stroke: what a glint is fitted to.
    #[cfg_attr(not(test), allow(dead_code))]
    pub visible: [Vec<P>; 2],
    /// The mouth as filled and stroked, empty when there is none, and its ink's opacity.
    pub mouth: Vec<P>,
    pub mouth_alpha: f64,
    /// The blink's lid, for the tests.
    #[cfg_attr(not(feature = "test-support"), allow(dead_code))]
    pub blink: f64,
    translate: [f64; 2],
    roll: f64,
    scale: [f64; 2],
    base: f64,
}

impl Drawing {
    /// How far the head is tilted, in degrees.
    #[cfg_attr(not(feature = "test-support"), allow(dead_code))]
    pub(crate) fn tilt(&self) -> f64 {
        self.roll
    }

    /// The head as it is filled, even-odd: whole, or, of a face that lets what is behind it show,
    /// with its eyes and its mouth cut out of it, so that they are as dim as it is and not dimmer.
    pub(crate) fn ground(&self) -> Vec<&[P]> {
        let mut outlines = vec![&self.head[..]];
        if self.alpha < 1.0 {
            outlines.extend(self.eyes.iter().map(|eye| &eye[..]));
            outlines.extend((!self.mouth.is_empty()).then_some(&self.mouth[..]));
        }
        outlines
    }

    /// The mouth's colour and opacity: over a head cut out under it, its ink is mixed with the
    /// head's colour.
    pub(crate) fn mouth_ink(&self) -> (Rgb, f64) {
        if self.alpha < 1.0 {
            let mixed = [0, 1, 2].map(|i| lerp(self.rgb[i], EYE_INK[i], self.mouth_alpha));
            (mixed, 1.0)
        } else {
            (EYE_INK, self.mouth_alpha)
        }
    }

    /// A point of the head's square where it is drawn: scaled and tilted about the base, moved.
    pub(crate) fn place(&self, [x, y]: P) -> P {
        let (cx, cy) = (16.0, self.base);
        let (x, y) = ((x - cx) * self.scale[0], (y - cy) * self.scale[1]);
        let (s, c) = self.roll.to_radians().sin_cos();
        [
            cx + x * c - y * s + self.translate[0],
            cy + x * s + y * c + self.translate[1],
        ]
    }
}

/// The 0–255 sRGB of a colour.
pub(crate) type Rgb = [f64; 3];

/// A seed for a face from its name: the same face, the same life.
pub(crate) fn seed_of(name: &str) -> u32 {
    name.bytes().fold(0x811c_9dc5_u32, |h, b| {
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    })
}

impl Life {
    pub(crate) fn new(seed: u32, state: Expression, head: Head, rgb: Rgb, size: FaceSize) -> Self {
        let d = detail(size);
        let mut rand = Rng::new(seed);
        let first = target(state, &d);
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
            head: Tween::at_rest(Shape::of(head)),
            head_now: head,
            colour: Tween::at_rest(rgb),
            mouth: Ease::at_rest(0.0, VARIANT),
            done: Ease::at_rest(if state == Expression::Done { 1.0 } else { 0.0 }, VARIANT),
            done_t0: -100.0,
            tired: Ease::at_rest(0.0, TIRED_IN),
            said: state,
            said_since: 0.0,
            reacts_till: None,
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
    pub(crate) fn tune(&mut self, size: FaceSize) {
        if size == self.size {
            return;
        }
        let next = match self.others.iter().position(|other| other.size == size) {
            Some(at) => self.others.swap_remove(at),
            None => {
                let detail = detail(size);
                let [from, to] = [self.prev, self.state].map(|e| target(e, &detail));
                Tuned {
                    size,
                    detail,
                    from: (from.eye, from.mouth),
                    to: (to.eye, to.mouth),
                    mouth_now: to.mouth,
                }
            }
        };
        self.others.push(Tuned {
            size: self.size,
            detail: self.detail,
            from: (self.from.eye, self.from.mouth),
            to: (self.to.eye, self.to.mouth),
            mouth_now: self.mouth_now,
        });
        (self.size, self.detail) = (next.size, next.detail);
        (self.from.eye, self.from.mouth) = next.from;
        (self.to.eye, self.to.mouth) = next.to;
        self.mouth_now = next.mouth_now;
    }

    /// What it shows now: the state said, or the reaction that plays over it.
    #[cfg_attr(not(feature = "test-support"), allow(dead_code))]
    pub(crate) fn shows(&self) -> Expression {
        self.state
    }

    /// The state said is `state`, since `since` (which only an unread message's face reads). A
    /// reaction that plays holds it back, but asking and what stops the bot are shown at once.
    /// `jump` (reduced motion) is there at once.
    pub(crate) fn say(&mut self, state: Expression, since: f64, t: f64, jump: bool) {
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
    pub(crate) fn react(&mut self, kind: Expression, t: f64, jump: bool) {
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
    pub(crate) fn settle(&mut self, t: f64, jump: bool) {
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
                let eye = mix_points(&other.from.0, &other.to.0, now.ko);
                other.from = (eye, other.mouth_now);
            }
        }
        self.prev = self.state;
        self.state = state;
        self.to = target(state, &self.detail);
        for other in &mut self.others {
            let to = target(state, &other.detail);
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
    pub(crate) fn set_mouth(&mut self, on: bool, t: f64, jump: bool) {
        self.mouth.set(if on { 1.0 } else { 0.0 }, t, jump);
    }

    pub(crate) fn set_head(&mut self, head: Head, t: f64, jump: bool) {
        if head == self.head_now {
            return;
        }
        self.head_now = head;
        let now = self.head.from.mix(&self.head.to, self.head.share(t));
        self.head = Tween {
            from: now,
            to: Shape::of(head),
            t0: if jump { f64::NEG_INFINITY } else { t },
        };
    }

    pub(crate) fn set_colour(&mut self, rgb: Rgb, t: f64, jump: bool) {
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

    /// How far the change under way is, 0 to 1.
    #[cfg_attr(not(feature = "test-support"), allow(dead_code))]
    pub(crate) fn progress(&self, t: f64) -> f64 {
        clamp01((t - self.t0) / self.len)
    }

    /// How far the head's last change is, 0 to 1.
    #[cfg_attr(not(feature = "test-support"), allow(dead_code))]
    pub(crate) fn head_progress(&self, t: f64) -> f64 {
        self.head.share(t)
    }

    /// Whether anything moves at `t` and needs the next frame. Nothing does between two acts, nor
    /// while a glance or a held part of an act holds.
    pub(crate) fn moving(&self, t: f64) -> bool {
        let acts = self.playing.as_ref().is_some_and(|act| {
            let d = (t - act.t0) * act.speed;
            act.score.moves.iter().any(|m| (m[0]..=m[1]).contains(&d))
        });
        t < self.busy_till
            || acts
            || self.blink.running(t)
            || (self.glances() && t - self.gaze.t0 < GLANCE)
            || self.head.running(t)
            || self.colour.running(t)
            || self.mouth.running(t)
            || self.done.running(t)
            || self.tired.running(t)
    }

    /// Whether what moves at `t` is only an act of an expression that lasts, at rest or stuck: a
    /// slow one (a look aside, a breath), of which fewer frames are drawn. A blink, a change, what
    /// a bot at work does and the start of an unread message are quick, and so is asking's glance.
    pub(crate) fn at_ease(&self, t: f64) -> bool {
        let lasts = match self.state {
            Expression::Awake
            | Expression::Asleep
            | Expression::Waiting
            | Expression::Blocked
            | Expression::Error => true,
            Expression::Unread => self.is_tired(t),
            _ => false,
        };
        lasts
            && t >= self.busy_till
            && !self.blink.running(t)
            && !self.head.running(t)
            && !self.colour.running(t)
            && !self.mouth.running(t)
            && !self.done.running(t)
    }

    /// When the next event of a face at rest is due (a blink, an act or the next move of one, a
    /// glance, the end of a reaction), if it has one. With reduced motion only a reaction ends.
    pub(crate) fn next_event(&self, t: f64, still: bool) -> Option<f64> {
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
    pub(crate) fn wake(&mut self, t: f64) {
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
        let (kb, ko) = match calm {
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
        let pose = std::array::from_fn(|i| {
            let k = if i < BACK_KEYS { kb } else { ks };
            lerp(self.from.pose[i], self.to.pose[i], k) + act[i] * ks + entry[i]
        });
        Now {
            pose,
            eye: mix_points(&self.from.eye, &self.to.eye, ko),
            act,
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
        let Some(life) = expression_def(self.state).life else {
            return out;
        };
        if t >= self.act_at {
            let (playing, next) = self.acts.next(
                self.state,
                &life,
                self.opening.take(),
                t - self.since,
                t,
                &mut self.rand,
            );
            self.playing = Some(playing);
            self.act_at = next;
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
        match def.motion {
            MouthMotion::Still => {}
            MouthMotion::Follow(follow) => dx = follow * gx,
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
            }
        }
        let of = |key: Key| act[key as usize];
        let round = clamp01(of(Key::MRound));
        m.w = lerp(m.w * (1.0 + of(Key::MWide)), 0.6, round);
        m.top = lerp(m.top, 0.5, round) + of(Key::MOpen);
        m.bottom = lerp(m.bottom, 0.5, round) + of(Key::MOpen);
        m.tilt *= 1.0 - round;
        m.curve *= 1.0 - round;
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
            let r = &mut self.rand;
            self.blink.start = t;
            self.blink.lag = match e.life {
                Some(_) => r.within([0.0, BLINK_LAG]),
                None => 0.0,
            };
            self.blink.late = usize::from(r.next() >= 0.5);
            self.blink.double = r.next() < double;
            let next = lerp(between[0], between[1], r.next().powf(BLINK_INTERVAL_BIAS));
            self.blink.next = t + next * if tired { 3.0 } else { 1.0 };
        }
        self.blink.lids(t)
    }

    /// The face at `t`. `still` draws the expression at rest (reduced motion: no blink, no act).
    /// The window sketches and builds apart, to keep a drawing whose sketch did not change.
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
    pub(crate) fn sketch(&mut self, t: f64, still: bool) -> Sketch {
        let now = match still {
            true => Now {
                pose: self.to.pose,
                eye: self.to.eye,
                act: [0.0; KEYS],
                ko: 1.0,
                ks: 1.0,
            },
            false => self.now(t),
        };
        let (mut pose, mut eye) = (now.pose, now.eye);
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
        Sketch {
            pose,
            eye,
            blink,
            shape,
            rgb,
            mouth: (share > 0.0).then_some((self.mouth_now, share)),
        }
    }

    /// The drawing of `sketch`: the outlines, smoothed and stroked, which costs.
    pub(crate) fn build(&self, sketch: &Sketch) -> Drawing {
        let Sketch {
            pose,
            eye: eye_shape,
            blink,
            shape,
            rgb,
            mouth,
        } = sketch;
        let q = |key: Key| pose[key as usize];
        let d = self.detail;
        let grey = clamp01(q(Key::Grey));
        let rgb = [0, 1, 2].map(|i| lerp(rgb[i], NEUTRAL[i], grey));
        let lids = blink.map(|blink| clamp01(q(Key::Lid) + blink));

        let yaw = (q(Key::Yaw) * d.gain).clamp(-1.0, 1.0);
        let pitch = (q(Key::Pitch) * d.gain).clamp(-1.0, 1.0);
        let roll = q(Key::Roll) * d.gain;
        let (gx, gy) = (q(Key::Gx).clamp(-1.0, 1.0), q(Key::Gy).clamp(-1.0, 1.0));
        let share = mouth.map_or(0.0, |(_, share)| share);

        // The eyes sit round the head: turned aside, one comes nearer the middle, the other goes
        // round it, narrower.
        let turned = yaw * TURN;
        let reach = shape.spread * d.spread / EYE_ANGLE.sin();
        let stroke = |lid: f64| lerp(q(Key::Weight), CLOSED_WEIGHT, lid) * d.weight;
        let widest = stroke(lids[0].max(lids[1]));
        let round = Eye::Round.outline(1.0);
        let half = eye_shape.iter().fold((f64::MAX, f64::MIN), |(lo, hi), p| {
            (lo.min(p[0]), hi.max(p[0]))
        });
        let size = (1.0 + q(Key::Grow)) * d.eye;
        // Each eye's outline, the place its glints are put from and its radii.
        let mut eyes = [-1.0, 1.0].map(|side: f64| {
            let slot = usize::from(side > 0.0);
            let own = |keys: [Key; 2]| q(keys[slot]);
            let angle = side * EYE_ANGLE + turned;
            let narrow = (angle.cos() / EYE_ANGLE.cos()).max(0.3);
            let cx = 16.0 + angle.sin() * reach + gx * 1.6 + own([Key::LagL, Key::LagR]);
            let cy = shape.eyes_y - MOUTH_EYES_UP * share
                + pitch * 1.6
                + gy * 1.3
                + q(Key::Drop)
                + own([Key::EyL, Key::EyR]);
            // A lid that lifts: this eye goes towards the open one.
            let open = mix_points(eye_shape, &round, clamp01(own([Key::OpL, Key::OpR])));
            let scaled = open.map(|[x, y]| [x * side * size, y * size]);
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
            let rx = 0.5 * (half.1 - half.0) * size;
            let centre = [cx, cy + sink + mid * lid];
            (outline, centre, rx * narrow, rx * 1.03 * (1.0 - lid))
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
        for (outline, centre, ..) in &mut eyes {
            centre[0] -= over;
            for p in outline {
                p[0] -= over;
            }
        }

        let mut glints = Vec::new();
        let mut visible: [Vec<P>; 2] = Default::default();
        let mut inked: [Vec<P>; 2] = Default::default();
        for (slot, (outline, [cx, cy], rx, ry)) in eyes.iter().enumerate() {
            let (lid, outline) = (lids[slot], smooth(outline));
            inked[slot] = grow(&outline, stroke(lid).max(0.1));

            // The glints: up and right on the round eye, sliding a little against the gaze,
            // smaller as the lids close, fitted to what the lids leave of the eye
            // ([`fit_glint`]): moved off the edge, shrunk to the room left, faded when too
            // little shows. Never a sliver cut by a lid.
            let amount = clamp01(q(Key::Glint));
            let size = lerp(glint::DIM_SIZE, 1.0, amount) * q(Key::Glint).max(1.0) * d.glint;
            let open = (1.0 - lid).powf(glint::LID_POWER);
            let show = if d.glint > 0.0 {
                glint::OPACITY * amount * clamp01(open * 3.0)
            } else {
                0.0
            };
            let r = rx * glint::RADIUS * size * open;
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
                if d.glint2 {
                    put(
                        glint::SECOND_AT,
                        r * glint::SECOND_RADIUS,
                        glint::SECOND_OPACITY,
                    );
                }
            }
            visible[slot] = outline;
        }

        // The mouth: inside the head's transform, so it turns, tilts, bobs and squashes with it;
        // it grows in with its share.
        let (mouth, mouth_alpha) = match mouth {
            Some((m, share)) if clamp01(share * m.alpha) > 0.001 => {
                let grown = lerp(MOUTH_GROW_FROM, 1.0, *share);
                let mx = 16.0 + turned.sin() * shape.spread * 1.15 + gx * 0.6;
                let my = shape.mouth_y + pitch * 2.2;
                let narrow = turned.cos().max(0.6);
                let outline = m
                    .points
                    .map(|[x, y]| [mx + x * grown * narrow, my + y * grown]);
                let width = (m.weight * grown).max(0.1) * d.weight;
                (grow(&smooth(&outline), width), clamp01(share * m.alpha))
            }
            _ => (Vec::new(), 0.0),
        };

        Drawing {
            head: smooth(&shape.points),
            rgb,
            alpha: clamp01(q(Key::Alpha)),
            eyes: inked,
            glints,
            visible,
            mouth,
            mouth_alpha,
            blink: blink[0].max(blink[1]),
            translate: [q(Key::Hx) + yaw * 0.9, q(Key::Bob) + pitch * 0.6],
            roll,
            scale: [q(Key::Sx), q(Key::Sy)],
            base: shape.base,
        }
    }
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
                let q = smoothstep((d - at - act.follow) / FOLLOW_ACT);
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
            smoothstep(u / rise)
        } else if u < rise + hold {
            1.0
        } else {
            1.0 - smoothstep((u - rise - hold) / fall)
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

    #[test]
    fn a_new_colour_eases_as_the_theme_cross_fades() {
        use gpui_design_system::motion::{COVER, Motion};
        // The theme's palette moves over COVER with the kit's easing: a face's colour that
        // follows it moves on the same curve, never behind it.
        let red: Rgb = [229.0, 83.0, 75.0];
        let mut life = Life::new(7, Expression::Asleep, Head::Dome, TEAL, FaceSize::Small);
        let at = 10.0;
        life.set_colour(red, at, false);
        let start = std::time::Instant::now();
        let mut theme = Motion::settled(0.0);
        theme.animate(1.0, COVER, start, false);
        for step in 0..=10 {
            let gone = COVER.mul_f64(f64::from(step) / 10.0);
            let k = f64::from(theme.value(start + gone));
            let drawn = life.draw(at + gone.as_secs_f64(), false).rgb;
            for i in 0..3 {
                let theirs = TEAL[i] + (red[i] - TEAL[i]) * k;
                assert!(
                    (drawn[i] - theirs).abs() < 0.5,
                    "{step}/10 of COVER: {drawn:?}, the theme's curve says {k}"
                );
            }
        }
    }

    #[test]
    fn a_new_head_eases_as_the_kits_motion_does() {
        use gpui_design_system::motion::{COVER, ease_out_cubic};
        let mut life = Life::new(7, Expression::Asleep, Head::Dome, TEAL, FaceSize::Small);
        let at = 10.0;
        life.set_head(Head::Cloud, at, false);
        for step in 0..=10 {
            let x = f64::from(step) / 10.0;
            let share = life.head_progress(at + x * COVER.as_secs_f64());
            assert!(
                (share - f64::from(ease_out_cubic(x as f32))).abs() < 1e-3,
                "{step}/10 of COVER: {share}"
            );
        }
    }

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
                } = drawing;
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

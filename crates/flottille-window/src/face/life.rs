//! What a face is at a time: its expression's pose, a change under way, the entry beat of the new
//! expression, the blinks and the idle life, as the prototype's model says. Time is in seconds
//! since the face was first drawn. [`Life::draw`] gives the outlines to paint, in the 32-unit
//! square of the head, and the head's transform.

use gpui_design_system::motion::{COVER, ease_out_cubic};

use super::geometry::{band, circle, fit_glint, grow, smooth};
use super::model::{
    CLOSED_WEIGHT, Detail, EYE_POINTS, ExpressionDef, HEAD_POINTS, Idle, NEUTRAL, P, Rng, bump,
    change_length, clamp01, detail, expression_def, fbm, glint, head_def, in_cubic, in_out_back,
    lerp, out_back, out_cubic, smooth as smoothstep, timing::*,
};
use super::{Expression, FaceSize, Head};

/// The numbers of a pose. A resting pose has `sx = sy = 1`; an offset (the idle life, an entry
/// beat) is added to it, zero where it says nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Pose {
    yaw: f64,
    pitch: f64,
    roll: f64,
    gx: f64,
    gy: f64,
    bob: f64,
    hx: f64,
    sx: f64,
    sy: f64,
    drop: f64,
    lid: f64,
    alpha: f64,
    grey: f64,
    weight: f64,
    glint: f64,
    load: f64,
}

impl Pose {
    fn of(e: &ExpressionDef) -> Self {
        let l = e.look;
        Self {
            yaw: l.yaw,
            pitch: l.pitch,
            roll: l.roll,
            gx: l.gx,
            gy: l.gy,
            bob: l.bob,
            hx: l.hx,
            sx: l.sx,
            sy: l.sy,
            drop: l.drop,
            lid: 0.0,
            alpha: e.alpha,
            grey: e.grey,
            weight: e.weight,
            glint: e.glint,
            load: l.load,
        }
    }

    /// `from` towards `to`: the head and gaze numbers by `kb`, the tones by `ks`, then `life`
    /// weighted by `ks` and `entry` on top.
    fn mix(from: &Self, to: &Self, kb: f64, ks: f64, life: &Self, entry: &Self) -> Self {
        let b = |f: fn(&Self) -> f64| lerp(f(from), f(to), kb) + f(life) * ks + f(entry);
        let s = |f: fn(&Self) -> f64| lerp(f(from), f(to), ks) + f(life) * ks + f(entry);
        Self {
            yaw: b(|p| p.yaw),
            pitch: b(|p| p.pitch),
            roll: b(|p| p.roll),
            gx: b(|p| p.gx),
            gy: b(|p| p.gy),
            bob: b(|p| p.bob),
            hx: b(|p| p.hx),
            sx: b(|p| p.sx),
            sy: b(|p| p.sy),
            drop: b(|p| p.drop),
            lid: s(|p| p.lid),
            alpha: s(|p| p.alpha),
            grey: s(|p| p.grey),
            weight: s(|p| p.weight),
            glint: s(|p| p.glint),
            load: s(|p| p.load),
        }
    }
}

type EyeShape = [P; EYE_POINTS];

/// A pose and the eye outline it has.
#[derive(Clone, Copy, Debug)]
struct Target {
    pose: Pose,
    eye: EyeShape,
}

fn target(expression: Expression, d: &Detail) -> Target {
    let e = expression_def(expression);
    Target {
        pose: Pose::of(&e),
        eye: e.eye.outline(d.lid),
    }
}

/// The head's outline and where its eyes sit, mixed as a whole when the head changes.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shape {
    points: [P; HEAD_POINTS],
    eyes_y: f64,
    spread: f64,
    base: f64,
}

impl Shape {
    fn of(head: Head) -> Self {
        let def = head_def(head);
        Self {
            points: def.outline(),
            eyes_y: def.eyes_y,
            spread: def.spread,
            base: def.base,
        }
    }

    fn mix(&self, other: &Self, k: f64) -> Self {
        let mut points = self.points;
        for (p, q) in points.iter_mut().zip(&other.points) {
            *p = [lerp(p[0], q[0], k), lerp(p[1], q[1], k)];
        }
        Self {
            points,
            eyes_y: lerp(self.eyes_y, other.eyes_y, k),
            spread: lerp(self.spread, other.spread, k),
            base: lerp(self.base, other.base, k),
        }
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
}

/// One blink's lid, `d` seconds after it began.
fn one_blink(d: f64) -> f64 {
    if d < 0.0 {
        0.0
    } else if d < BLINK_CLOSE {
        in_cubic(d / BLINK_CLOSE)
    } else if d < BLINK_CLOSE + BLINK_HOLD {
        1.0
    } else if d < BLINK_CLOSE + BLINK_HOLD + BLINK_OPEN {
        1.0 - out_cubic((d - BLINK_CLOSE - BLINK_HOLD) / BLINK_OPEN)
    } else {
        0.0
    }
}

const ONE_BLINK: f64 = BLINK_CLOSE + BLINK_HOLD + BLINK_OPEN;

/// Where the eyes look and where the head follows: a saccade, then the head after it.
#[derive(Clone, Copy, Debug)]
struct Gaze {
    from: [f64; 2],
    to: [f64; 2],
    head_from: [f64; 2],
    t0: f64,
    at: f64,
}

impl Gaze {
    fn eyes(&self, t: f64) -> [f64; 2] {
        let k = out_back((t - self.t0) / SACCADE, SACCADE_S);
        [
            lerp(self.from[0], self.to[0], k),
            lerp(self.from[1], self.to[1], k),
        ]
    }

    fn head(&self, t: f64) -> [f64; 2] {
        let k = smoothstep((t - self.t0 - HEAD_FOLLOW_DELAY) / HEAD_FOLLOW);
        [
            lerp(self.head_from[0], self.to[0], k),
            lerp(self.head_from[1], self.to[1], k),
        ]
    }

    /// Looks at `to` from where the eyes are; gives where they were.
    fn retarget(&mut self, to: [f64; 2], t: f64) -> [f64; 2] {
        self.head_from = self.head(t);
        let now = self.eyes(t);
        self.from = now;
        self.to = to;
        self.t0 = t;
        now
    }
}

/// The state of an expression's idle life, drawn afresh at each change.
#[derive(Clone, Copy, Debug)]
struct Idling {
    gaze: Gaze,
    line: u32,
    stop: u32,
    stops: u32,
    stop_at: f64,
    event_at: f64,
    event_start: f64,
    phase: f64,
    tilt_at: f64,
    tilt: (f64, f64, f64),
    /// When a still face glances next.
    glance_at: f64,
}

/// What a face is, over time.
#[derive(Clone, Debug)]
pub(crate) struct Life {
    seed: u32,
    rand: Rng,
    size: FaceSize,
    detail: Detail,
    state: Expression,
    prev: Expression,
    from: Target,
    to: Target,
    t0: f64,
    len: f64,
    blink: Blink,
    idling: Idling,
    head: Tween<Shape>,
    head_now: Head,
    colour: Tween<[f64; 3]>,
}

/// What a face's drawing is built from at one time: two equal sketches build the same drawing,
/// so a face whose sketch did not change keeps the drawing it has.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Sketch {
    pose: Pose,
    eye: EyeShape,
    blink: f64,
    shape: Shape,
    rgb: Rgb,
    /// The time, while the loading's wave and shimmer move with it.
    wave: Option<f64>,
}

/// What the face is drawn as at one time: outlines in the 32-unit square of the head, before the
/// head's transform, which [`Drawing::place`] applies.
#[derive(Clone, Debug, Default)]
pub(crate) struct Drawing {
    pub head: Vec<P>,
    /// The head's colour, 0–255 sRGB, and the opacity of the whole face.
    pub rgb: [f64; 3],
    pub alpha: f64,
    /// The loading's shimmer: slices of the head and their white's opacity.
    pub shimmer: Vec<(Vec<P>, f64)>,
    /// Each eye as filled and stroked, and its glints with their white's opacity (none once
    /// faded out) and their eye.
    pub eyes: [Vec<P>; 2],
    pub glints: Vec<(Vec<P>, f64, usize)>,
    /// What the lids leave of each eye, inside its stroke: what a glint is fitted to.
    #[cfg_attr(not(test), allow(dead_code))]
    pub visible: [Vec<P>; 2],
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
            rand.within([0.4, 2.5])
        } else {
            f64::INFINITY
        };
        let idling = fresh(&mut rand, 0.0);
        Self {
            seed,
            rand,
            size,
            detail: d,
            state,
            prev: state,
            from: first,
            to: first,
            t0: -100.0,
            len: 0.001,
            blink: Blink {
                next,
                start: -10.0,
                double: false,
            },
            idling,
            head: Tween::at_rest(Shape::of(head)),
            head_now: head,
            colour: Tween::at_rest(rgb),
        }
    }

    pub(crate) fn size(&self) -> FaceSize {
        self.size
    }

    /// Changes to `state` at `t`, from what is on screen; `jump` (reduced motion) is there at once.
    pub(crate) fn set(&mut self, state: Expression, t: f64, alive: bool, jump: bool) {
        if state == self.state {
            return;
        }
        let (pose, eye) = self.pose(t, false, alive);
        self.from = Target { pose, eye };
        self.prev = self.state;
        self.state = state;
        self.to = target(state, &self.detail);
        self.t0 = if jump { -100.0 } else { t };
        self.len = change_length(self.prev, state);
        self.idling = fresh(&mut self.rand, t);
        self.blink.next = if expression_def(state).blink.is_some() {
            t + self.rand.within([0.5, 1.8])
        } else {
            f64::INFINITY
        };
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

    /// Whether anything moves at `t` and needs the next frame. A still face moves only while it
    /// changes, blinks or loads; an alive one too while its expression has an idle life.
    pub(crate) fn moving(&self, t: f64, alive: bool) -> bool {
        let e = expression_def(self.state);
        let beat = entry_length(self.prev, self.state);
        let blinking = t - self.blink.start
            < ONE_BLINK
                + if self.blink.double {
                    BLINK_DOUBLE_GAP + ONE_BLINK
                } else {
                    0.0
                };
        let still_life = match e.idle {
            Idle::Fume => self.fuming(t),
            Idle::Breathe => self.breathing(t),
            _ => glances_when_still(self.state) && t - self.idling.gaze.t0 < GLANCE,
        };
        t - self.t0 < self.len.max(beat)
            || blinking
            || still_life
            || self.head.running(t)
            || self.colour.running(t)
            || self.to.pose.load > 0.0
            || (alive && e.idle != Idle::None)
    }

    /// When a still face's next event is due (a blink, a glance, a fume, a breath), if it has one.
    pub(crate) fn next_event(&self) -> Option<f64> {
        let e = expression_def(self.state);
        let life = if matches!(e.idle, Idle::Fume | Idle::Breathe) {
            self.idling.event_at
        } else if glances_when_still(self.state) {
            self.idling.glance_at
        } else {
            f64::INFINITY
        };
        let next = self.blink.next.min(life);
        next.is_finite().then_some(next)
    }

    /// Everything the face is at `t` but the blink: what a change starts from. `still` is the
    /// expression at rest, with no life (reduced motion).
    fn pose(&mut self, t: f64, still: bool, alive: bool) -> (Pose, EyeShape) {
        if still {
            return (self.to.pose, self.to.eye);
        }
        let e = expression_def(self.state);
        let x = (t - self.t0) / self.len;
        let kb = if e.calm {
            smoothstep(x)
        } else {
            in_out_back(x, POSE_C)
        };
        let ko = if e.calm {
            smoothstep(x)
        } else {
            out_back(x, SHAPE_S)
        };
        let ks = smoothstep(x);
        let (life, roll_mul) = if alive {
            self.idle(t)
        } else {
            (self.still_life(t), None)
        };
        let entry = entry_beat(self.prev, self.state, t - self.t0);
        let mut pose = Pose::mix(&self.from.pose, &self.to.pose, kb, ks, &life, &entry);
        // The asking tilt flips side now and then: a multiplier on the resting roll alone.
        if let Some(m) = roll_mul {
            pose.roll += self.to.pose.roll * (m - 1.0) * ks;
        }
        let mut eye = self.from.eye;
        for (p, q) in eye.iter_mut().zip(&self.to.eye) {
            *p = [lerp(p[0], q[0], ko), lerp(p[1], q[1], ko)];
        }
        (pose, eye)
    }

    /// The blink's lid at `t`. Blinks belong to the face, not the state: a change never cuts one.
    fn blink_at(&mut self, t: f64) -> f64 {
        let e = expression_def(self.state);
        if let Some((between, double)) = e.blink
            && t >= self.blink.next
        {
            self.blink.start = t;
            self.blink.double = self.rand.next() < double;
            self.blink.next = t + lerp(
                between[0],
                between[1],
                self.rand.next().powf(BLINK_INTERVAL_BIAS),
            );
        }
        let d = t - self.blink.start;
        let second = if self.blink.double {
            one_blink(d - (ONE_BLINK + BLINK_DOUBLE_GAP))
        } else {
            0.0
        };
        one_blink(d).max(second)
    }

    /// The idle life of the expression at `t`, as offsets to its resting pose, and the asking
    /// tilt's multiplier.
    fn idle(&mut self, t: f64) -> (Pose, Option<f64>) {
        let e = expression_def(self.state);
        let s = self.seed;
        let mut out = Pose::default();
        let mut roll_mul = None;
        // A living face is never quite still: a drift of roll and gaze on smooth noise.
        if !matches!(e.idle, Idle::None | Idle::Breathe) {
            out.roll = 0.8 * fbm(t * 0.35, s.wrapping_add(1));
            out.gx = 0.05 * fbm(t * 0.5, s.wrapping_add(2));
            out.gy = 0.04 * fbm(t * 0.5, s.wrapping_add(3));
        }
        let blinks = e.blink.is_some();
        match e.idle {
            Idle::Breathe => {
                let b = (TAU_ * t / BREATH_PERIOD
                    + BREATH_DRIFT * fbm(t * 0.12, s.wrapping_add(5)))
                .sin();
                out.sy = 0.028 * b;
                out.sx = -0.012 * b;
                out.bob = -0.3 * b;
                out.pitch = 0.04 * b;
                out.roll = 0.6 * fbm(t * 0.08, s.wrapping_add(6));
            }
            Idle::Ponder => {
                self.saccade(t, [[-0.5, 0.28], [-0.35, 0.3]], [1.6, 4.2], blinks);
                let ([x, y], [hx, hy]) = (self.idling.gaze.eyes(t), self.idling.gaze.head(t));
                out.gx += x;
                out.gy += y;
                out.yaw = hx * 0.45;
                out.pitch = hy * 0.25;
            }
            Idle::Scan => {
                let l = &mut self.idling;
                if t >= l.stop_at {
                    l.stop += 1;
                    if l.stop > l.stops {
                        l.stop = 0;
                        l.line = (l.line + 1) % 4;
                        l.stops = 3 + (self.rand.next() * 3.0).floor() as u32;
                    }
                    l.stop_at = t + if l.stop == 0 {
                        0.36
                    } else {
                        self.rand.within([0.22, 0.45])
                    };
                    let to = [
                        -0.6 + 1.2 * f64::from(l.stop) / f64::from(l.stops),
                        -0.15 + 0.12 * f64::from(l.line),
                    ];
                    l.gaze.retarget(to, t);
                }
                let ([x, y], [hx, _]) = (l.gaze.eyes(t), l.gaze.head(t));
                out.gx += x;
                out.gy += y;
                out.yaw = hx * 0.2;
            }
            Idle::Ask => {
                out.bob = 0.3 * fbm(t * 0.4, s.wrapping_add(7));
                let tilt = |(from, to, t0): (f64, f64, f64)| {
                    lerp(from, to, in_out_back((t - t0) / 0.7, 1.0))
                };
                if t >= self.idling.tilt_at {
                    let now = tilt(self.idling.tilt);
                    self.idling.tilt = (now, -self.idling.tilt.1, t);
                    self.idling.tilt_at = t + self.rand.within([3.5, 7.5]);
                }
                roll_mul = Some(tilt(self.idling.tilt));
                self.saccade(t, [[-0.2, 0.2], [-0.15, 0.05]], [1.2, 3.0], blinks);
                let [x, y] = self.idling.gaze.eyes(t);
                out.gx += x;
                out.gy += y;
            }
            Idle::Sway => {
                out.roll += 2.5 * fbm(t * 0.3, s.wrapping_add(8));
                out.bob = 0.3 * fbm(t * 0.45, s.wrapping_add(9));
            }
            Idle::Tremble => {
                if t >= self.idling.event_at {
                    self.idling.event_start = t;
                    self.idling.event_at = t + self.rand.within([3.0, 6.5]);
                }
                let x = (t - self.idling.event_start) / 0.45;
                if x > 0.0 && x < 1.0 {
                    let w = (6.0 * std::f64::consts::PI * x).sin() * (1.0 - x).powi(2);
                    out.hx = 0.5 * w;
                    out.roll += 1.5 * w;
                }
            }
            Idle::Fume => {
                let f = self.fume_again(t);
                out.yaw += f.yaw;
                out.roll += f.roll;
                out.sx += f.sx;
                out.sy += f.sy;
            }
            Idle::Wave => {
                out.sy = 0.015 * (TAU_ * t / WAVE_PERIOD).sin();
            }
            Idle::Glance => {
                let g = self.glance(t);
                out.gx += g.gx;
                out.gy += g.gy;
                out.yaw = g.yaw;
                out.pitch = g.pitch;
                out.roll += g.roll;
            }
            Idle::None => {}
        }
        (out, roll_mul)
    }

    /// Blocked's fume at rest, every 2.6 to 5 s: a smaller tremble and puff than its entry's.
    fn fume_again(&mut self, t: f64) -> Pose {
        if t >= self.idling.event_at {
            self.idling.event_start = t;
            self.idling.event_at = t + self.rand.within(FUME_EVERY);
            self.idling.phase = self.rand.next() * TAU_;
        }
        let mut out = Pose::default();
        let d = t - self.idling.event_start + FUME_TREMBLE_FROM;
        if d < FUME_LENGTH {
            let f = fume(d, self.idling.phase);
            out.yaw = f.yaw * 0.7;
            out.roll = f.roll * 0.7;
            out.sx = f.sx * 0.6;
            out.sy = f.sy * 0.6;
        }
        out
    }

    /// Whether the fume at rest is under way at `t`.
    fn fuming(&self, t: f64) -> bool {
        t - self.idling.event_start + FUME_TREMBLE_FROM < FUME_LENGTH
    }

    /// Asleep and still, one slow breath every 7 to 13 s: in and out, nothing at both ends.
    fn breathe_again(&mut self, t: f64) -> Pose {
        if t >= self.idling.event_at {
            self.idling.event_start = t;
            self.idling.event_at = t + self.rand.within(STILL_BREATH_EVERY);
        }
        let mut out = Pose::default();
        if self.breathing(t) {
            // As deep as an alive face's breath, from its bottom to its top and back.
            let b = 2.0 * bump((t - self.idling.event_start) / BREATH_PERIOD);
            out.sy = 0.028 * b;
            out.sx = -0.012 * b;
            out.bob = -0.3 * b;
            out.pitch = 0.04 * b;
        }
        out
    }

    /// Whether a still face's breath is under way at `t`.
    fn breathing(&self, t: f64) -> bool {
        let d = t - self.idling.event_start;
        (0.0..BREATH_PERIOD).contains(&d)
    }

    /// The life of a still face: no drift and no breathing, which would draw every frame, but
    /// now and then a glance with the head following (an expression with open eyes), the fume
    /// (blocked) or a slow breath (asleep). Between them it is at rest.
    fn still_life(&mut self, t: f64) -> Pose {
        let e = expression_def(self.state);
        match e.idle {
            Idle::Fume => self.fume_again(t),
            Idle::Breathe => self.breathe_again(t),
            _ if glances_when_still(self.state) => self.glance(t),
            _ => Pose::default(),
        }
    }

    /// A glance now and then, every 3 to 8 s: the eyes to a point around their resting gaze, the
    /// head following and tilting a little towards it.
    fn glance(&mut self, t: f64) -> Pose {
        let mut out = Pose::default();
        if t >= self.idling.glance_at {
            let to = [
                self.rand.within(STILL_GLANCE_AREA[0]),
                self.rand.within(STILL_GLANCE_AREA[1]),
            ];
            self.idling.gaze.retarget(to, t);
            self.idling.glance_at = t + self.rand.within(STILL_GLANCE_EVERY);
        }
        let ([x, y], [hx, hy]) = (self.idling.gaze.eyes(t), self.idling.gaze.head(t));
        out.gx = x;
        out.gy = y;
        out.yaw = hx * 0.45;
        out.pitch = hy * 0.25;
        out.roll = hx * STILL_GLANCE_ROLL;
        out
    }

    /// A glance to a point drawn within `area`, every `every` seconds; a wide one may bring a
    /// blink.
    fn saccade(&mut self, t: f64, area: [[f64; 2]; 2], every: [f64; 2], blinks: bool) {
        if t < self.idling.gaze.at {
            return;
        }
        let to = [self.rand.within(area[0]), self.rand.within(area[1])];
        let now = self.idling.gaze.retarget(to, t);
        self.idling.gaze.at = t + self.rand.within(every);
        if blinks
            && (to[0] - now[0]).hypot(to[1] - now[1]) > 0.5
            && self.rand.next() < BLINK_ON_SACCADE
            && t - self.blink.start > 0.6
        {
            self.blink.next = t;
        }
    }

    /// The face at `t`. `still` draws the expression at rest (reduced motion: no blink, no
    /// life, the loading at rest); `alive` adds the idle life. The window sketches and builds
    /// apart, to keep a drawing whose sketch did not change.
    #[cfg(test)]
    pub(crate) fn draw(&mut self, t: f64, still: bool, alive: bool) -> Drawing {
        let sketch = self.sketch(t, still, alive);
        self.build(&sketch)
    }

    /// What the face is at `t`, cheaply: the numbers its drawing is built from. The life moves
    /// on (blinks drawn, glances retargeted) as it is asked.
    pub(crate) fn sketch(&mut self, t: f64, still: bool, alive: bool) -> Sketch {
        let (pose, eye) = self.pose(t, still, alive);
        let blink = if still { 0.0 } else { self.blink_at(t) };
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
        // The time moves the drawing only through the loading's wave and shimmer.
        let wave = if still || clamp01(pose.load) < 0.001 {
            None
        } else {
            Some(t)
        };
        Sketch {
            pose,
            eye,
            blink,
            shape,
            rgb,
            wave,
        }
    }

    /// The drawing of `sketch`: the outlines, smoothed, stroked and clipped, which costs.
    pub(crate) fn build(&self, sketch: &Sketch) -> Drawing {
        let Sketch {
            pose: q,
            eye: eye_shape,
            blink,
            shape,
            rgb,
            wave: waving,
        } = *sketch;
        let still = waving.is_none();
        let t = waving.unwrap_or(0.0);
        let d = self.detail;
        let lid = clamp01(q.lid + blink);
        let grey = clamp01(q.grey);
        let rgb = [0, 1, 2].map(|i| lerp(rgb[i], NEUTRAL[i], grey));

        let yaw = (q.yaw * d.gain).clamp(-1.0, 1.0);
        let pitch = (q.pitch * d.gain).clamp(-1.0, 1.0);
        let roll = q.roll * d.gain;
        let (gx, gy) = (q.gx.clamp(-1.0, 1.0), q.gy.clamp(-1.0, 1.0));
        let head = smooth(&shape.points);

        // Loading: the wave moves the round eyes up and down, the right one a beat behind.
        let load = clamp01(q.load);
        let wave = |side: f64| {
            if still || load < 0.001 {
                0.0
            } else {
                let lag = if side > 0.0 { WAVE_RIGHT_LAG } else { 0.0 };
                load * WAVE_AMPLITUDE * (TAU_ * (t / WAVE_PERIOD - lag)).sin()
            }
        };

        let rx = 0.5
            * (eye_shape.iter().map(|p| p[0]).fold(f64::MIN, f64::max)
                - eye_shape.iter().map(|p| p[0]).fold(f64::MAX, f64::min))
            * d.eye;
        let width = lerp(q.weight, CLOSED_WEIGHT, lid).max(0.1) * d.weight;
        let mut eyes: [Vec<P>; 2] = Default::default();
        let mut visible: [Vec<P>; 2] = Default::default();
        let mut glints = Vec::new();
        for (slot, side) in [-1.0, 1.0].into_iter().enumerate() {
            let cx = 16.0 + side * shape.spread * d.spread + yaw * 1.6 + gx * 1.6;
            let cy = shape.eyes_y + pitch * 1.6 + gy * 1.3 + q.drop + wave(side);
            let scaled = eye_shape.map(|[x, y]| [x * side * d.eye, y * d.eye]);
            let (lo, hi) = scaled.iter().fold((f64::MAX, f64::MIN), |(lo, hi), p| {
                (lo.min(p[1]), hi.max(p[1]))
            });
            let mid = lo + 0.62 * (hi - lo);
            let outline: Vec<P> = scaled
                .iter()
                .map(|&[x, y]| [cx + x, cy + mid + (y - mid) * (1.0 - lid)])
                .collect();
            let outline = smooth(&outline);
            eyes[slot] = grow(&outline, width);

            // The glints: up and right on the round eye, sliding a little against the gaze,
            // smaller as the lids close, fitted to what the lids leave of the eye
            // ([`fit_glint`]): moved off the edge, shrunk to the room left, faded when too
            // little shows. Never a sliver cut by a lid.
            let (gcx, gcy) = (cx, cy + mid * lid);
            let ry = rx * 1.03 * (1.0 - lid);
            let amount = clamp01(q.glint);
            let size = lerp(glint::DIM_SIZE, 1.0, amount) * q.glint.max(1.0) * d.glint;
            let open = (1.0 - lid).powf(glint::LID_POWER);
            let show = if d.glint > 0.0 {
                glint::OPACITY * amount * clamp01(open * 3.0)
            } else {
                0.0
            };
            let r = rx * glint::RADIUS * size * open;
            let (fx, fy) = (gx * glint::FOLLOW, gy * glint::FOLLOW);
            let margin = rx * glint::FIT_MARGIN;
            if show > 0.0 && r > 0.0 {
                let at = [
                    gcx + rx * (glint::AT[0] - fx),
                    gcy + ry * (glint::AT[1] - fy),
                ];
                let (c, radius, shown) = fit_glint(&outline, at, r, margin);
                glints.push((circle(c, radius), show * shown, slot));
                if d.glint2 {
                    let at = [
                        gcx + rx * (glint::SECOND_AT[0] - fx),
                        gcy + ry * (glint::SECOND_AT[1] - fy),
                    ];
                    let (c, radius, shown) =
                        fit_glint(&outline, at, r * glint::SECOND_RADIUS, margin);
                    glints.push((
                        circle(c, radius),
                        show * glint::SECOND_OPACITY * shown,
                        slot,
                    ));
                }
            }
            visible[slot] = outline;
        }

        // The shimmer: a soft band along the diagonal that crosses the head, cut to it.
        let mut shimmer = Vec::new();
        if load > 0.001 {
            const SLICES: usize = 16;
            let u = if still {
                0.5
            } else {
                (t / SHIMMER).rem_euclid(1.0)
            };
            let k = 0.5 - 0.5 * (std::f64::consts::PI * u).cos();
            let c = lerp(-6.0, 38.0, k);
            let w = SHIMMER_WIDTH / 2.0;
            for i in 0..SLICES {
                let (a, b) = (i as f64 / SLICES as f64, (i + 1) as f64 / SLICES as f64);
                let middle = (a + b) / 2.0;
                let opacity = SHIMMER_ALPHA * load * (1.0 - (2.0 * middle - 1.0).abs());
                let slice = band(&head, c - w + 2.0 * w * a, c - w + 2.0 * w * b);
                if !slice.is_empty() {
                    shimmer.push((slice, opacity));
                }
            }
        }

        Drawing {
            head,
            rgb,
            alpha: clamp01(q.alpha),
            shimmer,
            eyes,
            glints,
            visible,
            blink,
            translate: [q.hx + yaw * 0.5, q.bob + pitch * 0.6],
            roll,
            scale: [q.sx, q.sy],
            base: shape.base,
        }
    }
}

const TAU_: f64 = std::f64::consts::TAU;

fn fresh(rand: &mut Rng, t: f64) -> Idling {
    let at = t + rand.within([0.3, 1.2]);
    let event_at = t + rand.within([2.0, 5.0]);
    let tilt_at = t + rand.within([3.0, 6.0]);
    Idling {
        gaze: Gaze {
            from: [0.0; 2],
            to: [0.0; 2],
            head_from: [0.0; 2],
            // Long settled: a fresh gaze is at rest where it is.
            t0: t - GLANCE,
            at,
        },
        line: 0,
        stop: 0,
        stops: 4,
        stop_at: t + 0.4,
        event_at,
        event_start: -10.0,
        phase: 0.0,
        tilt_at,
        tilt: (1.0, 1.0, t),
        glance_at: t + rand.within(STILL_GLANCE_EVERY),
    }
}

/// The blocked beat, `d` seconds in: a tremble while the eyes settle, then a quick puff.
fn fume(d: f64, phase: f64) -> Pose {
    let mut out = Pose::default();
    let on = smoothstep((d - FUME_TREMBLE_FROM) / FUME_TREMBLE_IN)
        * (1.0 - smoothstep((d - FUME_TREMBLE_TO + FUME_TREMBLE_OUT) / FUME_TREMBLE_OUT));
    if on > 0.0 {
        out.yaw = FUME_YAW * (TAU_ * FUME_YAW_HZ * d + phase).sin() * on;
        out.roll = FUME_ROLL * (TAU_ * FUME_ROLL_HZ * d + 1.3 * phase).sin() * on;
    }
    let u = d - FUME_TREMBLE_TO;
    let pop = if u < 0.0 {
        0.0
    } else if u < FUME_POP_RISE {
        smoothstep(u / FUME_POP_RISE)
    } else {
        1.0 - out_cubic((u - FUME_POP_RISE) / FUME_POP_FALL)
    };
    if pop > 0.0 {
        out.sx = FUME_POP * pop;
        out.sy = FUME_POP * pop;
    }
    out
}

/// How long a glance moves: the head arrives after the eyes.
const GLANCE: f64 = HEAD_FOLLOW_DELAY + HEAD_FOLLOW;

/// How long a fume lasts from its tremble.
const FUME_LENGTH: f64 = FUME_TREMBLE_TO + FUME_POP_RISE + FUME_POP_FALL;

/// Whether a still face glances now and then in `e`: its eyes are open and nothing else moves.
fn glances_when_still(e: Expression) -> bool {
    matches!(
        e,
        Expression::Thinking
            | Expression::Busy
            | Expression::Asking
            | Expression::Done
            | Expression::Error
            | Expression::Awake
    )
}

fn sleepy(e: Expression) -> bool {
    matches!(e, Expression::Asleep | Expression::Offline)
}

/// How long the entry beat of a change lasts.
fn entry_length(from: Expression, to: Expression) -> f64 {
    let beat = match to {
        Expression::Done => HOP_ANTICIPATE + HOP_RISE + HOP_FALL + HOP_LAND + HOP_SETTLE,
        Expression::Error => SHAKE,
        Expression::Asking => ALERT,
        Expression::Blocked => FUME_TREMBLE_TO + FUME_POP_RISE + FUME_POP_FALL,
        _ => 0.0,
    };
    if sleepy(from) && !sleepy(to) {
        beat.max(WAKE)
    } else {
        beat
    }
}

/// What a change says on the way, `d` seconds after it began: offsets that are nothing at both
/// ends.
fn entry_beat(from: Expression, to: Expression, d: f64) -> Pose {
    let mut out = Pose::default();
    if d < 0.0 {
        return out;
    }
    match to {
        Expression::Done => {
            let a = HOP_ANTICIPATE;
            let r = a + HOP_RISE;
            let f = r + HOP_FALL;
            let l = f + HOP_LAND;
            let s = l + HOP_SETTLE;
            let (mut sy, mut sx, mut bob) = (0.0, 0.0, 0.0);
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
            (out.sy, out.sx, out.bob) = (sy, sx, bob);
        }
        Expression::Error => {
            let x = d / SHAKE;
            if x < 1.0 {
                let w =
                    (TAU_ * SHAKE_HZ * d).sin() * (1.0 - x).powi(2) * smoothstep(d / SHAKE_EASE_IN);
                out.hx = SHAKE_X * w;
                out.roll = SHAKE_ROLL * w;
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
                out.sy = -0.05 * dip + 0.07 * up;
                out.sx = 0.04 * dip - 0.03 * up;
                out.bob = -1.3 * up;
            }
        }
        Expression::Blocked => out = fume(d, 0.0),
        _ => {}
    }
    if sleepy(from) && !sleepy(to) {
        let q = bump(d / WAKE);
        out.sy += 0.07 * q;
        out.sx -= 0.03 * q;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::geometry::{edge_distance, inside};
    use super::*;

    const SIZES: [FaceSize; 5] = [
        FaceSize::Mini,
        FaceSize::Tiny,
        FaceSize::Small,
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
            let drawn = life.draw(at + gone.as_secs_f64(), false, false).rgb;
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
    /// points all inside), or a point of a glint outside its own eye. The shimmer is the head's
    /// own outline cut by a band, inside it by construction.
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
    /// [`VIEW`](super::super::model::VIEW)), if any: a list's row may cut to that box.
    fn out_of_its_box(drawing: &Drawing) -> Option<P> {
        let [left, top, side] = super::super::model::VIEW;
        drawing
            .head
            .iter()
            .map(|&p| drawing.place(p))
            .find(|p| !(left..=left + side).contains(&p[0]) || !(top..=top + side).contains(&p[1]))
    }

    #[test]
    fn nothing_ever_leaves_the_heads_outline() {
        // Each change of each head, from a face in motion, through the change frame by frame;
        // one change in three then lives for eight seconds more, long enough for its idle
        // events to come again (glances, fumes, blinks). The size, still or alive and the seed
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
                    let alive = combo.is_multiple_of(2);
                    let lives = if combo.is_multiple_of(3) { 10.0 } else { 1.8 };
                    let mut life = Life::new(seed, from, head, TEAL, size);
                    let mut t = 0.0;
                    while t < 1.0 {
                        life.draw(t, false, alive);
                        t += 0.2;
                    }
                    life.set(to, t, alive, false);
                    let change = t;
                    while t < change + lives {
                        let drawing = life.draw(t, false, alive);
                        let wrong = outside(&drawing)
                            .or_else(|| out_of_its_box(&drawing).map(|p| ("the head", p)));
                        if let Some((what, p)) = wrong {
                            panic!(
                                "{what} at {p:?}: {head:?} at {size:?}, {from:?} to {to:?}, \
                                 {:.2} s in, alive {alive}",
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
                        let drawing = life.draw(t, false, true);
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
                (e.rx, e.ry) == (3.5, 3.6) || (e.rx, e.ry) == (4.1, 4.4),
                "{expression:?} has a round eye"
            );
        }
    }

    #[test]
    fn a_glint_shows_from_22_px_and_a_second_from_40_px() {
        let glints = |size| {
            let mut life = Life::new(3, Expression::Busy, Head::Pill, TEAL, size);
            life.draw(0.0, true, false).glints.len()
        };
        assert_eq!(glints(FaceSize::Tiny), 0, "none at 16 px");
        assert_eq!(glints(FaceSize::Small), 2, "one in each eye at 22 px");
        assert_eq!(glints(FaceSize::Medium), 4, "two in each eye from 40 px");
        assert_eq!(glints(FaceSize::Large), 4);
    }

    /// The scenarios of a glint on an eye the lids cut: the cut expressions, at 22 px and at
    /// 64 px (tuned as the large face).
    const CUT: [Expression; 4] = [
        Expression::Blocked,
        Expression::Error,
        Expression::Asleep,
        Expression::Thinking,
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
            let still = life.draw(0.0, true, false);
            assert!(
                !still.glints.is_empty() || size == FaceSize::Small,
                "{expression:?} at {size:?} keeps a glint"
            );
            if let Some((p, d)) = a_glint_point_too_near_the_edge(&still) {
                panic!("{expression:?} at {size:?}, still: a glint at {p:?}, {d:.3} in");
            }
            let mut t = 0.0;
            while t < 12.0 {
                let drawing = life.draw(t, false, true);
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

    #[test]
    fn a_glint_stays_whole_on_thinking() {
        a_glint_stays_whole_on(CUT[3]);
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
        assert_eq!(
            expression_def(Expression::Loading).eye,
            super::super::model::Eye::Round
        );
        let drawing = life.draw(0.0, true, false);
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
        for expression in [Expression::Error, Expression::Thinking, Expression::Busy] {
            for size in [FaceSize::Small, FaceSize::Large] {
                let hair = 0.25 * super::super::model::VIEW[2] / f64::from(size.side());
                let mut life = Life::new(5, expression, Head::Dome, TEAL, size);
                let mut last = life.draw(0.0, false, false);
                let mut blinked = false;
                let mut t = 0.0;
                while t < 9.0 {
                    t += if last.blink > 0.0 {
                        FRAME / 16.0
                    } else {
                        FRAME
                    };
                    let now = life.draw(t, false, false);
                    blinked |= now.blink > 0.9;
                    let eye = (0..2)
                        .flat_map(|i| last.visible[i].iter().zip(&now.visible[i]))
                        .map(|(p, q)| (p[0] - q[0]).hypot(p[1] - q[1]))
                        .fold(0.0, f64::max);
                    let (a, b) = (&last.glints, &now.glints);
                    if a.len() == b.len() {
                        // A glint's step counts as much as it shows: one faded out may be
                        // anywhere, one squeezed out of a closing slit slides along it.
                        for (g0, g1) in a.iter().zip(b) {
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
            let drawing = life.draw(0.0, true, false);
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
        let mut life = Life::new(5, Expression::Thinking, Head::Dome, TEAL, FaceSize::Large);
        life.set(Expression::Done, 1.0, true, false);
        let before = life.draw(1.3, false, true);
        // Mid-change, another: the first frame of it is where the face was.
        life.set(Expression::Error, 1.3, true, false);
        let after = life.draw(1.3, false, true);
        for (a, b) in before.eyes[0].iter().zip(&after.eyes[0]) {
            assert!((a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9);
        }
        assert!((before.place([16.0, 16.0])[1] - after.place([16.0, 16.0])[1]).abs() < 1e-9);
    }

    #[test]
    fn blocked_trembles_the_head_with_round_eyes() {
        let mut life = Life::new(9, Expression::Busy, Head::Squircle, TEAL, FaceSize::Large);
        life.set(Expression::Blocked, 0.0, false, false);
        let rolls: Vec<f64> = (0..40)
            .map(|i| life.draw(0.33 + i as f64 * 0.01, false, false).roll)
            .collect();
        let swing = rolls.iter().fold(f64::MIN, |a, &b| a.max(b))
            - rolls.iter().fold(f64::MAX, |a, &b| a.min(b));
        assert!(swing > 1.0, "the head trembles: {swing}");
        let settled = life.draw(2.0, false, false);
        let resting = life.draw(2.0, true, false);
        assert!((settled.roll - resting.roll).abs() < 1e-9, "then rests");
    }

    #[test]
    fn loading_waves_the_eyes_and_shimmers_inside_the_head() {
        let mut life = Life::new(4, Expression::Loading, Head::Bean, TEAL, FaceSize::Small);
        let heights: Vec<f64> = (0..12)
            .map(|i| life.draw(i as f64 * 0.1, false, false).eyes[0][0][1])
            .collect();
        let swing = heights.iter().fold(f64::MIN, |a, &b| a.max(b))
            - heights.iter().fold(f64::MAX, |a, &b| a.min(b));
        assert!(swing > 1.5, "the eyes bob: {swing}");
        assert!(
            (0..32).any(|i| !life.draw(i as f64 * 0.05, false, false).shimmer.is_empty()),
            "a shimmer crosses the head"
        );
        let still = life.draw(0.0, true, false);
        assert!(!still.shimmer.is_empty(), "the band still at the centre");
    }

    #[test]
    fn the_idle_life_is_seeded_and_never_loops() {
        let roll = |seed, t| {
            let mut life = Life::new(seed, Expression::Busy, Head::Egg, TEAL, FaceSize::Large);
            life.draw(t, false, true).roll
        };
        assert_eq!(roll(1, 3.0), roll(1, 3.0), "the same seed, the same story");
        assert_ne!(roll(1, 3.0), roll(2, 3.0), "a seed per face");
    }
}

//! What a face does between two moments of rest: its acts, as the prototype draws them
//! (`docs/research/face.html`, "Acts", "Chance").
//!
//! An act is a short score that starts and ends at nothing, so that between two of them a face
//! draws no frame. It has several ways to be played, and each time its numbers are drawn again:
//! which side, how far, how fast, how many. The next act is drawn by weight, never the last one
//! again nor two in turn, a rare one now and then. Everything comes from the face's one generator,
//! in the prototype's own order: the same seed gives the same acts wherever the face is drawn.

use super::Expression;
use super::model::{ActDef, Rng, lerp, smooth, timing::*};

/// A number of a pose, or of a mouth over its expression's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Key {
    // Move on the pose's curve in a change.
    Yaw,
    Pitch,
    Roll,
    Gx,
    Gy,
    Bob,
    Hx,
    Sx,
    Sy,
    /// The eyes pressed down.
    Drop,
    // Move on smoothstep.
    Lid,
    Alpha,
    Grey,
    Weight,
    Glint,
    Squint,
    /// Each eye moved up or down.
    EyL,
    EyR,
    /// Each eye opened towards the round one: a lid that lifts.
    OpL,
    OpR,
    /// The eyes larger.
    Grow,
    /// Each eye a hair behind the other in a glance.
    LagL,
    LagR,
    /// How far a temper keeps each upper lid down, as a share of what the expression leaves open.
    CutL,
    CutR,
    /// A sailor's hat pushed back (1) or slid down (-1).
    Cap,
    /// The right eye closed alone.
    Wink,
    // The mouth's.
    MOpen,
    MWide,
    MCurve,
    MTilt,
    MRound,
    MDx,
    MDy,
    MPhase,
}

/// How many keys move on the pose's curve, how many a pose has, and how many there are.
pub(crate) const BACK_KEYS: usize = Key::Drop as usize + 1;
pub(crate) const POSE_KEYS: usize = Key::Wink as usize + 1;
pub(crate) const KEYS: usize = Key::MPhase as usize + 1;

/// A value that goes up, holds and comes back: key, start, rise, hold, fall, amount.
type Env = (Key, f64, f64, f64, f64, f64);
/// A tremble that dies out: key, start, length, frequency, amount.
type Osc = (Key, f64, f64, f64, f64);

/// The score of an act.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Score {
    /// Its glance is to the side, half as far, at a height drawn each time (`height`).
    pub aside: bool,
    /// It may be played to the other side.
    pub mirror: bool,
    pub height: f64,
    /// `[at, x, y]`: the eyes jump there, the head follows.
    pub gaze: Vec<[f64; 3]>,
    pub env: Vec<Env>,
    pub osc: Vec<Osc>,
    /// When it really moves, from and to: a glance that holds draws nothing.
    pub moves: Vec<[f64; 2]>,
    pub len: f64,
}

impl Score {
    fn timed(mut self) -> Self {
        let gaze = self
            .gaze
            .iter()
            .map(|&[at, _, _]| [at, at + GLANCE_MOVES + FOLLOW_ACT]);
        let env = self.env.iter().flat_map(|&(_, at, rise, hold, fall, _)| {
            [[at, at + rise], [at + rise + hold, at + rise + hold + fall]]
        });
        let osc = self.osc.iter().map(|&(_, at, len, _, _)| [at, at + len]);
        self.moves = gaze.chain(env).chain(osc).collect();
        self.len = self.moves.iter().fold(0.0, |len: f64, m| len.max(m[1])) + 0.05;
        self
    }

    /// The same act, never the same numbers.
    fn varied(self, r: &mut Rng) -> Self {
        const FAR: [f64; 2] = [0.75, 1.25];
        let head = r.within([0.0, 0.07]);
        let (dx, dy) = (r.within(FAR), r.within(FAR));
        // The last look back comes sooner or later, and what comes after it with it.
        let (hold, cut) = match self.gaze.last() {
            Some(last) if self.gaze.len() > 1 => (r.within([-0.12, 0.7]), last[0] - 0.02),
            _ => (0.0, f64::INFINITY),
        };
        let late = |at: f64| if at >= cut { at + hold } else { at };
        let height = r.within([-0.4, 0.35]);
        let gaze = self
            .gaze
            .iter()
            .map(|&[at, x, y]| [late(at), x * dx, y * dy])
            .collect();
        let env = self
            .env
            .iter()
            .map(|&(key, at, rise, stay, fall, v)| {
                if key == Key::MPhase {
                    return (key, late(at), rise, stay, fall, v);
                }
                let spans = at < cut && at + rise <= cut && at + rise + stay >= cut;
                let lag = match key {
                    Key::Roll | Key::Yaw | Key::Hx | Key::Pitch => head,
                    _ => 0.0,
                };
                // What is full stays full: a lid that closes, a round mouth.
                let full =
                    v.abs() >= 0.95 && matches!(key, Key::Lid | Key::MRound | Key::OpL | Key::OpR);
                let v = if full { v } else { v * r.within(FAR) };
                let stay = if spans { stay + hold } else { stay };
                (key, late(at) + lag, rise, stay, fall, v)
            })
            .collect();
        let osc = self
            .osc
            .iter()
            .map(|&(key, at, len, hz, v)| {
                let (len, hz) = (len * r.within(FAR), hz * r.within(FAR));
                (key, at + head, len, hz, v * r.within(FAR))
            })
            .collect();
        Self {
            aside: self.aside,
            mirror: self.mirror,
            height,
            gaze,
            env,
            osc,
            ..Self::default()
        }
        .timed()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Act {
    // At rest.
    Aside,
    SlowBlink,
    Hum,
    Breath,
    LookUp,
    Yawn,
    Sneeze,
    // Dozing.
    SleepBreath,
    DeepBreath,
    Shift,
    Snort,
    // Busy: talks to itself.
    Phrase,
    Rush,
    Grumble,
    List,
    Exclaim,
    Hm2,
    Nono,
    Aha,
    // Waiting: watches something go by.
    GoesBy,
    Zips,
    PassesOver,
    FollowsNod,
    GlanceBack,
    // Unread: cannot keep still.
    Sway,
    Swing,
    TapTap,
    HuffWell,
    LeanGrow,
    HopHop,
    YouAwayYou,
    Peek,
    BigSigh,
    // Done, error, blocked.
    Joy,
    Nod,
    Ohno,
    Tremble,
    Sigh,
    LookDown,
    Huff,
    Sulk,
    // Loading.
    Wave,
    WaveBack,
    Swap,
    Juggle,
    // A temper's own, at rest and at work. Calm.
    LongBlink,
    DeepIn,
    SlowTurn,
    SlowNod,
    ReadSlow,
    // Lively.
    Beat,
    Bounce,
    LookAll,
    Sing,
    Hurried,
    // Dreamy.
    Follows,
    Floats,
    ComesBack,
    Lost,
    Murmur,
    // Shy.
    PeekUp,
    Shrink,
    Fidget,
    Whisper,
    // Proud.
    ChinUp,
    Profile,
    Swell,
    Approves,
    Dictate,
    // Grumpy.
    SideEye,
    Puffs,
    SaysNo,
    Mumble,
    // The three sailors' own.
    OnDeck,
    Horizon,
    PushCap,
    Chews,
    Winks,
}

/// How many acts there are.
pub(crate) const ACTS: usize = Act::Winks as usize + 1;

impl Act {
    /// Drawn about one time in twelve, and never one of the last eight.
    fn rare(self) -> bool {
        matches!(
            self,
            Self::Yawn | Self::Sneeze | Self::Aha | Self::Peek | Self::Snort
        )
    }

    /// Of a temper's acts at rest, those that beat, hop or start: they need every frame, where the
    /// others are slow.
    pub(crate) fn quick(self) -> bool {
        matches!(
            self,
            Self::Beat
                | Self::Bounce
                | Self::LookAll
                | Self::ComesBack
                | Self::PeekUp
                | Self::Fidget
                | Self::Puffs
                | Self::SaysNo
                | Self::PushCap
                | Self::Chews
                | Self::Winks
        )
    }

    /// Whether it is written on the spot, by no table.
    #[cfg(test)]
    pub(crate) fn is_written(self) -> bool {
        self.ways() == 0
    }

    /// How many ways it has to be played; none for one written on the spot.
    fn ways(self) -> usize {
        match self {
            Self::Phrase
            | Self::Rush
            | Self::Grumble
            | Self::List
            | Self::Exclaim
            | Self::Sway
            | Self::Swing
            | Self::ReadSlow
            | Self::Hurried
            | Self::Murmur
            | Self::Whisper
            | Self::Dictate
            | Self::Mumble => 0,
            Self::DeepIn
            | Self::SlowTurn
            | Self::SlowNod
            | Self::Beat
            | Self::Bounce
            | Self::LookAll
            | Self::Sing
            | Self::Follows
            | Self::Floats
            | Self::ComesBack
            | Self::Lost
            | Self::Shrink
            | Self::Fidget
            | Self::ChinUp
            | Self::Profile
            | Self::Swell
            | Self::Approves
            | Self::SideEye
            | Self::Puffs
            | Self::SaysNo
            | Self::OnDeck
            | Self::Horizon
            | Self::PushCap
            | Self::Chews
            | Self::Winks => 1,
            Self::LookUp
            | Self::Yawn
            | Self::Sneeze
            | Self::SleepBreath
            | Self::DeepBreath
            | Self::Shift
            | Self::Snort
            | Self::Aha
            | Self::Zips
            | Self::PassesOver
            | Self::Peek
            | Self::Nod
            | Self::Tremble
            | Self::Sigh
            | Self::LookDown
            | Self::Sulk
            | Self::Wave
            | Self::WaveBack
            | Self::Juggle
            | Self::LongBlink
            | Self::PeekUp => 2,
            _ => 3,
        }
    }
}

/// How far the impatient one is in his crescendo: when it began (since the message came), how long
/// it rises and how long it stays at its peak.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Round {
    at: f64,
    rise: f64,
    peak: f64,
}

/// An act being played.
#[derive(Clone, Debug)]
pub(crate) struct Playing {
    pub act: Act,
    /// Which of its ways, from 0.
    #[cfg_attr(not(test), allow(dead_code))]
    pub way: usize,
    pub score: Score,
    pub t0: f64,
    pub speed: f64,
    pub side: f64,
    /// How long after the eyes the head follows, and one eye the other: which one is late.
    pub follow: f64,
    pub lag: f64,
    pub late: Key,
    /// How its moves begin and end: the temper's it was drawn with, to its end.
    pub into: fn(f64) -> f64,
    pub out: fn(f64) -> f64,
}

impl Playing {
    /// The act `act`, by the way `way`, from `t`: always the same, for a face that is told
    /// (`told.rs`). Its habit is what gives `into` and `out`.
    pub(crate) fn told(
        act: Act,
        way: usize,
        side: f64,
        t: f64,
        [into, out]: [fn(f64) -> f64; 2],
    ) -> Self {
        let mut r = Rng::new(act as u32);
        let score = match act.ways() {
            0 => Acts::new().written(act, &mut r),
            _ => score(act, way, &mut r),
        };
        Self {
            act,
            way,
            score: score.timed(),
            t0: t,
            speed: 1.0,
            side,
            follow: 0.1,
            lag: 0.03,
            late: Key::LagL,
            into,
            out,
        }
    }
}

/// What a face remembers of its acts: the last eight since its expression changed, how each was
/// played last, and the crescendo of an unread message.
#[derive(Clone, Debug)]
pub(crate) struct Acts {
    past: Vec<Act>,
    last_way: [Option<usize>; ACTS],
    round: Option<Round>,
    eager: f64,
}

impl Acts {
    pub(crate) fn new() -> Self {
        Self {
            past: Vec::new(),
            last_way: [None; ACTS],
            round: None,
            eager: 0.0,
        }
    }

    /// The expression changed: what was played before it counts no more.
    pub(crate) fn changed(&mut self) {
        self.past.clear();
        self.round = None;
    }

    /// The next act at `t`, `since` seconds after the expression began, and how long the face rests
    /// after it. `opening` takes the place of the act drawn.
    pub(crate) fn next(
        &mut self,
        expression: Expression,
        def: &ActDef,
        opening: Option<Act>,
        since: f64,
        t: f64,
        r: &mut Rng,
    ) -> (Playing, f64) {
        let tired = expression == Expression::Unread && since >= TIRED_AFTER;
        let drawn = if expression == Expression::Unread {
            self.impatient(since, r)
        } else {
            self.draw(def.acts, r)
        };
        let act = opening.unwrap_or(drawn);
        let (score, way) = self.play(act, r);
        let speed = r.within([0.82, 1.22]);
        let side = if score.mirror && r.next() < 0.5 {
            -1.0
        } else {
            1.0
        };
        let follow = r.within([0.04, 0.16]);
        let lag = r.within([0.012, 0.05]);
        let late = if r.next() < 0.5 { Key::LagL } else { Key::LagR };
        let pause = if tired {
            r.within([8.0, 18.0])
        } else {
            pause(def.every, r)
        };
        let playing = Playing {
            act,
            way,
            score,
            t0: t,
            speed,
            side,
            follow,
            lag,
            late,
            into: smooth,
            out: smooth,
        };
        (playing, pause)
    }

    /// The act drawn among `acts` by weight.
    fn draw(&self, acts: &[(Act, f64)], r: &mut Rng) -> Act {
        let past = &self.past;
        let back = |n: usize| past.len().checked_sub(n).map(|at| past[at]);
        let rare: Vec<(Act, f64)> = acts
            .iter()
            .copied()
            .filter(|(act, _)| act.rare() && !past.contains(act))
            .collect();
        let mut can = if !rare.is_empty() && r.next() < 0.085 {
            rare
        } else {
            acts.iter()
                .copied()
                .filter(|(act, _)| !act.rare())
                .collect()
        };
        can.retain(|&(act, _)| {
            let act = Some(act);
            act != back(1) && !(past.len() > 2 && act == back(2) && back(1) == back(3))
        });
        if can.is_empty() {
            can = acts.to_vec();
        }
        let mut pick = r.next() * can.iter().fold(0.0, |sum, (_, weight)| sum + weight);
        can.iter()
            .find(|(_, weight)| {
                pick -= weight;
                pick < 0.0
            })
            .unwrap_or(&can[can.len() - 1])
            .0
    }

    /// The impatient one's next act, by how far he is in his crescendo: fifteen to thirty seconds
    /// with its peak, drawn each time, that ends on a sigh and starts again. Tired, he only sighs.
    fn impatient(&mut self, since: f64, r: &mut Rng) -> Act {
        if since >= TIRED_AFTER {
            return Act::BigSigh;
        }
        let round = match self.round {
            Some(round) if since >= round.at => round,
            _ => Round {
                at: since,
                rise: r.within([10.0, 21.0]),
                peak: r.within([5.0, 9.0]),
            },
        };
        self.round = Some(round);
        let into = since - round.at;
        let k = smooth(into / round.rise);
        self.eager = k;
        if into > round.rise + round.peak {
            self.round = None;
            return Act::BigSigh;
        }
        let w = |calm: f64, mid: f64, top: f64| {
            if k < 0.5 {
                lerp(calm, mid, k * 2.0)
            } else {
                lerp(mid, top, k * 2.0 - 1.0)
            }
        };
        let acts = [
            (Act::Sway, w(6.0, 2.4, 0.8)),
            (Act::Swing, w(2.5, 4.0, 5.0)),
            (Act::TapTap, w(1.5, 2.0, 2.0)),
            (Act::HuffWell, w(0.3, 2.2, 1.6)),
            (Act::LeanGrow, w(0.2, 2.0, 2.2)),
            (Act::HopHop, w(0.0, 0.8, 3.0)),
            (Act::YouAwayYou, w(1.2, 0.8, 0.2)),
            (Act::Peek, w(0.2, 0.5, 0.5)),
        ];
        self.draw(&acts, r)
    }

    /// The score of `act`, another way than last time (with two ways only, not always, or they
    /// would take turns), and which way.
    fn play(&mut self, act: Act, r: &mut Rng) -> (Score, usize) {
        self.past.push(act);
        if self.past.len() > 8 {
            self.past.remove(0);
        }
        let ways = act.ways();
        if ways == 0 {
            return (self.written(act, r).timed(), 0);
        }
        let last = self.last_way[act as usize].filter(|_| ways != 2 || r.next() >= 0.5);
        let mut way = (r.next() * (ways - usize::from(last.is_some())) as f64) as usize;
        if last.is_some_and(|last| way >= last) {
            way = (way + 1) % ways;
        }
        self.last_way[act as usize] = Some(way);
        (score(act, way, r).varied(r), way)
    }

    /// The score of an act written on the spot.
    fn written(&self, act: Act, r: &mut Rng) -> Score {
        let k = self.eager;
        match act {
            Act::Rush => phrase(
                Phrase {
                    syllables: [9.0, 13.0],
                    open: PHRASE.open.map(|v| v * 0.75),
                    nods: 0.1,
                    pace: 0.72,
                    ..PHRASE
                },
                r,
            ),
            Act::List => phrase(
                Phrase {
                    syllables: [3.0, 4.0],
                    nods: 1.0,
                    pace: 1.7,
                    ..PHRASE
                },
                r,
            ),
            Act::Grumble => phrase(
                Phrase {
                    open: PHRASE.open.map(|v| v * 0.6),
                    nods: 0.05,
                    pace: 0.95,
                    low: true,
                    ..PHRASE
                },
                r,
            ),
            Act::Exclaim => phrase(
                Phrase {
                    syllables: [2.0, 3.0],
                    open: PHRASE.open.map(|v| v * 1.12),
                    nods: 0.8,
                    pace: 1.35,
                    lifted: true,
                    ..PHRASE
                },
                r,
            ),
            Act::ReadSlow => phrase(
                Phrase {
                    syllables: [3.0, 5.0],
                    open: [0.5, 0.8],
                    nods: 0.0,
                    pace: 1.75,
                    ..PHRASE
                },
                r,
            ),
            Act::Hurried => phrase(
                Phrase {
                    syllables: [7.0, 12.0],
                    open: [0.7, 1.1],
                    nods: 0.2,
                    pace: 0.75,
                    breath: false,
                    ..PHRASE
                },
                r,
            ),
            Act::Murmur => phrase(
                Phrase {
                    syllables: [3.0, 6.0],
                    open: [0.45, 0.8],
                    nods: 0.0,
                    pace: 1.35,
                    breath: false,
                    ..PHRASE
                },
                r,
            ),
            Act::Whisper => phrase(
                Phrase {
                    syllables: [3.0, 6.0],
                    open: [0.22, 0.42],
                    nods: 0.0,
                    pace: 0.95,
                    breath: false,
                    low: true,
                    ..PHRASE
                },
                r,
            ),
            Act::Dictate => phrase(
                Phrase {
                    syllables: [3.0, 4.0],
                    open: [0.95, 1.3],
                    nods: 1.0,
                    pace: 1.7,
                    breath: false,
                    ..PHRASE
                },
                r,
            ),
            Act::Mumble => phrase(
                Phrase {
                    syllables: [3.0, 6.0],
                    open: [0.5, 0.8],
                    nods: 0.05,
                    breath: false,
                    low: true,
                    ..PHRASE
                },
                r,
            ),
            Act::Sway => {
                let n = count(r, 1.0, 4.0);
                let (beat, roll) = (r.within([0.5, 0.75]), r.within([2.5, 5.0]));
                let hx = r.within([0.4, 0.9]);
                swings(n, beat, roll, hx, 0.0, r)
            }
            Act::Swing => {
                let n = count(r, 2.0, 6.0);
                let beat = lerp(0.4, 0.26, k) * r.within([0.85, 1.2]);
                let roll = lerp(9.0, 14.0, k) * r.within([0.75, 1.1]);
                swings(n, beat, roll, lerp(1.2, 2.0, k), 0.5 + 0.5 * k, r)
            }
            _ => phrase(PHRASE, r),
        }
    }
}

/// A pause between two acts, in `[a, b]`: mostly a short one, now and then a long one.
fn pause([a, b]: [f64; 2], r: &mut Rng) -> f64 {
    if r.next() < 0.12 {
        r.within([b * 1.3, b * 2.4 + 0.4])
    } else {
        lerp(a, b, r.next().powf(1.4))
    }
}

/// A phrase of the one who talks to himself.
#[derive(Clone, Copy)]
struct Phrase {
    syllables: [f64; 2],
    open: [f64; 2],
    /// The share of syllables he nods on.
    nods: f64,
    pace: f64,
    /// Whether he takes a breath at its end.
    breath: bool,
    low: bool,
    lifted: bool,
}

const PHRASE: Phrase = Phrase {
    syllables: [5.0, 9.0],
    open: [0.75, 1.2],
    nods: 0.35,
    pace: 1.0,
    breath: true,
    low: false,
    lifted: false,
};

/// Syllables of uneven length and opening, each round ("o"), flat ("e") or plain ("a"), the eyes
/// going along the line, a nod on some, then a breath in.
fn phrase(p: Phrase, r: &mut Rng) -> Score {
    use Key::*;
    let pace = p.pace * r.within([0.85, 1.2]);
    let n = (r.within(p.syllables) + 0.5).floor() as usize;
    let (mut env, mut gaze) = (Vec::new(), Vec::new());
    let (mut at, mut x) = (0.02, -0.62);
    let reach = 1.24 / (n as f64 - 1.0).max(1.0);
    for i in 0..n {
        let long = i == n - 1 || r.next() < 0.25;
        let hold = r.within(if long { [0.07, 0.14] } else { [0.01, 0.04] });
        let (wide, less) =
            [(-0.52, 1.0), (-0.3, 1.0), (-0.3, 1.0), (0.06, 0.6)][(r.next() * 4.0) as usize];
        let v = r.within(p.open) * less;
        let (up, down) = (0.055 * pace.min(1.2), 0.075 * pace.min(1.3));
        env.push((MOpen, at, up, hold, down, v));
        env.push((MWide, at, up, hold, down, wide));
        if r.next() < p.nods {
            env.push((Pitch, at, 0.08, 0.02, 0.16, 0.26));
            env.push((Bob, at, 0.08, 0.02, 0.16, 0.75));
        }
        gaze.push([at, x, -0.05]);
        x += reach * r.within([0.7, 1.15]);
        let rest = if r.next() < 0.2 {
            0.1
        } else {
            r.within([0.0, 0.03])
        };
        at += (0.13 + hold + rest) * pace;
    }
    if p.low {
        env.push((Lid, 0.0, 0.15, at, 0.2, 0.18));
        env.push((Pitch, 0.0, 0.2, at, 0.25, 0.25));
    }
    if p.lifted {
        env.push((OpL, 0.0, 0.1, at * 0.8, 0.2, 1.0));
        env.push((OpR, 0.05, 0.1, at * 0.7, 0.2, 0.8));
        env.push((Pitch, 0.0, 0.12, at * 0.8, 0.2, -0.35));
    }
    if r.next() < 0.4 {
        let lid = if r.next() < 0.5 { OpL } else { OpR };
        env.push((lid, at * 0.4, 0.1, 0.25, 0.18, 0.7));
    }
    env.push((Roll, 0.0, at * 0.45, 0.0, at * 0.5, r.within([-4.0, 4.0])));
    // He does not always read from the left.
    if r.next() < 0.3 {
        for look in &mut gaze {
            look[1] = -look[1];
        }
    }
    gaze.push([at + 0.04, 0.0, 0.0]);
    if p.breath {
        env.push((Sy, at, 0.16, 0.02, 0.2, 0.03));
        env.push((MRound, at, 0.12, 0.04, 0.16, 0.5));
    }
    Score {
        gaze,
        env,
        ..Score::default()
    }
}

/// Swings from one foot to the other: the head goes on at the end of each, and hangs there.
fn swings(n: f64, beat: f64, roll: f64, hx: f64, loll: f64, r: &mut Rng) -> Score {
    use Key::*;
    let mut env = Vec::new();
    let mut side = if r.next() < 0.5 { 1.0 } else { -1.0 };
    for i in 0..n as usize {
        let at = i as f64 * beat;
        let k = r.within([0.85, 1.1]);
        env.push((Roll, at, beat * 0.8, 0.02, beat * 0.9, roll * side * k));
        env.push((Hx, at, beat * 0.75, 0.02, beat * 0.9, hx * side * k));
        env.push((
            Yaw,
            at + beat * 0.25,
            beat * 0.8,
            0.02,
            beat * 0.8,
            -0.3 * loll * side,
        ));
        env.push((
            Bob,
            at + beat * 0.5,
            beat * 0.35,
            0.0,
            beat * 0.4,
            0.9 * loll,
        ));
        if loll > 0.0 {
            env.push((
                Roll,
                at + beat * 0.6,
                beat * 0.3,
                0.0,
                beat * 0.45,
                4.0 * loll * side,
            ));
            env.push((
                Gx,
                at + beat * 0.2,
                beat * 0.7,
                0.0,
                beat * 0.8,
                -0.28 * loll * side,
            ));
        }
        side = -side;
    }
    Score {
        env,
        ..Score::default()
    }
}

/// A whole number from `a` to `b`.
fn count(r: &mut Rng, a: f64, b: f64) -> f64 {
    a + (r.next() * (b - a + 1.0)).floor()
}

fn times(n: f64, f: impl FnMut(f64) -> Vec<Env>) -> Vec<Env> {
    (0..n as usize).map(|i| i as f64).flat_map(f).collect()
}

/// A hop of height `v`.
fn hop(at: f64, v: f64) -> Vec<Env> {
    vec![
        (Key::Sy, at, 0.07, 0.0, 0.08, -0.08),
        (Key::Bob, at + 0.09, 0.14, 0.02, 0.15, -v),
        (Key::Sy, at + 0.39, 0.06, 0.0, 0.14, -0.07),
    ]
}

/// One side or the other.
fn either(r: &mut Rng) -> f64 {
    if r.next() < 0.5 { -1.0 } else { 1.0 }
}

/// `v` to one side then the other, the `i`th.
fn turns(i: f64, v: f64) -> f64 {
    if i % 2.0 != 0.0 { -v } else { v }
}

/// Both lids lift, one less and later than the other.
fn lids(r: &mut Rng, at: f64, rise: f64, hold: f64, fall: f64, v: f64) -> Vec<Env> {
    [Key::OpL, Key::OpR]
        .into_iter()
        .map(|key| {
            let at = at + r.within([0.0, 0.09]);
            (key, at, rise, hold, fall, v * r.within([0.5, 1.0]))
        })
        .collect()
}

/// The score of each way of an act, as the prototype writes it (`WAYS`): a table, a row of
/// numbers a line, which rustfmt would spread over a thousand lines.
#[rustfmt::skip]
#[allow(clippy::approx_constant)]
fn score(act: Act, way: usize, r: &mut Rng) -> Score {
    use Key::*;
    match (act, way) {
        (Act::Aside, 0) => Score { aside: true, mirror: true, gaze: vec![[0.0, 1.0, 1.0],
            [1.5, 0.0, 0.0]], ..Score::default() },
        (Act::Aside, 1) => Score { aside: true, mirror: true, gaze: vec![[0.0, 0.8, 1.0],
            [r.within([0.6, 1.0]), -0.7, 1.0], [r.within([1.6, 2.3]), 0.0, 0.0]],
            ..Score::default() },
        (Act::Aside, 2) => Score { aside: true, mirror: true, gaze: vec![[0.0, 1.0, 1.0],
            [0.5, 1.35, 1.2], [r.within([1.3, 2.6]), 0.0, 0.0]],
            env: vec![(MWide, 0.4, 0.2, 0.5, 0.3, -0.3)], ..Score::default() },
        (Act::SlowBlink, 0) => Score { env: vec![(Lid, 0.0, 0.2, 0.16, 0.34, 1.0),
            (Squint, 0.0, 0.2, 0.3, 0.38, 0.5)], ..Score::default() },
        (Act::SlowBlink, 1) => Score { env: vec![(Lid, 0.0, 0.2, 0.1, 0.25, 1.0),
            (Lid, 0.75, 0.16, 0.06, 0.3, 1.0)], ..Score::default() },
        (Act::SlowBlink, 2) => Score { env: vec![(Lid, 0.0, 0.35, 0.55, 0.45, 1.0),
            (Sy, 0.1, 0.5, 0.2, 0.6, 0.025), (Squint, 0.6, 0.3, 0.3, 0.4, 0.5)],
            ..Score::default() },
        (Act::Hum, 0) => Score { mirror: true, env: vec![(Roll, 0.0, 0.34, 0.12, 0.34, 4.5),
            (Roll, 0.86, 0.34, 0.12, 0.4, -4.5), (MOpen, 0.1, 0.14, 0.2, 0.16, 0.34),
            (MOpen, 0.95, 0.14, 0.24, 0.2, 0.34), (MWide, 0.1, 0.14, 1.0, 0.2, -0.3),
            (Squint, 0.0, 0.3, 1.2, 0.35, 0.35)], ..Score::default() },
        (Act::Hum, 1) => { let n = count(r, 3.0, 5.0); let b = r.within([0.32, 0.46]); Score {
            mirror: true, env: [times(n, |i| vec![(Roll, i * b, b * 0.8, 0.03, b * 0.9,
            if i % 2.0 != 0.0 { -4.0 } else { 4.0 }),
            (MOpen, i * b + 0.05, 0.1, 0.06, 0.12, r.within([0.18, 0.42]))]),
            vec![(MRound, 0.0, 0.15, n * b, 0.2, 0.7)]].concat(), ..Score::default() } },
        (Act::Hum, 2) => Score { mirror: true, env: [vec![(Yaw, 0.0, 0.5, 0.3, 0.6, 0.35),
            (Roll, 0.0, 0.5, 0.3, 0.6, 5.0)], times(count(r, 2.0, 4.0),
            |i| vec![(MOpen, 0.2 + i * 0.27, 0.08, 0.05, 0.1, r.within([0.2, 0.45]))])].concat(),
            ..Score::default() },
        (Act::Breath, 0) => Score { env: vec![(Sy, 0.0, 0.8, 0.1, 0.9, 0.045),
            (Sx, 0.0, 0.8, 0.1, 0.9, -0.018), (Bob, 0.0, 0.8, 0.1, 0.9, -0.4),
            (MRound, 1.0, 0.25, 0.2, 0.5, 0.55)], ..Score::default() },
        (Act::Breath, 1) => Score { env: vec![(Sy, 0.0, 0.5, 0.05, 0.5, 0.03),
            (Bob, 0.0, 0.5, 0.05, 0.5, -0.3), (MRound, 0.55, 0.12, 0.15, 0.25, 0.7)],
            ..Score::default() },
        (Act::Breath, 2) => Score { env: vec![(Sy, 0.0, 1.1, 0.35, 0.8, 0.055),
            (Bob, 0.0, 1.1, 0.35, 0.8, -0.5), (Lid, 0.7, 0.4, 0.4, 0.5, 0.45),
            (MRound, 1.4, 0.2, 0.3, 0.5, 0.8)], ..Score::default() },
        (Act::LookUp, 0) => Score { mirror: true, gaze: vec![[0.0, 0.3, -1.0], [1.5, 0.0, 0.0]],
            env: vec![(MRound, 0.4, 0.2, 0.6, 0.3, 0.6)], ..Score::default() },
        (Act::LookUp, 1) => Score { mirror: true, gaze: vec![[0.0, -0.4, -0.8], [0.5, 0.0, -1.0],
            [0.95, 0.45, -0.75], [r.within([1.5, 2.2]), 0.0, 0.0]], ..Score::default() },
        (Act::Yawn, 0) => Score { env: vec![(MRound, 0.0, 0.4, 0.9, 0.35, 1.0),
            (MOpen, 0.15, 0.5, 0.6, 0.35, 1.15), (Lid, 0.3, 0.4, 0.7, 0.4, 0.85),
            (Pitch, 0.0, 0.6, 0.5, 0.5, -0.6), (Sy, 0.0, 0.7, 0.4, 0.5, 0.06),
            (Lid, 2.0, 0.12, 0.05, 0.2, 1.0)], ..Score::default() },
        (Act::Yawn, 1) => Score { mirror: true, env: vec![(MRound, 0.0, 0.5, 1.2, 0.4, 1.0),
            (MOpen, 0.2, 0.6, 0.8, 0.4, 0.95), (Lid, 0.2, 0.5, 1.0, 0.4, 0.95),
            (Roll, 0.1, 0.7, 0.7, 0.6, 9.0), (Sy, 0.0, 0.8, 0.6, 0.5, 0.07)], ..Score::default() },
        (Act::Sneeze, 0) => Score { env: vec![(Pitch, 0.0, 0.55, 0.12, 0.08, -0.7),
            (Sy, 0.0, 0.55, 0.12, 0.08, 0.06), (Lid, 0.15, 0.4, 0.4, 0.3, 0.9),
            (MRound, 0.0, 0.4, 0.3, 0.06, 1.0), (MOpen, 0.1, 0.4, 0.2, 0.06, 0.5),
            (Bob, 0.72, 0.06, 0.05, 0.3, 2.2), (Pitch, 0.72, 0.06, 0.05, 0.35, 0.8),
            (MOpen, 0.74, 0.05, 0.05, 0.15, 0.7)], osc: vec![(Roll, 1.05, 0.5, 5.0, 5.0)],
            ..Score::default() },
        (Act::Sneeze, 1) => Score { env: vec![(Pitch, 0.0, 0.3, 0.05, 0.1, -0.45),
            (Pitch, 0.5, 0.4, 0.1, 0.08, -0.75), (Lid, 0.1, 0.25, 0.1, 0.2, 0.6),
            (Lid, 0.55, 0.3, 0.45, 0.3, 0.95), (MRound, 0.0, 0.3, 0.8, 0.06, 0.9),
            (Bob, 1.08, 0.06, 0.05, 0.32, 2.4), (MOpen, 1.08, 0.05, 0.07, 0.16, 0.8)],
            osc: vec![(Hx, 1.4, 0.5, 5.0, 1.2)], ..Score::default() },
        (Act::SleepBreath, 0) => Score { env: vec![(Sy, 0.0, 1.9, 0.1, 2.3, 0.05),
            (Sx, 0.0, 1.9, 0.1, 2.3, -0.022), (Bob, 0.0, 1.9, 0.1, 2.3, -0.5),
            (MOpen, 0.0, 1.9, 0.1, 2.3, 0.4)], ..Score::default() },
        (Act::SleepBreath, 1) => Score { env: vec![(Sy, 0.0, 1.5, 0.3, 1.9, 0.04),
            (Bob, 0.0, 1.5, 0.3, 1.9, -0.4), (MOpen, 0.2, 1.4, 0.3, 1.6, 0.3),
            (MWide, 1.9, 0.4, 0.2, 0.6, -0.3)], ..Score::default() },
        (Act::DeepBreath, 0) => Score { env: vec![(Sy, 0.0, 2.3, 0.5, 2.6, 0.075),
            (Sx, 0.0, 2.3, 0.5, 2.6, -0.03), (Bob, 0.0, 2.3, 0.5, 2.6, -0.8),
            (MOpen, 0.3, 2.0, 0.4, 2.2, 0.65)], ..Score::default() },
        (Act::DeepBreath, 1) => Score { env: times(2.0, |i| vec![(Sy, i * 2.1, 0.9, 0.05, 1.1,
            0.045), (Bob, i * 2.1, 0.9, 0.05, 1.1, -0.45),
            (MOpen, i * 2.1, 0.9, 0.05, 1.1, r.within([0.25, 0.55]))]), ..Score::default() },
        (Act::Shift, 0) => Score { env: vec![(Roll, 0.0, 1.0, 2.6, 1.2, -8.0),
            (Sy, 0.2, 0.6, 0.0, 0.8, 0.03)], ..Score::default() },
        (Act::Shift, 1) => Score { env: vec![(Roll, 0.0, 0.9, 1.4, 1.0, 6.0),
            (Pitch, 0.0, 0.9, 1.4, 1.0, 0.3), (MWide, 0.5, 0.2, 0.3, 0.3, 0.3)],
            ..Score::default() },
        (Act::Snort, 0) => Score { env: vec![(Pitch, 0.0, 1.3, 0.0, 0.09, 0.8),
            (Bob, 0.0, 1.3, 0.0, 0.09, 1.3), (Bob, 1.36, 0.08, 0.0, 0.3, -1.0),
            (OpL, 1.4, 0.1, 0.5, 0.7, 0.55), (OpR, 1.46, 0.1, 0.35, 0.7, 0.5),
            (MOpen, 1.36, 0.06, 0.1, 0.3, 0.5)], ..Score::default() },
        (Act::Snort, 1) => Score { mirror: true, env: vec![(Roll, 0.0, 1.6, 0.0, 0.12, 11.0),
            (Roll, 1.75, 0.2, 0.1, 0.5, -3.0), (OpR, 1.7, 0.12, 0.6, 0.8, 0.6),
            (MWide, 1.7, 0.1, 0.3, 0.4, -0.3)], ..Score::default() },
        (Act::Hm2, 0) => Score { mirror: true, gaze: vec![[0.0, 0.42, -1.35], [0.95, 0.0, 0.0]],
            env: vec![(OpR, 0.0, 0.12, 0.8, 0.2, 1.0), (OpL, 0.05, 0.14, 0.7, 0.2, 0.45),
            (Roll, 0.0, 0.25, 0.6, 0.3, -5.0), (MRound, 0.1, 0.12, 0.4, 0.18, 1.0),
            (MOpen, 0.18, 0.12, 0.16, 0.18, 0.3)], ..Score::default() },
        (Act::Hm2, 1) => Score { mirror: true, gaze: vec![[0.0, -0.55, -1.2], [0.55, 0.5, -1.3],
            [r.within([1.1, 1.6]), 0.0, 0.0]], env: [lids(r, 0.0, 0.12, 0.95, 0.2, 1.0),
            vec![(MRound, 0.6, 0.12, 0.35, 0.18, 1.0),
            (MOpen, 0.65, 0.1, 0.2, 0.18, 0.35)]].concat(), ..Score::default() },
        (Act::Hm2, 2) => Score { mirror: true, gaze: vec![[0.0, 0.75, -0.6], [1.25, 0.0, 0.0]],
            env: vec![(OpR, 0.0, 0.12, 1.0, 0.2, 1.0), (Lid, 0.35, 0.15, 0.5, 0.2, 0.2),
            (Roll, 0.0, 0.3, 0.8, 0.3, 7.0), (MWide, 0.1, 0.15, 0.9, 0.2, -0.45),
            (MDx, 0.2, 0.15, 0.7, 0.2, 0.9)], ..Score::default() },
        (Act::Nono, 0) => Score { osc: vec![(Hx, 0.05, 1.0, 2.6, 0.7)],
            env: vec![(Yaw, 0.0, 0.14, 0.0, 0.16, -0.5), (Yaw, 0.2, 0.15, 0.0, 0.17, 0.55),
            (Yaw, 0.42, 0.15, 0.0, 0.17, -0.5), (Yaw, 0.64, 0.15, 0.0, 0.22, 0.32),
            (MOpen, 0.05, 0.07, 0.05, 0.1, 0.75), (MWide, 0.05, 0.07, 0.05, 0.1, -0.4),
            (MOpen, 0.46, 0.07, 0.06, 0.12, 0.85), (MWide, 0.46, 0.07, 0.06, 0.12, -0.45),
            (Lid, 0.0, 0.12, 0.75, 0.2, 0.28)], ..Score::default() },
        (Act::Nono, 1) => { let n = count(r, 2.0, 5.0); let b = r.within([0.17, 0.25]); Score {
            mirror: true, env: [times(n, |i| vec![(Yaw, i * b, b * 0.7, 0.0, b * 0.8,
            (if i % 2.0 != 0.0 { 0.5 } else { -0.5 }) * (1.0 - i / (n + 2.0)))]),
            vec![(MOpen, 0.05, 0.07, 0.05, 0.1, 0.7), (MWide, 0.05, 0.07, 0.05, 0.1, -0.4),
            (Lid, 0.0, 0.12, n * b, 0.2, 0.3)]].concat(), ..Score::default() } },
        (Act::Nono, 2) => Score { env: vec![(Roll, 0.0, 0.18, 0.0, 0.2, -5.0),
            (Roll, 0.28, 0.18, 0.0, 0.2, 5.0), (Roll, 0.56, 0.18, 0.0, 0.25, -3.0),
            (MWide, 0.0, 0.1, 0.7, 0.2, 0.25), (Lid, 0.0, 0.1, 0.8, 0.2, 0.4)],
            ..Score::default() },
        (Act::Aha, 0) => Score { env: [lids(r, 0.0, 0.08, 0.7, 0.25, 1.0),
            vec![(Grow, 0.0, 0.1, 0.6, 0.25, 0.12)], hop(0.02, 1.8),
            vec![(MRound, 0.05, 0.08, 0.3, 0.15, 1.0), (MOpen, 0.05, 0.08, 0.25, 0.15, 0.6),
            (Pitch, 0.75, 0.1, 0.0, 0.2, 0.35), (Pitch, 1.05, 0.1, 0.0, 0.25, 0.3)]].concat(),
            ..Score::default() },
        (Act::Aha, 1) => Score { mirror: true, gaze: vec![[0.0, 0.3, -1.4], [0.7, 0.0, 0.0]],
            env: [lids(r, 0.0, 0.1, 0.55, 0.2, 1.0), vec![(Roll, 0.0, 0.12, 0.45, 0.25, 8.0),
            (MOpen, 0.1, 0.07, 0.25, 0.12, 0.85)]].concat(), ..Score::default() },
        (Act::GoesBy, 0) => Score { env: vec![(Gx, 0.0, 0.8, 0.7, 0.8, 1.32),
            (Yaw, 0.1, 0.85, 0.6, 0.85, 0.7), (Roll, 0.1, 0.85, 0.6, 0.85, 3.5),
            (MRound, 0.75, 0.2, 0.3, 0.25, 0.7)], ..Score::default() },
        (Act::GoesBy, 1) => { let h = r.within([0.1, 1.2]); Score {
            env: vec![(Gx, 0.0, 1.15, h, 0.75, 1.32), (Yaw, 0.12, 1.15, h, 0.75, 0.72),
            (Gy, 0.2, 0.5, h, 0.7, -0.35), (Pitch, 0.6, 0.3, 0.1, 0.4, 0.25)],
            ..Score::default() } },
        (Act::GoesBy, 2) => Score { env: vec![(Gx, 0.0, 0.45, 0.3, 0.1, 0.6),
            (Gx, 0.7, 0.55, r.within([0.3, 0.9]), 0.7, 1.3), (Yaw, 0.1, 0.6, 0.2, 0.3, 0.3),
            (Yaw, 0.75, 0.6, 0.5, 0.75, 0.7), (MRound, 1.2, 0.15, 0.3, 0.25, 0.8)],
            ..Score::default() },
        (Act::Zips, 0) => Score { gaze: vec![[0.0, 1.3, 0.0], [r.within([0.8, 1.6]), 0.0, 0.0]],
            env: vec![(Yaw, 0.06, 0.3, 0.5, 0.5, 0.4), (Grow, 0.0, 0.1, 0.4, 0.3, 0.08),
            (MOpen, 0.08, 0.08, 0.15, 0.2, 0.4)], ..Score::default() },
        (Act::Zips, 1) => Score { gaze: vec![[0.0, 1.3, 0.1], [0.45, 0.1, 0.0], [0.9, 1.3, -0.1],
            [1.7, 0.0, 0.0]], ..Score::default() },
        (Act::PassesOver, 0) => Score { env: vec![(Gx, 0.0, 0.7, 0.0, 0.7, 0.8),
            (Gy, 0.0, 0.7, 0.0, 0.7, -1.0), (Gx, 0.7, 0.7, 0.4, 0.8, 0.55),
            (Pitch, 0.1, 0.7, 0.0, 0.7, -0.5), (Yaw, 0.1, 1.2, 0.4, 0.9, 0.65),
            (Roll, 0.1, 0.9, 0.2, 0.9, 5.0)], ..Score::default() },
        (Act::PassesOver, 1) => Score { env: vec![(Gx, 0.0, 1.0, 0.3, 0.9, 1.3),
            (Gy, 0.1, 0.5, 0.0, 0.5, 0.75), (Yaw, 0.1, 1.05, 0.2, 0.9, 0.7),
            (MRound, 1.0, 0.2, 0.2, 0.3, 0.7)], ..Score::default() },
        (Act::FollowsNod, 0) => Score { env: vec![(Bob, 0.0, 0.2, 0.0, 0.26, 0.8),
            (Pitch, 0.0, 0.2, 0.0, 0.26, 0.4), (Bob, 0.55, 0.2, 0.0, 0.3, 0.6),
            (Pitch, 0.55, 0.2, 0.0, 0.3, 0.3)], ..Score::default() },
        (Act::FollowsNod, 1) => Score { env: times(count(r, 1.0, 4.0),
            |i| vec![(Bob, i * 0.36, 0.14, 0.0, 0.2, 0.7),
            (Pitch, i * 0.36, 0.14, 0.0, 0.2, r.within([0.2, 0.45]))]), ..Score::default() },
        (Act::FollowsNod, 2) => Score { mirror: true, env: vec![(Roll, 0.0, 0.35, 0.8, 0.4, 7.0),
            (Pitch, 0.4, 0.16, 0.0, 0.25, 0.35), (MWide, 0.2, 0.2, 0.7, 0.3, 0.25)],
            ..Score::default() },
        (Act::GlanceBack, 0) => Score { gaze: vec![[0.0, 0.62, -0.1], [1.1, 0.0, 0.0]],
            ..Score::default() },
        (Act::GlanceBack, 1) => Score { gaze: vec![[0.0, 0.65, -0.15], [r.within([0.5, 1.6]),
            0.0, 0.0]], env: vec![(OpL, 0.05, 0.12, 0.4, 0.2, 0.8),
            (Pitch, 0.35, 0.12, 0.0, 0.2, 0.3)], ..Score::default() },
        (Act::GlanceBack, 2) => Score { gaze: vec![[0.0, 0.65, 0.5], [0.8, 0.65, -0.2],
            [1.6, 0.0, 0.0]], ..Score::default() },
        (Act::YouAwayYou, 0) => Score { mirror: true, gaze: vec![[0.0, 0.75, 0.55],
            [0.95, 0.0, 0.0]], env: vec![(Bob, 1.05, 0.14, 0.0, 0.18, -0.9),
            (Squint, 1.0, 0.2, 0.5, 0.4, 0.3)], ..Score::default() },
        (Act::YouAwayYou, 1) => Score { mirror: true, gaze: vec![[0.0, -0.8, 0.2], [0.7, 0.8, 0.3],
            [r.within([1.3, 1.9]), 0.0, 0.0]], env: vec![(MWide, 0.2, 0.2, 0.9, 0.3, -0.3)],
            ..Score::default() },
        (Act::YouAwayYou, 2) => Score { mirror: true, gaze: vec![[0.0, 0.35, -0.7],
            [1.2, 0.0, 0.0]], env: [vec![(MRound, 0.2, 0.2, 0.6, 0.2, 0.9)],
            hop(1.25, r.within([0.7, 1.5]))].concat(), ..Score::default() },
        (Act::Peek, 0) => Score { env: vec![(Bob, 0.0, 0.5, 0.7, 0.12, 5.0),
            (Sy, 0.0, 0.5, 0.7, 0.12, -0.12), (Bob, 1.32, 0.1, 0.02, 0.2, -2.4),
            (Grow, 1.3, 0.1, 0.5, 0.3, 0.15), (Squint, 0.2, 0.3, 0.7, 0.1, 0.5)],
            ..Score::default() },
        (Act::Peek, 1) => Score { mirror: true, env: vec![(Hx, 0.0, 0.5, 0.6, 0.2, 2.4),
            (Roll, 0.0, 0.5, 0.6, 0.2, 15.0), (Grow, 0.4, 0.3, 0.3, 0.3, 0.12),
            (MRound, 0.4, 0.2, 0.3, 0.2, 0.8)], ..Score::default() },
        (Act::TapTap, 0) => Score { env: vec![(Bob, 0.0, 0.07, 0.0, 0.08, -1.5),
            (Sy, 0.14, 0.04, 0.0, 0.06, -0.07), (Bob, 0.22, 0.07, 0.0, 0.09, -1.7),
            (Sy, 0.38, 0.05, 0.0, 0.15, -0.08), (Pitch, 0.36, 0.08, 0.0, 0.16, 0.3)],
            ..Score::default() },
        (Act::TapTap, 1) => { let b = r.within([0.19, 0.25]); Score { env: times(count(r, 3.0, 5.0),
            |i| vec![(Bob, i * b, 0.07, 0.0, 0.09, -r.within([0.9, 1.7])),
            (Sy, i * b + 0.13, 0.04, 0.0, 0.06, -0.06)]), ..Score::default() } },
        (Act::TapTap, 2) => Score { mirror: true, env: times(count(r, 2.0, 4.0),
            |i| vec![(Roll, i * 0.23, 0.08, 0.0, 0.12, if i % 2.0 != 0.0 { -6.0 } else { 6.0 }),
            (Bob, i * 0.23, 0.08, 0.0, 0.1, -1.2)]), ..Score::default() },
        (Act::HopHop, 0) => Score { mirror: true, env: vec![(Sy, 0.0, 0.08, 0.0, 0.08, -0.1),
            (Bob, 0.09, 0.14, 0.02, 0.15, -3.0), (Sy, 0.4, 0.05, 0.0, 0.09, -0.11),
            (Bob, 0.49, 0.13, 0.02, 0.15, -2.7), (Sy, 0.79, 0.06, 0.0, 0.2, -0.1),
            (Roll, 0.09, 0.16, 0.05, 0.2, 7.0), (Roll, 0.5, 0.16, 0.05, 0.24, -7.0),
            (MWide, 0.05, 0.1, 0.7, 0.2, -0.25)], ..Score::default() },
        (Act::HopHop, 1) => Score { mirror: true, env: [hop(0.0, 3.0), hop(0.44, 2.2),
            hop(0.86, 1.4), vec![(Hx, 0.0, 0.4, 0.2, 0.6, 1.8)]].concat(), ..Score::default() },
        (Act::HopHop, 2) => Score { mirror: true, env: [hop(0.0, 1.6), hop(0.46, 3.2),
            vec![(Yaw, 0.5, 0.14, 0.05, 0.25, 0.6), (Roll, 0.5, 0.14, 0.05, 0.25, -8.0)]].concat(),
            ..Score::default() },
        (Act::LeanGrow, 0) => Score { env: vec![(Sx, 0.0, 0.3, 0.75, 0.22, 0.09),
            (Sy, 0.0, 0.3, 0.75, 0.22, 0.1), (Pitch, 0.0, 0.3, 0.75, 0.22, 0.35),
            (Grow, 0.1, 0.55, 0.45, 0.2, 0.17), (MWide, 0.1, 0.2, 0.75, 0.2, -0.35),
            (Bob, 1.3, 0.07, 0.0, 0.12, -0.9)], ..Score::default() },
        (Act::LeanGrow, 1) => Score { mirror: true, env: vec![(Sx, 0.0, 0.25, 0.2, 0.15, 0.06),
            (Sy, 0.0, 0.25, 0.2, 0.15, 0.07), (Grow, 0.0, 0.25, 0.2, 0.15, 0.1),
            (Sx, 0.65, 0.2, 0.7, 0.2, 0.09), (Sy, 0.65, 0.2, 0.7, 0.2, 0.1),
            (Grow, 0.65, 0.2, 0.7, 0.2, 0.17), (Roll, 0.65, 0.2, 0.7, 0.2, 8.0)],
            ..Score::default() },
        (Act::LeanGrow, 2) => Score { env: vec![(Sx, 0.0, 0.7, 0.5, 0.15, 0.1),
            (Sy, 0.0, 0.7, 0.5, 0.15, 0.1), (Pitch, 0.0, 0.7, 0.5, 0.15, 0.4),
            (Grow, 0.2, 0.7, 0.3, 0.2, 0.17), (OpL, 0.2, 0.3, 0.8, 0.2, 1.0)],
            osc: vec![(Hx, 0.75, 0.5, 7.0, 0.7)], ..Score::default() },
        (Act::HuffWell, 0) => Score { mirror: true, gaze: vec![[0.0, 0.55, -1.3], [1.75, 0.0, 0.0]],
            env: vec![(Roll, 0.0, 0.3, 1.2, 0.2, 7.0), (Sx, 0.25, 0.4, 0.35, 0.12, 0.09),
            (MWide, 0.25, 0.3, 0.45, 0.1, -0.5), (MOpen, 1.12, 0.09, 0.22, 0.2, 0.42),
            (MWide, 1.12, 0.09, 0.22, 0.2, -0.5), (Sy, 1.1, 0.14, 0.15, 0.3, -0.06),
            (Bob, 1.75, 0.1, 0.02, 0.15, -2.4), (Sy, 2.02, 0.06, 0.0, 0.18, -0.07),
            (Grow, 1.75, 0.12, 0.5, 0.3, 0.18), (Roll, 1.85, 0.16, 0.45, 0.3, -9.0),
            (MOpen, 1.95, 0.08, 0.05, 0.12, 0.6)], ..Score::default() },
        (Act::HuffWell, 1) => Score { mirror: true, gaze: vec![[0.0, -0.7, -1.1],
            [0.55, 0.6, -1.25], [1.6, 0.0, 0.0]], env: [vec![(Sx, 0.4, 0.4, 0.3, 0.12, 0.08),
            (MWide, 0.4, 0.3, 0.4, 0.12, -0.5), (MOpen, 1.15, 0.09, 0.15, 0.2, 0.45)],
            hop(1.6, 2.0), vec![(Roll, 1.65, 0.16, 0.5, 0.35, r.within([6.0, 11.0]))]].concat(),
            ..Score::default() },
        (Act::HuffWell, 2) => Score { mirror: true, gaze: vec![[0.0, 0.9, 0.3], [1.5, 0.0, 0.0]],
            env: vec![(Roll, 0.0, 0.35, 0.9, 0.18, 10.0), (Lid, 0.1, 0.3, 0.8, 0.12, 0.35),
            (MRound, 0.3, 0.2, 0.6, 0.15, 0.9), (Grow, 1.5, 0.1, 0.5, 0.3, 0.17),
            (OpL, 1.5, 0.08, 0.5, 0.3, 1.0), (MOpen, 1.6, 0.08, 0.06, 0.12, r.within([0.4, 0.7]))],
            ..Score::default() },
        (Act::BigSigh, 0) => Score { env: vec![(Sy, 0.0, 0.45, 0.05, 0.3, 0.05),
            (Sy, 0.65, 0.45, 0.3, 0.9, -0.07), (Bob, 0.6, 0.5, 0.3, 0.9, 1.4),
            (Pitch, 0.6, 0.5, 0.3, 0.9, 0.35), (Lid, 0.55, 0.35, 0.5, 0.8, 0.5),
            (MRound, 0.6, 0.15, 0.4, 0.4, 0.9)], ..Score::default() },
        (Act::BigSigh, 1) => Score { mirror: true, env: vec![(Roll, 0.2, 0.7, 0.6, 0.9, 9.0),
            (Bob, 0.3, 0.6, 0.5, 0.9, 1.6), (Sy, 0.3, 0.6, 0.5, 0.9, -0.06),
            (MRound, 0.3, 0.2, 0.6, 0.4, 0.8), (Lid, 0.2, 0.4, 0.8, 0.7, 0.45)],
            ..Score::default() },
        (Act::BigSigh, 2) => Score { env: vec![(Sy, 0.0, 0.7, 0.1, 0.4, 0.06),
            (Lid, 0.5, 0.4, 0.9, 0.6, 0.9), (Sy, 1.0, 0.5, 0.4, 0.8, -0.05),
            (Bob, 1.0, 0.5, 0.4, 0.8, 1.3), (MOpen, 1.0, 0.2, 0.3, 0.4, 0.4),
            (MWide, 1.0, 0.2, 0.3, 0.4, -0.4)], ..Score::default() },
        (Act::Joy, 0) => Score { mirror: true, env: vec![(Sy, 0.0, 0.08, 0.0, 0.08, -0.08),
            (Bob, 0.09, 0.15, 0.02, 0.16, -2.2), (Sy, 0.42, 0.06, 0.0, 0.14, -0.07),
            (Roll, 0.05, 0.2, 0.05, 0.22, 8.0), (Roll, 0.48, 0.22, 0.05, 0.24, -7.0),
            (Roll, 0.95, 0.2, 0.05, 0.3, 4.0), (MOpen, 0.05, 0.1, 0.3, 0.2, 0.55),
            (Squint, 0.0, 0.2, 1.1, 0.35, 0.3)], ..Score::default() },
        (Act::Joy, 1) => Score { env: vec![(Pitch, 0.1, 0.2, 0.05, 0.3, 0.45),
            (Bob, 0.1, 0.2, 0.05, 0.3, 0.9), (Pitch, 0.75, 0.18, 0.02, 0.35, 0.3),
            (Bob, 0.75, 0.18, 0.02, 0.35, 0.6), (Squint, 0.0, 0.25, 1.4, 0.4, 0.35),
            (Sy, 1.35, 0.35, 0.1, 0.5, r.within([0.03, 0.05])),
            (MRound, 1.6, 0.15, 0.15, 0.35, 0.6)], ..Score::default() },
        (Act::Joy, 2) => { let n = count(r, 4.0, 6.0); let b = r.within([0.24, 0.31]); Score {
            mirror: true, env: [times(n, |i| vec![(Roll, i * b, b * 0.8, 0.0, b * 0.9,
            (if i % 2.0 != 0.0 { -9.0 } else { 9.0 }) * (1.0 - i / (n + 3.0))),
            (Hx, i * b, b * 0.8, 0.0, b * 0.9, (if i % 2.0 != 0.0 { -1.3 } else {
            1.3 }) * (1.0 - i / (n + 3.0))), (Bob, i * b + b * 0.4, b * 0.4, 0.0, b * 0.4, -1.0)]),
            vec![(MOpen, 0.05, 0.1, 0.45, 0.2, 0.5), (Squint, 0.0, 0.2, n * b, 0.4, 0.3)]].concat(),
            ..Score::default() } },
        (Act::Nod, 0) => Score { env: vec![(Pitch, 0.0, 0.26, 0.04, 0.4, 0.34),
            (Bob, 0.0, 0.26, 0.04, 0.4, 0.6), (Squint, 0.0, 0.3, 0.1, 0.45, 0.25)],
            ..Score::default() },
        (Act::Nod, 1) => Score { env: times(count(r, 2.0, 3.0),
            |i| vec![(Pitch, i * 0.34, 0.12, 0.0, 0.18, 0.28),
            (Bob, i * 0.34, 0.12, 0.0, 0.18, 0.5)]), ..Score::default() },
        (Act::Ohno, 0) => Score { osc: vec![(Hx, 0.55, 1.1, 3.0, 1.7), (Roll, 0.55, 1.1, 3.0, 7.0)],
            env: vec![(MRound, 0.0, 0.1, 0.35, 0.2, 1.0), (MOpen, 0.0, 0.1, 0.35, 0.2, 0.75),
            (OpL, 0.0, 0.08, 0.35, 0.25, 1.0), (OpR, 0.0, 0.08, 0.35, 0.25, 1.0),
            (Bob, 0.55, 0.4, 0.6, 0.7, 1.0), (Sy, 0.55, 0.4, 0.6, 0.7, -0.05),
            (MPhase, 0.6, 1.5, 0.0, 0.0, 12.56637)], ..Score::default() },
        (Act::Ohno, 1) => Score { env: vec![(OpL, 0.0, 0.08, 0.7, 0.5, 1.0),
            (OpR, 0.05, 0.08, 0.6, 0.5, 1.0), (MRound, 0.0, 0.1, 0.5, 0.4, 1.0),
            (MOpen, 0.0, 0.1, 0.3, 0.5, 0.8), (Bob, 0.5, 1.0, 0.5, 0.7, 2.0),
            (Sy, 0.5, 1.0, 0.5, 0.7, -0.09), (Sx, 0.5, 1.0, 0.5, 0.7, 0.03),
            (Pitch, 0.5, 1.0, 0.5, 0.7, 0.4), (MPhase, 0.8, 1.6, 0.0, 0.0, 12.56637)],
            ..Score::default() },
        (Act::Ohno, 2) => Score { mirror: true, gaze: vec![[0.0, -0.8, 0.0], [0.34, 0.8, 0.0],
            [0.68, -0.7, 0.1], [1.05, 0.0, 0.0]], env: vec![(OpL, 0.0, 0.08, 0.95, 0.3, 1.0),
            (OpR, 0.04, 0.08, 0.9, 0.3, 1.0), (MWide, 0.0, 0.1, 0.9, 0.3, 0.12),
            (MPhase, 0.0, 1.2, 0.0, 0.0, 12.56637), (Bob, 1.1, 0.4, 0.4, 0.6, 1.2)],
            osc: vec![(Roll, 1.1, 0.8, 4.0, 7.0)], ..Score::default() },
        (Act::Tremble, 0) => Score { osc: vec![(Hx, 0.0, 0.55, 5.5, 0.7),
            (Roll, 0.0, 0.55, 5.5, 2.0)], env: vec![(MPhase, 0.0, 0.7, 0.0, 0.0, 6.28318)],
            ..Score::default() },
        (Act::Tremble, 1) => Score { osc: vec![(Roll, 0.0, 0.8, 4.0, 3.0)],
            env: vec![(Lid, 0.0, 0.2, 0.4, 0.3, 0.3), (MPhase, 0.0, 0.9, 0.0, 0.0, 6.28318)],
            ..Score::default() },
        (Act::Sigh, 0) => Score { env: vec![(Bob, 0.0, 0.6, 0.1, 0.9, 0.8),
            (Sy, 0.0, 0.6, 0.1, 0.9, -0.04), (Lid, 0.0, 0.5, 0.3, 0.7, 0.3),
            (MWide, 0.0, 0.6, 0.1, 0.9, -0.2)], ..Score::default() },
        (Act::Sigh, 1) => Score { mirror: true, env: vec![(Yaw, 0.0, 0.5, 0.6, 0.7, 0.35),
            (Pitch, 0.0, 0.5, 0.6, 0.7, 0.4), (Bob, 0.0, 0.5, 0.6, 0.7, 0.8),
            (MWide, 0.3, 0.3, 0.4, 0.5, -0.25)], ..Score::default() },
        (Act::LookDown, 0) => Score { mirror: true, gaze: vec![[0.0, 0.4, 0.8], [1.6, 0.0, 0.0]],
            ..Score::default() },
        (Act::LookDown, 1) => Score { mirror: true, gaze: vec![[0.0, 0.6, 0.3], [0.8, -0.5, 0.6],
            [1.8, 0.0, 0.0]], env: vec![(MWide, 0.4, 0.3, 0.6, 0.4, -0.2)], ..Score::default() },
        (Act::Huff, 0) => Score { osc: vec![(Yaw, 0.0, 0.5, 12.0, 0.05),
            (Roll, 0.0, 0.5, 9.0, 1.4)], env: vec![(Sx, 0.5, 0.07, 0.0, 0.2, 0.045),
            (Sy, 0.5, 0.07, 0.0, 0.2, 0.045), (MWide, 0.46, 0.08, 0.0, 0.24, -0.35)],
            ..Score::default() },
        (Act::Huff, 1) => Score { env: vec![(Sx, 0.0, 0.35, 0.25, 0.12, 0.06),
            (Sy, 0.0, 0.35, 0.25, 0.12, 0.03), (MWide, 0.0, 0.3, 0.3, 0.1, -0.45),
            (MOpen, 0.62, 0.07, 0.1, 0.2, 0.35), (Sy, 0.62, 0.12, 0.05, 0.35, -0.05)],
            ..Score::default() },
        (Act::Huff, 2) => Score { mirror: true, env: vec![(Roll, 0.0, 0.12, 0.05, 0.2, 5.0),
            (Roll, 0.35, 0.12, 0.05, 0.3, -4.0), (Lid, 0.0, 0.12, 0.6, 0.3, 0.2)],
            ..Score::default() },
        (Act::Sulk, 0) => Score { mirror: true, gaze: vec![[0.0, 0.8, 0.1], [2.0, 0.0, 0.0]],
            env: vec![(MDx, 0.2, 0.3, 1.2, 0.4, -0.7)], ..Score::default() },
        (Act::Sulk, 1) => Score { mirror: true, gaze: vec![[0.0, 0.5, -0.8], [1.3, 0.0, 0.0]],
            env: vec![(Lid, 0.2, 0.3, 0.6, 0.3, 0.25), (MWide, 0.2, 0.2, 0.7, 0.3, -0.3)],
            ..Score::default() },
        (Act::Wave, 0) => Score { env: vec![(EyL, 0.0, 0.24, 0.0, 0.28, -2.0),
            (EyR, 0.2, 0.24, 0.0, 0.28, -2.0), (MDy, 0.38, 0.22, 0.0, 0.26, -0.9)],
            ..Score::default() },
        (Act::Wave, 1) => Score { env: vec![(EyL, 0.0, 0.2, 0.05, 0.22, -2.4),
            (EyR, 0.14, 0.2, 0.05, 0.22, -2.4), (MDy, 0.28, 0.2, 0.0, 0.25, -1.0),
            (Sy, 0.0, 0.3, 0.0, 0.35, 0.025)], ..Score::default() },
        (Act::WaveBack, 0) => Score { env: vec![(EyR, 0.0, 0.24, 0.0, 0.28, -1.7),
            (EyL, 0.2, 0.24, 0.0, 0.28, -2.2), (MDy, 0.38, 0.22, 0.0, 0.26, -0.9)],
            ..Score::default() },
        (Act::WaveBack, 1) => Score { env: vec![(EyR, 0.0, 0.3, 0.0, 0.3, 1.5),
            (EyL, 0.2, 0.3, 0.0, 0.3, 1.2), (MDy, 0.4, 0.25, 0.0, 0.3, 0.6)], ..Score::default() },
        (Act::Swap, 0) => Score { env: vec![(EyL, 0.0, 0.2, r.within([0.3, 1.0]), 0.25, -1.3),
            (EyR, 0.04, 0.2, r.within([0.3, 1.0]), 0.25, 1.3), (Roll, 0.0, 0.3, 0.4, 0.3, 4.0)],
            ..Score::default() },
        (Act::Swap, 1) => Score { env: vec![(EyR, 0.0, 0.25, 0.3, 0.3, -1.6),
            (MDy, 0.1, 0.25, 0.2, 0.3, -0.6), (Lid, r.within([0.3, 0.6]), 0.1, 0.03, 0.18, 1.0)],
            ..Score::default() },
        (Act::Swap, 2) => Score { mirror: true, gaze: vec![[0.0, 0.7, 0.0], [0.5, -0.7, 0.0],
            [1.0, 0.0, 0.0]], env: vec![(EyL, 0.0, 0.2, 0.0, 0.25, -1.4),
            (EyR, 0.5, 0.2, 0.0, 0.25, -1.4)], ..Score::default() },
        (Act::Juggle, 0) => { let b = r.within([0.26, 0.36]); Score {
            env: [times(count(r, 2.0, 3.0), |i| vec![(EyL, i * b * 2.0, b * 0.9, 0.0, b, -2.0),
            (EyR, i * b * 2.0 + b, b * 0.9, 0.0, b, -1.8)]),
            vec![(MRound, 0.0, 0.2, b * 3.0, 0.3, 0.5)]].concat(), ..Score::default() } },
        (Act::Juggle, 1) => Score { env: [vec![(EyL, 0.0, 0.18, 0.02, 0.2, -1.8),
            (EyR, 0.03, 0.18, 0.02, 0.2, -1.8)], hop(0.0, 0.9),
            vec![(MOpen, 0.1, 0.1, 0.1, 0.15, 0.25)]].concat(), ..Score::default() },
        // Calm.
        (Act::LongBlink, 0) => Score { env: vec![(Lid, 0.0, 0.7, 0.9, 0.9, 1.0),
            (Pitch, 0.1, 0.8, 0.7, 0.9, 0.3), (MCurve, 0.2, 0.6, 0.9, 0.8, -0.12)],
            ..Score::default() },
        (Act::LongBlink, 1) => Score { env: vec![(Lid, 0.0, 0.6, 1.4, 1.0, 1.0),
            (Sy, 0.3, 0.8, 0.4, 1.0, 0.05), (MCurve, 0.2, 0.6, 1.2, 0.8, -0.12)],
            ..Score::default() },
        (Act::DeepIn, 0) => Score { env: vec![(Sy, 0.0, 1.2, 0.3, 1.5, 0.1),
            (Sx, 0.0, 1.2, 0.3, 1.5, -0.03), (Bob, 0.0, 1.2, 0.3, 1.5, -0.5),
            (Lid, 0.9, 0.5, 0.7, 0.9, 0.95), (MRound, 1.6, 0.3, 0.5, 0.6, 0.8)],
            ..Score::default() },
        (Act::SlowTurn, 0) => { let s = either(r); Score {
            env: vec![(Yaw, 0.0, 1.1, 0.7, 1.2, 0.5 * s), (Gx, 0.0, 1.0, 0.8, 1.2, 0.45 * s)],
            ..Score::default() } },
        (Act::SlowNod, 0) => Score { env: vec![(Pitch, 0.0, 0.5, 0.15, 0.7, 0.6),
            (Bob, 0.0, 0.5, 0.15, 0.7, 1.1), (Lid, 0.1, 0.4, 0.2, 0.6, 0.7)], ..Score::default() },
        // Lively.
        (Act::Bounce, 0) => { let s = either(r); Score { env: [hop(0.0, 1.9), hop(0.42, 1.5),
            vec![(Roll, 0.05, 0.16, 0.08, 0.16, 9.0 * s), (Roll, 0.47, 0.16, 0.08, 0.2, -9.0 * s),
            (MOpen, 0.05, 0.1, 0.5, 0.2, 0.5), (MCurve, 0.0, 0.1, 0.7, 0.2, -0.1)]].concat(),
            ..Score::default() } },
        (Act::Beat, 0) => { let n = count(r, 4.0, 6.0); let b = 0.24; let s = either(r); Score {
            env: times(n, |i| vec![(Roll, i * b, b * 0.8, 0.0, b * 0.8, turns(i, 9.0 * s)),
            (Hx, i * b, b * 0.8, 0.0, b * 0.8, turns(i, 1.1 * s)),
            (Bob, i * b + b * 0.4, b * 0.4, 0.0, b * 0.4, 0.8)]), ..Score::default() } },
        (Act::LookAll, 0) => { let s = either(r); Score { gaze: vec![[0.0, 0.95 * s, -0.2],
            [0.32, -0.95 * s, -0.2], [0.66, 0.2 * s, -0.9], [0.95, 0.0, 0.0]],
            env: vec![(Grow, 0.0, 0.1, 0.8, 0.2, 0.08)], ..Score::default() } },
        (Act::Sing, 0) => { let n = count(r, 5.0, 8.0); let b = 0.22; let s = either(r); Score {
            gaze: (0..n as usize).map(|i| i as f64)
            .map(|i| [i * b, -0.6 + 1.2 * i / (n - 1.0), -0.05])
            .chain([[n * b, 0.0, 0.0]]).collect(),
            env: times(n, |i| vec![(Roll, i * b, b * 0.8, 0.0, b * 0.9, turns(i, 8.0 * s)),
            (MOpen, i * b, 0.06, 0.03, 0.09, r.within([0.7, 1.2])),
            (MWide, i * b, 0.06, 0.03, 0.09, if i % 2.0 != 0.0 { -0.5 } else { -0.2 }),
            (Bob, i * b + b * 0.4, b * 0.35, 0.0, b * 0.4, -0.9)]), ..Score::default() } },
        // Dreamy.
        (Act::Follows, 0) => Score { mirror: true, env: vec![(Gx, 0.0, 1.5, 0.3, 1.5, -0.95),
            (Gy, 0.5, 0.8, 0.0, 1.0, -0.15), (Yaw, 0.2, 1.5, 0.3, 1.5, -0.45),
            (Roll, 0.0, 1.6, 0.3, 1.6, -13.0), (MRound, 0.8, 0.5, 0.8, 0.6, 0.6)],
            ..Score::default() },
        (Act::Floats, 0) => Score { env: vec![(Bob, 0.0, 1.3, 0.3, 1.6, -1.9),
            (Sy, 0.0, 1.3, 0.3, 1.6, 0.04), (Roll, 0.2, 1.2, 0.4, 1.4, 4.0),
            (Lid, 0.6, 0.8, 0.8, 0.9, 0.55)], ..Score::default() },
        (Act::ComesBack, 0) => Score { env: vec![(Gx, 0.0, 0.1, 1.1, 1.2, -0.4),
            (Gy, 0.0, 0.1, 1.1, 1.2, 0.95), (Roll, 0.0, 0.16, 1.0, 1.3, -8.0),
            (Pitch, 0.0, 0.16, 1.0, 1.3, 0.35), (Lid, 0.12, 0.07, 0.02, 0.14, 1.0),
            (Lid, 0.42, 0.07, 0.02, 0.14, 1.0), (Grow, 0.0, 0.1, 0.8, 0.8, 0.08),
            (MRound, 0.0, 0.12, 0.6, 0.5, 0.7)], ..Score::default() },
        (Act::Lost, 0) => Score { env: vec![(Gy, 0.0, 0.7, r.within([1.0, 2.0]), 0.12, -1.5),
            (Gx, 0.0, 0.8, 1.2, 0.12, 0.6), (Pitch, 0.0, 0.8, 1.2, 0.2, -0.75),
            (Roll, 0.0, 0.9, 1.1, 0.2, 9.0), (OpL, 0.1, 0.6, 1.2, 0.15, 0.7),
            (OpR, 0.1, 0.6, 1.2, 0.15, 0.7), (MRound, 0.3, 0.5, 1.0, 0.15, 0.8)],
            ..Score::default() },
        // Shy.
        (Act::PeekUp, 0) => Score { env: vec![(Gy, 0.0, 0.12, 0.75, 0.1, -1.05),
            (Gx, 0.0, 0.12, 0.75, 0.1, 0.5), (Pitch, 0.1, 0.25, 0.45, 0.14, -0.3),
            (OpL, 0.0, 0.1, 0.75, 0.1, 1.0), (OpR, 0.0, 0.1, 0.75, 0.1, 1.0),
            (Bob, 0.98, 0.12, 0.5, 0.5, 1.5), (Sy, 0.98, 0.12, 0.5, 0.5, -0.08),
            (Lid, 0.98, 0.1, 0.35, 0.3, 0.95)], ..Score::default() },
        (Act::PeekUp, 1) => Score { env: vec![(Gy, 0.0, 0.12, 0.28, 0.1, -1.05),
            (Gx, 0.0, 0.12, 0.28, 0.1, 0.5), (Gy, 0.75, 0.12, 0.6, 0.1, -1.05),
            (Gx, 0.75, 0.12, 0.6, 0.1, 0.5), (OpL, 0.0, 0.1, 0.3, 0.1, 1.0),
            (OpR, 0.0, 0.1, 0.3, 0.1, 1.0), (OpL, 0.75, 0.1, 0.6, 0.1, 1.0),
            (OpR, 0.75, 0.1, 0.6, 0.1, 1.0), (Bob, 1.5, 0.12, 0.4, 0.5, 1.4),
            (Sy, 1.5, 0.12, 0.4, 0.5, -0.07)], ..Score::default() },
        (Act::Shrink, 0) => Score { env: vec![(Sy, 0.0, 0.25, 1.0, 0.8, -0.12),
            (Sx, 0.0, 0.25, 1.0, 0.8, -0.05), (Bob, 0.0, 0.25, 1.0, 0.8, 1.1),
            (Lid, 0.0, 0.2, 0.7, 0.5, 0.75), (MWide, 0.0, 0.2, 1.0, 0.5, -0.4)],
            ..Score::default() },
        (Act::Fidget, 0) => Score { env: vec![(Gx, 0.0, 0.09, 0.4, 0.09, 1.0),
            (Gx, 0.7, 0.09, 0.3, 0.09, 1.0), (MDx, 0.0, 0.15, 0.9, 0.3, 0.8)],
            osc: vec![(Hx, 0.1, 0.8, 4.0, 0.8)], ..Score::default() },
        // Proud.
        (Act::ChinUp, 0) => Score { env: vec![(Pitch, 0.0, 0.45, 1.0, 0.6, -0.55),
            (Bob, 0.0, 0.45, 1.0, 0.6, -1.5), (Sy, 0.0, 0.45, 1.0, 0.6, 0.05),
            (Lid, 0.2, 0.35, 0.8, 0.5, 1.0), (MCurve, 0.2, 0.3, 0.8, 0.5, -0.2),
            (MWide, 0.2, 0.3, 0.8, 0.5, 0.25)], ..Score::default() },
        (Act::Profile, 0) => { let s = either(r); Score {
            env: vec![(Yaw, 0.0, 0.6, 1.1, 0.7, 0.95 * s), (Gx, 0.9, 0.12, 0.6, 0.14, -1.1 * s),
            (if s > 0.0 { OpL } else { OpR }, 0.9, 0.14, 0.6, 0.3, 0.9),
            (Bob, 0.0, 0.6, 1.1, 0.7, -0.6)], ..Score::default() } },
        (Act::Swell, 0) => Score { env: vec![(Sx, 0.0, 0.5, 0.6, 0.18, 0.09),
            (Sy, 0.0, 0.5, 0.6, 0.18, 0.08), (Bob, 0.0, 0.5, 0.6, 0.18, -0.6),
            (MWide, 0.1, 0.4, 0.6, 0.2, -0.35)], ..Score::default() },
        (Act::Approves, 0) => Score { env: vec![(Bob, 0.0, 0.2, 0.05, 0.35, 1.5),
            (Pitch, 0.0, 0.2, 0.05, 0.35, 0.55), (Lid, 0.0, 0.2, 0.3, 0.4, 0.9),
            (MCurve, 0.0, 0.2, 0.8, 0.4, -0.25), (Bob, 0.7, 0.2, 0.05, 0.4, 1.0),
            (Pitch, 0.7, 0.2, 0.05, 0.4, 0.4)], ..Score::default() },
        // Grumpy.
        (Act::Puffs, 0) => Score { env: vec![(Sx, 0.0, 0.35, 0.45, 0.1, 0.11),
            (Sy, 0.0, 0.35, 0.45, 0.1, 0.03), (MWide, 0.0, 0.3, 0.5, 0.08, -0.5),
            (MOpen, 0.84, 0.06, 0.16, 0.25, 0.6), (Sy, 0.84, 0.1, 0.3, 0.6, -0.08),
            (Bob, 0.84, 0.1, 0.3, 0.6, 1.2)], ..Score::default() },
        (Act::SideEye, 0) => { let s = either(r); Score {
            env: vec![(Yaw, 0.0, 0.35, 1.7, 0.6, 0.85 * s), (Gx, 0.0, 0.12, 0.6, 0.1, 0.5 * s),
            (Gx, 0.85, 0.12, 0.8, 0.3, -1.05 * s), (Roll, 0.0, 0.35, 1.7, 0.6, 5.0 * s),
            (MDx, 0.85, 0.15, 0.8, 0.3, -0.8 * s)], ..Score::default() } },
        (Act::SaysNo, 0) => { let b = 0.2; Score { env: [times(count(r, 3.0, 4.0),
            |i| vec![(Yaw, i * b, b * 0.7, 0.0, b * 0.8, turns(i, -0.5))]),
            vec![(MOpen, 0.05, 0.07, 0.05, 0.1, 0.45), (MOpen, 0.38, 0.07, 0.05, 0.1, 0.55),
            (Bob, 0.1, 0.2, 0.5, 0.4, 0.8)]].concat(), ..Score::default() } },
        // The sailors. The deck: the head goes from side to side, the eyes stay on the horizon.
        (Act::OnDeck, 0) => { let n = count(r, 2.0, 4.0); let b = r.within([0.95, 1.2]);
            let s = either(r); Score { env: times(n, |i| { let d = turns(i, s); vec![
            (Roll, i * b, b * 0.9, 0.04, b, 8.0 * d), (Hx, i * b, b * 0.9, 0.04, b, 1.1 * d),
            (Gx, i * b, b * 0.9, 0.04, b, -0.3 * d),
            (Bob, i * b + b * 0.5, b * 0.45, 0.0, b * 0.5, 0.7)] }), ..Score::default() } },
        // Far to one side, the eyes narrow, and he stays there.
        (Act::Horizon, 0) => { let s = either(r); let h = r.within([1.6, 2.6]); Score {
            env: vec![(Gx, 0.0, 0.12, h, 0.12, 0.95 * s), (Gy, 0.0, 0.12, h, 0.12, -0.2),
            (Yaw, 0.1, 0.6, h - 0.5, 0.7, 0.55 * s), (Pitch, 0.1, 0.6, h - 0.5, 0.7, -0.3),
            (CutL, 0.35, 0.4, h - 0.7, 0.25, 0.1), (CutR, 0.35, 0.4, h - 0.7, 0.25, 0.1),
            (Squint, 0.35, 0.4, h - 0.7, 0.25, 0.3), (MWide, 0.3, 0.4, h - 0.6, 0.4, 0.18)],
            ..Score::default() } },
        // The cap slides down, a toss of the head, and it sits further back than before.
        (Act::PushCap, 0) => Score { env: vec![(Cap, 0.0, 0.9, 0.15, 0.1, -0.75),
            (Gy, 0.45, 0.12, 0.55, 0.1, -0.9), (Pitch, 0.85, 0.16, 0.0, 0.12, 0.45),
            (Bob, 0.85, 0.16, 0.0, 0.12, 0.9), (Pitch, 1.1, 0.12, 0.1, 0.4, -0.6),
            (Bob, 1.1, 0.12, 0.06, 0.3, -1.6), (Cap, 1.12, 0.14, 1.2, 1.5, 1.0),
            (MCurve, 1.3, 0.2, 0.7, 0.5, -0.16), (MWide, 1.3, 0.2, 0.7, 0.5, 0.2)],
            ..Score::default() },
        // On nothing, in his beard.
        (Act::Chews, 0) => { let n = count(r, 4.0, 7.0); let b = 0.3; Score { env: [times(n,
            |i| vec![(MDx, i * b, b * 0.45, 0.0, b * 0.5, turns(i, -0.7)),
            (MOpen, i * b, b * 0.4, 0.0, b * 0.45, 0.16),
            (Bob, i * b, b * 0.4, 0.0, b * 0.45, 0.25)]),
            vec![(MWide, 0.0, 0.2, n * b - 0.3, 0.3, -0.25)]].concat(), ..Score::default() } },
        // One lid, a corner of the mouth: over in half a second.
        (Act::Winks, 0) => Score { env: vec![(Wink, 0.12, 0.08, 0.16, 0.16, 1.0),
            (Roll, 0.0, 0.22, 0.5, 0.5, 6.0), (MCurve, 0.05, 0.2, 0.6, 0.4, -0.2),
            (MWide, 0.05, 0.2, 0.6, 0.4, 0.3), (Pitch, 0.0, 0.22, 0.4, 0.5, -0.2)],
            ..Score::default() },
        _ => unreachable!("{act:?} has no way {way}"),
    }
}

//! The tempers: at rest and at work each has its own acts, their pace, its posture, and its own way
//! to begin a move and to end it, as the prototype gives them (`docs/research/face-worn.js`). In
//! every other expression, those that speak to the user, a temper changes nothing: the state is
//! read first.

use super::Expression;
use super::acts::{Act, KEYS, Key};
use super::look::Temper;
use super::model::{clamp01, in_out_back, out_back, out_cubic, smooth};

/// How a face lives in an expression.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Habit {
    /// Its pauses are so much longer, its moves so much faster, its blinks so much rarer.
    pub every: f64,
    pub speed: f64,
    pub blink: f64,
    /// How a move begins and how it ends, 0 to 1.
    pub into: fn(f64) -> f64,
    pub out: fn(f64) -> f64,
    /// Its acts, by weight, in place of the expression's; none for those.
    pub acts: &'static [(Act, f64)],
}

/// The habit of a face with no temper, and of every face in the expressions that speak to the user.
pub(crate) const EVEN: Habit = Habit {
    every: 1.0,
    speed: 1.0,
    blink: 1.0,
    into: smooth,
    out: smooth,
    acts: &[],
};

/// The numbers a temper adds to a pose and to a mouth, by their [`Key`].
pub(crate) type Posture = [f64; KEYS];

/// Which posture an expression takes, if any: 0 at rest, 1 at work.
pub(crate) fn place(expression: Expression) -> Option<usize> {
    match expression {
        Expression::Awake => Some(0),
        Expression::Busy => Some(1),
        _ => None,
    }
}

pub(crate) fn habit(temper: Option<Temper>, expression: Expression) -> Habit {
    let (Some(temper), Some(at)) = (temper, place(expression)) else {
        return EVEN;
    };
    type Curve = fn(f64) -> f64;
    type Drawn = &'static [(Act, f64)];
    let habit =
        |every: [f64; 2], speed: f64, blink: f64, into: Curve, out: Curve, acts: [Drawn; 2]| {
            Habit {
                every: every[at],
                speed,
                blink,
                into,
                out,
                acts: acts[at],
            }
        };
    match temper {
        // Closes his eyes for a whole breath. No start, no end.
        Temper::Calm => habit(
            [1.45, 4.0],
            0.95,
            1.6,
            |k| smooth(smooth(k)),
            |k| smooth(smooth(k)),
            [
                &[
                    (Act::LongBlink, 4.0),
                    (Act::DeepIn, 3.0),
                    (Act::SlowTurn, 2.0),
                ],
                &[
                    (Act::ReadSlow, 5.0),
                    (Act::LongBlink, 2.0),
                    (Act::SlowNod, 1.6),
                ],
            ],
        ),
        // Beats time with his head, sings what he reads. Each move goes too far and comes back.
        Temper::Lively => habit(
            [1.25, 2.4],
            1.1,
            1.0,
            |k| out_back(k, 2.0),
            |k| out_back(k, 1.6),
            [
                &[(Act::Beat, 4.0), (Act::Bounce, 3.0), (Act::LookAll, 3.0)],
                &[
                    (Act::Sing, 4.0),
                    (Act::Hurried, 3.0),
                    (Act::Exclaim, 1.6),
                    (Act::Bounce, 1.2),
                ],
            ],
        ),
        // Follows something slowly, then comes back with a start, and leaves again.
        Temper::Dreamy => habit(
            [1.6, 1.5],
            1.0,
            1.6,
            |k| smooth(k).powf(1.5),
            |k| smooth(clamp01(k).powf(1.3)),
            [
                &[
                    (Act::Follows, 4.0),
                    (Act::Floats, 2.4),
                    (Act::ComesBack, 2.4),
                ],
                &[(Act::Murmur, 4.0), (Act::Lost, 3.4)],
            ],
        ),
        // A quick look at you, then small. Comes back in two times.
        Temper::Shy => habit(
            [1.4, 5.0],
            1.0,
            1.1,
            out_cubic,
            |k| match k < 0.5 {
                true => 0.55 * smooth(2.0 * k),
                false => 0.55 + 0.45 * smooth(2.0 * k - 1.0),
            },
            [
                &[(Act::PeekUp, 5.0), (Act::Shrink, 2.0), (Act::Fidget, 2.0)],
                &[(Act::Whisper, 5.0), (Act::PeekUp, 2.4), (Act::Shrink, 1.0)],
            ],
        ),
        // Looks down on you from under his lids. Draws back before each move.
        Temper::Proud => habit(
            [1.15, 3.0],
            1.0,
            1.5,
            |k| in_out_back(k, 1.3),
            smooth,
            [
                &[(Act::ChinUp, 3.0), (Act::Profile, 3.4), (Act::Swell, 2.0)],
                &[(Act::Dictate, 5.0), (Act::Approves, 3.0), (Act::Swell, 0.8)],
            ],
        ),
        // Watches you from the corner of his eye, puffs. Drops at once, drags back.
        Temper::Grumpy => habit(
            [1.15, 3.4],
            1.0,
            1.4,
            out_cubic,
            |k| clamp01(k).powi(2),
            [
                &[(Act::SideEye, 4.0), (Act::Puffs, 3.0), (Act::SaysNo, 1.6)],
                &[(Act::Mumble, 5.0), (Act::SaysNo, 2.0), (Act::Puffs, 1.6)],
            ],
        ),
        // Heavy lids, the mouth down. Sighs more than he looks.
        Temper::Gloomy => habit(
            [1.7, 4.2],
            0.85,
            1.8,
            |k| smooth(k).powf(1.4),
            |k| smooth(smooth(k)),
            [
                &[
                    (Act::DeepIn, 5.0),
                    (Act::LongBlink, 3.0),
                    (Act::SlowTurn, 1.6),
                    (Act::Shrink, 1.2),
                ],
                &[
                    (Act::Mumble, 5.0),
                    (Act::LongBlink, 2.4),
                    (Act::SlowNod, 1.4),
                ],
            ],
        ),
        // The three sailors'.
        Temper::Deckhand => habit(
            [1.05, 2.4],
            1.0,
            1.2,
            smooth,
            |k| out_back(k, 1.2),
            [
                &[(Act::OnDeck, 5.0), (Act::Horizon, 3.0), (Act::PushCap, 3.0)],
                &[
                    (Act::Hurried, 3.0),
                    (Act::Dictate, 2.0),
                    (Act::PushCap, 1.4),
                ],
            ],
        ),
        Temper::SeaDog => habit(
            [1.3, 3.4],
            0.9,
            1.6,
            smooth,
            smooth,
            [
                &[(Act::Horizon, 5.0), (Act::Chews, 3.0), (Act::OnDeck, 3.0)],
                &[(Act::Mumble, 5.0), (Act::Chews, 2.0), (Act::SlowNod, 1.6)],
            ],
        ),
        Temper::Dandy => habit(
            [1.15, 3.0],
            1.0,
            1.4,
            |k| in_out_back(k, 1.0),
            smooth,
            [
                &[
                    (Act::Winks, 3.0),
                    (Act::Profile, 3.0),
                    (Act::OnDeck, 2.4),
                    (Act::Horizon, 2.0),
                ],
                &[(Act::Dictate, 5.0), (Act::Approves, 3.0)],
            ],
        ),
    }
}

/// Its postures, at rest and at work.
pub(crate) fn postures(temper: Option<Temper>) -> [Posture; 2] {
    use Key::*;
    let [rest, work]: [&[(Key, f64)]; 2] = match temper {
        None => [&[], &[]],
        Some(Temper::Calm) => [
            &[(Squint, 0.3), (MWide, 0.22), (MCurve, -0.12)],
            &[(Squint, 0.2)],
        ],
        Some(Temper::Lively) => [
            &[
                (Grow, 0.07),
                (Bob, -0.5),
                (Sy, 0.025),
                (MWide, 0.15),
                (MCurve, -0.16),
                (MOpen, 0.1),
            ],
            &[(Grow, 0.05), (Bob, -0.3)],
        ],
        Some(Temper::Dreamy) => [
            &[
                (Gx, 0.4),
                (Gy, -0.95),
                (Pitch, -0.35),
                (Roll, 7.0),
                (Yaw, 0.12),
                (MWide, -0.3),
                (MOpen, 0.12),
            ],
            &[(Roll, 5.0), (Gx, 0.1)],
        ],
        Some(Temper::Shy) => [
            &[
                (Gx, -0.5),
                (Gy, 0.95),
                (Pitch, 0.7),
                (Bob, 1.1),
                (Roll, -5.0),
                (Sy, -0.035),
                (Sx, -0.02),
                (CutL, 0.36),
                (CutR, 0.36),
                (MWide, -0.38),
            ],
            &[
                (Pitch, 0.35),
                (Bob, 0.8),
                (Roll, -4.0),
                (Sx, -0.02),
                (Sy, -0.03),
                (MWide, -0.4),
            ],
        ],
        Some(Temper::Proud) => [
            &[
                (Pitch, -0.95),
                (Bob, -0.9),
                (Sy, 0.05),
                (Gy, 0.75),
                (CutL, 0.3),
                (CutR, 0.3),
                (MTilt, -0.28),
                (MWide, 0.15),
                (MCurve, -0.08),
            ],
            &[(Pitch, -0.75), (Bob, -0.7), (Sy, 0.04), (MTilt, -0.26)],
        ],
        Some(Temper::Grumpy) => [
            &[
                (CutL, 0.46),
                (CutR, 0.34),
                (Squint, -0.3),
                (Pitch, 0.25),
                (Bob, 0.5),
                (Gx, 0.35),
                (Roll, -2.5),
                (MCurve, 0.42),
                (MWide, 0.2),
                (MDx, 0.3),
            ],
            &[(CutL, 0.2), (CutR, 0.08), (MCurve, 0.3), (MWide, -0.1)],
        ],
        Some(Temper::Gloomy) => [
            &[
                (CutL, 0.4),
                (CutR, 0.4),
                (Pitch, 0.42),
                (Bob, 0.8),
                (Gy, 0.45),
                (Roll, 3.0),
                (Sy, -0.03),
                (MCurve, 0.5),
                (MWide, 0.02),
            ],
            &[
                (CutL, 0.26),
                (CutR, 0.26),
                (Pitch, 0.3),
                (Bob, 0.5),
                (MCurve, 0.36),
            ],
        ],
        Some(Temper::Deckhand) => [
            &[
                (Roll, -1.5),
                (Pitch, -0.25),
                (MTilt, -0.26),
                (MWide, 0.7),
                (MCurve, -0.2),
                (MDx, 0.25),
                (Bob, -0.2),
            ],
            &[(MTilt, -0.14), (Bob, -0.2)],
        ],
        Some(Temper::SeaDog) => [
            &[
                (Pitch, -0.1),
                (Roll, -2.0),
                (Squint, 0.35),
                (MWide, 0.25),
                (MCurve, -0.05),
                (MTilt, 0.1),
            ],
            &[(Squint, 0.1)],
        ],
        Some(Temper::Dandy) => [
            &[
                (Pitch, -0.45),
                (Bob, -0.4),
                (Roll, -3.0),
                (Gx, 0.12),
                (MTilt, -0.3),
                (MWide, 0.5),
                (MCurve, -0.12),
                (MDx, 0.35),
            ],
            &[(Pitch, -0.4), (MTilt, -0.2)],
        ],
    };
    [rest, work].map(|adds| {
        let mut posture = [0.0; KEYS];
        for &(key, value) in adds {
            posture[key as usize] = value;
        }
        posture
    })
}

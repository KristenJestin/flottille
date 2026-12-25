//! A face told for another program (`flottille bot face --sheet`): what it does and when, written
//! once for each expression, out of the acts it lives by. A program that shows it plays pictures and
//! computes nothing, so a pause is a picture that stays: a score is calm, it begins and ends on the
//! resting frame, and what is played twice is the same pictures.

use super::acts::Act;
use super::life::{Drawing, Life, Rgb, Sketch, seed_of};
use super::look::Style;
use super::{Expression, FaceSize, Head};

/// What a face does at once.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Move {
    /// An act, which of its ways (from 0, none for one written on the spot), to its own side or to
    /// the other (-1).
    Act(Act, usize, f64),
    Blink,
    /// Asking's glance, to a point around its resting gaze.
    Look([f64; 2]),
    /// What the expression begins with: asking's alert, done's hop.
    Beat,
}

/// Moves played from rest, back to rest.
struct Cue {
    /// When, in seconds since the score began.
    at: f64,
    /// Each with how many seconds after `at` it begins, in order.
    moves: &'static [(f64, Move)],
    /// A slow one, drawn half as often.
    slow: bool,
}

const fn cue(at: f64, moves: &'static [(f64, Move)]) -> Cue {
    Cue {
        at,
        moves,
        slow: false,
    }
}

const fn slow(at: f64, moves: &'static [(f64, Move)]) -> Cue {
    Cue {
        at,
        moves,
        slow: true,
    }
}

struct Score {
    /// In seconds.
    length: f64,
    /// Whether it starts again, or is played once.
    loops: bool,
    cues: &'static [Cue],
}

/// A frame of a face that moves stays this long, in milliseconds: about 30 a second.
const EACH_MS: u32 = 33;

const BLINK: &[(f64, Move)] = &[(0.0, Move::Blink)];

/// The expressions that have a score.
pub const TOLD: [Expression; 6] = [
    Expression::Unread,
    Expression::Asking,
    Expression::Busy,
    Expression::Awake,
    Expression::Done,
    Expression::Error,
];

/// Taps, looks away and back to you, taps again, sighs.
const UNREAD: Score = Score {
    length: 25.0,
    loops: true,
    cues: &[
        cue(1.6, BLINK),
        cue(3.4, &[(0.0, Move::Act(Act::TapTap, 0, 1.0))]),
        cue(7.0, &[(0.0, Move::Act(Act::YouAwayYou, 0, 1.0))]),
        cue(11.4, BLINK),
        cue(14.0, &[(0.0, Move::Act(Act::TapTap, 0, 1.0))]),
        cue(17.0, BLINK),
        slow(19.4, &[(0.0, Move::Act(Act::BigSigh, 0, 1.0))]),
    ],
};

/// Glances aside while it waits, then comes back to you with a blink and asks again: it sits up,
/// its mouth pops.
const ASKING: Score = Score {
    length: 7.2,
    loops: true,
    cues: &[cue(
        2.2,
        &[
            (0.0, Move::Look([0.42, -0.24])),
            (1.6, Move::Look([0.0, 0.0])),
            (1.6, Move::Blink),
            (1.6, Move::Beat),
        ],
    )],
};

/// Says a line to itself, blinks, looks up for the next word.
const BUSY: Score = Score {
    length: 14.0,
    loops: true,
    cues: &[
        cue(0.8, &[(0.0, Move::Act(Act::List, 0, 1.0))]),
        cue(5.6, BLINK),
        cue(8.6, &[(0.0, Move::Act(Act::Hm2, 0, 1.0))]),
    ],
};

/// A look aside, a breath, a slow blink.
const AWAKE: Score = Score {
    length: 24.0,
    loops: true,
    cues: &[
        cue(2.0, BLINK),
        cue(5.0, &[(0.0, Move::Act(Act::Aside, 0, 1.0))]),
        cue(9.6, BLINK),
        slow(12.6, &[(0.0, Move::Act(Act::Breath, 0, 1.0))]),
        cue(17.4, &[(0.0, Move::Act(Act::SlowBlink, 0, 1.0))]),
        cue(21.4, BLINK),
    ],
};

/// Hops, then nods, once.
const DONE: Score = Score {
    length: 7.2,
    loops: false,
    cues: &[
        cue(0.3, &[(0.0, Move::Beat)]),
        cue(3.0, &[(0.0, Move::Act(Act::Nod, 0, 1.0))]),
    ],
};

/// Sighs, looks down, trembles a little.
const ERROR: Score = Score {
    length: 17.0,
    loops: true,
    cues: &[
        slow(1.4, &[(0.0, Move::Act(Act::Sigh, 0, 1.0))]),
        cue(5.0, BLINK),
        cue(7.0, &[(0.0, Move::Act(Act::LookDown, 0, 1.0))]),
        cue(11.4, BLINK),
        cue(13.6, &[(0.0, Move::Act(Act::Tremble, 0, 1.0))]),
    ],
};

fn score(expression: Expression) -> Option<Score> {
    match expression {
        Expression::Unread => Some(UNREAD),
        Expression::Asking => Some(ASKING),
        Expression::Busy => Some(BUSY),
        Expression::Awake => Some(AWAKE),
        Expression::Done => Some(DONE),
        Expression::Error => Some(ERROR),
        _ => None,
    }
}

/// A face told: its frames, none twice, the first the resting one, and what to play.
pub struct Told {
    pub frames: Vec<Drawing>,
    /// Which frame, and how many milliseconds it stays. It begins and ends on the resting one.
    pub play: Vec<(usize, u32)>,
    /// Whether it starts again at its end, or is played once.
    pub loops: bool,
}

/// Adds to `play` that `image` stays `ms` more.
pub fn stays(play: &mut Vec<(usize, u32)>, image: usize, ms: u32) {
    match play.last_mut() {
        Some((last, stays)) if *last == image => *stays += ms,
        _ => play.push((image, ms)),
    }
}

/// The face of `head` in `rgb`, with a mouth or not and in `style`, telling `expression`, tuned for
/// `size`; none for an expression that has no score ([`TOLD`]). The same is told the same.
pub fn told(
    head: Head,
    rgb: Rgb,
    mouth: bool,
    style: Style,
    expression: Expression,
    size: FaceSize,
) -> Option<Told> {
    let score = score(expression)?;
    let (life, frames, play) = sketched(&score, head, rgb, mouth, style, expression, size);
    // A picture cuts at its edge: a face whose hat is tall hops as high as its picture lets it.
    let rest = life.build(&frames[0]).over_the_top();
    let hops = |k: f64| -> Vec<Drawing> {
        let lower = frames.iter().map(|frame| frame.lower(&frames[0], k));
        lower.map(|frame| life.build(&frame)).collect()
    };
    let fits = |frames: &Vec<Drawing>| {
        let mut over = frames.iter().map(Drawing::over_the_top);
        over.all(|over| over <= rest + 0.1)
    };
    let mut lower = (0..10).map(|tenths| hops(1.0 - f64::from(tenths) / 10.0));
    let drawn = lower.find(fits).unwrap_or_else(|| hops(0.0));
    Some(Told {
        frames: drawn,
        play,
        loops: score.loops,
    })
}

/// What `score` plays, before its frames are built, which costs.
fn sketched(
    score: &Score,
    head: Head,
    rgb: Rgb,
    mouth: bool,
    style: Style,
    expression: Expression,
    size: FaceSize,
) -> (Life, Vec<Sketch>, Vec<(usize, u32)>) {
    let mut life = Life::new(seed_of("told"), expression, head, rgb, size);
    life.set_mouth(mouth, 0.0, true);
    life.set_style(style, 0.0, true);
    life.quieten();
    let rest = life.sketch(0.0, true);
    // The same frame, but for the last bit of some numbers, as one that lives gives it.
    let quiet = life.sketch(0.0, false);

    let mut frames = vec![rest];
    let mut play = Vec::new();
    let mut now = 0;
    for cue in score.cues {
        let at = (cue.at * 1000.0) as u32;
        // One that is late (what is on the head trails the one before) waits for its end.
        stays(&mut play, 0, at.saturating_sub(now));
        now = now.max(at);
        // Each from its own start, so that what is played twice is the same frames.
        for (sketch, ms) in played(&life, &quiet, cue) {
            let known = match sketch == quiet {
                true => Some(0),
                false => frames.iter().position(|frame| *frame == sketch),
            };
            let image = known.unwrap_or_else(|| {
                frames.push(sketch);
                frames.len() - 1
            });
            stays(&mut play, image, ms);
            now += ms;
        }
    }
    stays(
        &mut play,
        0,
        ((score.length * 1000.0) as u32).saturating_sub(now),
    );
    (life, frames, play)
}

/// What `cue` draws of a face at rest in `life`, until it is at rest again.
fn played(life: &Life, quiet: &Sketch, cue: &Cue) -> Vec<(Sketch, u32)> {
    let mut life = life.clone();
    let ms = if cue.slow { 2 * EACH_MS } else { EACH_MS };
    let mut moves = cue.moves.iter().peekable();
    let (mut out, mut ends) = (Vec::new(), 0.0_f64);
    for k in 0.. {
        let t = f64::from(k * ms) / 1000.0;
        while let Some((_, given)) = moves.next_if(|(after, _)| t >= *after) {
            ends = ends.max(t + life.give(*given, t));
        }
        let sketch = life.sketch(t, false);
        if moves.peek().is_none() && t >= ends && sketch == *quiet {
            break;
        }
        // The first is still the resting one: it is not waited for.
        if k > 0 {
            out.push((sketch, ms));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::look::{Eyes, Mark, Sailor, Temper, Top};
    use super::*;

    const TEAL: Rgb = [57.0, 197.0, 187.0];

    type Sketched = (Vec<Sketch>, Vec<(usize, u32)>);

    fn at(expression: Expression, head: Head, style: Style) -> Sketched {
        let score = score(expression).unwrap();
        let size = FaceSize::Large;
        let (_, frames, play) = sketched(&score, head, TEAL, true, style, expression, size);
        (frames, play)
    }

    /// Looks that differ in what changes a sheet's times: what is on the head trails it, a temper
    /// begins and ends a move its own way.
    fn looks() -> Vec<(Head, Style)> {
        let mut looks = vec![(Head::Dome, Style::default())];
        for (i, &top) in Top::ALL.iter().enumerate() {
            for &temper in Temper::ALL {
                let style = Style {
                    top,
                    eyes: Eyes::ALL[i % Eyes::ALL.len()],
                    mark: Mark::ALL[i % Mark::ALL.len()],
                    temper: Some(temper),
                };
                looks.push((Head::ALL[i % Head::ALL.len()], style));
            }
        }
        looks.extend(Sailor::ALL.map(|sailor| (sailor.look().head, sailor.look().style)));
        looks
    }

    /// Its length, and how much of it is still (a frame that stays a quarter of a second), in
    /// milliseconds.
    fn times(play: &[(usize, u32)]) -> (u32, u32) {
        let each = play.iter().map(|(_, ms)| *ms);
        (each.clone().sum(), each.filter(|ms| *ms >= 250).sum())
    }

    #[test]
    fn a_sheet_s_score_begins_and_ends_on_the_resting_frame() {
        for expression in TOLD {
            for (head, style) in looks().into_iter().step_by(5) {
                let (frames, play) = at(expression, head, style);
                let mut life = Life::new(7, expression, head, TEAL, FaceSize::Large);
                life.set_mouth(true, 0.0, true);
                life.set_style(style, 0.0, true);
                assert!(
                    frames[0] == life.sketch(0.0, true),
                    "{expression:?} {style:?}"
                );
                let (first, last) = (play[0], play[play.len() - 1]);
                assert_eq!((first.0, last.0), (0, 0), "{expression:?} {style:?}");
                assert!(first.1 >= 250 && last.1 >= 250, "{expression:?} {style:?}");
            }
        }
    }

    #[test]
    fn a_face_of_a_sheet_is_still_two_thirds_of_the_time() {
        for expression in TOLD {
            let (mut most, mut least) = (0, 1.0_f64);
            for (head, style) in looks() {
                let (frames, play) = at(expression, head, style);
                let (all, still) = times(&play);
                let share = f64::from(still) / f64::from(all);
                (most, least) = (most.max(frames.len()), least.min(share));
                let each = play.iter().all(|(_, ms)| *ms >= EACH_MS);
                assert!(each, "30 frames a second: {expression:?} {style:?}");
            }
            println!("{expression:?}: {most} frames at most, still {least:.3} at least");
            assert!(least >= 2.0 / 3.0, "{expression:?}: still {least}");
            assert!(most <= 150, "{expression:?}: {most} frames");
        }
    }

    #[test]
    fn each_score_is_as_long_as_it_says_whatever_is_worn() {
        assert!((20.0..=30.0).contains(&UNREAD.length));
        assert!((4.0..=8.0).contains(&ASKING.length));
        for expression in TOLD {
            let says = (score(expression).unwrap().length * 1000.0) as u32;
            for (head, style) in looks().into_iter().step_by(5) {
                let (all, _) = times(&at(expression, head, style).1);
                assert_eq!(all, says, "{expression:?} {style:?}");
            }
        }
    }

    #[test]
    fn what_a_score_plays_twice_is_the_same_frames() {
        for expression in TOLD {
            let (frames, play) = at(expression, Head::Cloud, Style::default());
            for (i, frame) in frames.iter().enumerate() {
                assert!(!frames[..i].contains(frame), "{expression:?}: frame {i}");
                assert!(play.iter().any(|(image, _)| *image == i));
            }
            assert!(play.windows(2).all(|two| two[0].0 != two[1].0));
        }
        // Its three blinks are one.
        let (_, play) = at(Expression::Unread, Head::Cloud, Style::default());
        let blink = play[1].0;
        assert_eq!(play.iter().filter(|(i, _)| *i == blink).count(), 3);
    }

    #[test]
    fn a_tall_hat_is_never_cut_by_the_top_of_its_picture() {
        for expression in [Expression::Unread, Expression::Asking, Expression::Done] {
            for (i, &top) in Top::ALL.iter().enumerate() {
                let style = Style {
                    top,
                    ..Style::default()
                };
                let head = Head::ALL[i % Head::ALL.len()];
                let told = told(head, TEAL, true, style, expression, FaceSize::Large).unwrap();
                let over = told.frames.iter().map(Drawing::over_the_top);
                let over = over.fold(0.0, f64::max);
                let rest = told.frames[0].over_the_top();
                assert!(over <= rest + 0.1, "{expression:?} {top:?}: {over}, {rest}");
            }
        }
        // It still hops: a plain face as high as it always did.
        let hop = |top| {
            let style = Style {
                top,
                ..Style::default()
            };
            let done = Expression::Done;
            let told = told(Head::Dome, TEAL, true, style, done, FaceSize::Large).unwrap();
            let up = told.frames.iter().map(|frame| -frame.moved().0[1]);
            up.fold(0.0, f64::max)
        };
        assert!(hop(Top::None) > 3.0, "{}", hop(Top::None));
        assert!(hop(Top::Cook) > 0.5, "{}", hop(Top::Cook));
    }

    #[test]
    fn an_expression_that_has_no_score_is_told_nothing() {
        for expression in Expression::ALL {
            let (style, size) = (Style::default(), FaceSize::Small);
            let told = told(Head::Egg, TEAL, false, style, expression, size);
            assert_eq!(told.is_some(), TOLD.contains(&expression), "{expression:?}");
            let loops = told.is_some_and(|told| told.loops);
            let once = expression == Expression::Done;
            assert_eq!(loops, TOLD.contains(&expression) && !once, "{expression:?}");
        }
    }
}

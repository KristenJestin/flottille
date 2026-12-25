//! A face told for another program (`flottille bot face --sheet`): what it does, written once for
//! each expression, out of the acts it lives by. It is a few short scenes, each from the resting
//! frame back to it, so that any may follow any other, and how a program draws them by chance: it
//! plays pictures and computes nothing of a face. What is played twice is the same pictures.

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
    /// When, in seconds since the scene began.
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

/// A short thing it does, from rest back to rest.
struct Acted {
    /// What a person reads of it.
    name: &'static str,
    /// How many chances it has to be the next one.
    weight: u32,
    cues: &'static [Cue],
}

const fn acted(name: &'static str, weight: u32, cues: &'static [Cue]) -> Acted {
    Acted { name, weight, cues }
}

struct Score {
    /// The bounds of the pause between two scenes, in milliseconds.
    pause: [u32; 2],
    /// Whether it goes on, or plays its first scene once and stays at rest.
    loops: bool,
    /// The first is what the expression comes with.
    scenes: &'static [Acted],
}

/// A frame of a face that moves stays this long, in milliseconds: at the fastest of [`TEMPO`],
/// 30 a second.
const EACH_MS: u32 = 37;

/// The bounds of what the times of a scene are multiplied by, drawn each time it is played.
pub const TEMPO: [f64; 2] = [0.9, 1.15];

const BLINK: &[(f64, Move)] = &[(0.0, Move::Blink)];
const BLINKS: &[Cue] = &[cue(0.0, BLINK)];
const BLINKS_TWICE: &[Cue] = &[cue(0.0, BLINK), cue(0.4, BLINK)];

/// The expressions that have a score.
pub const TOLD: [Expression; 6] = [
    Expression::Unread,
    Expression::Asking,
    Expression::Busy,
    Expression::Awake,
    Expression::Done,
    Expression::Error,
];

const TAPS: &[(f64, Move)] = &[(0.0, Move::Act(Act::TapTap, 0, 1.0))];
const LOOKS_AWAY: &[(f64, Move)] = &[(0.0, Move::Act(Act::YouAwayYou, 0, 1.0))];

const UNREAD: Score = Score {
    pause: [1800, 6500],
    loops: true,
    scenes: &[
        acted("taps", 3, &[cue(0.0, TAPS)]),
        acted(
            "rocks and taps",
            2,
            &[cue(0.0, &[(0.0, Move::Act(Act::TapTap, 2, 1.0))])],
        ),
        acted("looks away", 2, &[cue(0.0, LOOKS_AWAY)]),
        acted(
            "looks away, then taps",
            1,
            &[cue(0.0, LOOKS_AWAY), cue(2.6, TAPS)],
        ),
        acted(
            "sighs",
            1,
            &[slow(0.0, &[(0.0, Move::Act(Act::BigSigh, 0, 1.0))])],
        ),
        acted("blinks", 3, BLINKS),
        acted("blinks twice", 1, BLINKS_TWICE),
    ],
};

/// Sits up, its mouth pops.
const ASKS: &[(f64, Move)] = &[(0.0, Move::Beat)];
const LOOKS_ASIDE: &[(f64, Move)] = &[
    (0.0, Move::Look([0.42, -0.24])),
    (1.6, Move::Look([0.0, 0.0])),
    (1.6, Move::Blink),
];

const ASKING: Score = Score {
    pause: [1800, 5200],
    loops: true,
    scenes: &[
        acted("asks", 3, &[cue(0.0, ASKS)]),
        acted("looks aside", 2, &[cue(0.0, LOOKS_ASIDE)]),
        acted(
            "looks aside, then asks",
            1,
            &[cue(0.0, LOOKS_ASIDE), cue(2.9, ASKS)],
        ),
        acted("blinks", 2, BLINKS),
        acted("blinks twice", 1, BLINKS_TWICE),
    ],
};

const SAYS_A_WORD: &[(f64, Move)] = &[(0.0, Move::Act(Act::Exclaim, 0, 1.0))];
const LOOKS_UP: &[(f64, Move)] = &[(0.0, Move::Act(Act::Hm2, 0, 1.0))];

const BUSY: Score = Score {
    pause: [2200, 7000],
    loops: true,
    scenes: &[
        acted("says a word", 3, &[cue(0.0, SAYS_A_WORD)]),
        acted(
            "says two",
            2,
            &[cue(0.0, SAYS_A_WORD), cue(1.9, SAYS_A_WORD)],
        ),
        acted("looks up", 2, &[cue(0.0, LOOKS_UP)]),
        acted(
            "looks up, then says a word",
            1,
            &[cue(0.0, LOOKS_UP), cue(2.3, SAYS_A_WORD)],
        ),
        acted(
            "says no to itself",
            1,
            &[cue(0.0, &[(0.0, Move::Act(Act::Nono, 0, 1.0))])],
        ),
        acted("blinks", 2, BLINKS),
        acted("blinks twice", 1, BLINKS_TWICE),
    ],
};

const ASIDE: &[(f64, Move)] = &[(0.0, Move::Act(Act::Aside, 0, 1.0))];

const AWAKE: Score = Score {
    pause: [2500, 8000],
    loops: true,
    scenes: &[
        acted("blinks", 4, BLINKS),
        acted("blinks twice", 1, BLINKS_TWICE),
        acted("looks aside", 3, &[cue(0.0, ASIDE)]),
        acted(
            "looks aside, then blinks",
            1,
            &[cue(0.0, ASIDE), cue(2.8, BLINK)],
        ),
        acted(
            "breathes",
            3,
            &[slow(0.0, &[(0.0, Move::Act(Act::Breath, 0, 1.0))])],
        ),
        acted(
            "hums",
            2,
            &[cue(0.0, &[(0.0, Move::Act(Act::Hum, 2, 1.0))])],
        ),
    ],
};

const DONE: Score = Score {
    pause: [0, 0],
    loops: false,
    scenes: &[acted(
        "hops, then nods",
        1,
        &[
            cue(0.0, &[(0.0, Move::Beat)]),
            cue(2.4, &[(0.0, Move::Act(Act::Nod, 0, 1.0))]),
        ],
    )],
};

const ERROR: Score = Score {
    pause: [2500, 8000],
    loops: true,
    scenes: &[
        acted(
            "sighs",
            2,
            &[slow(0.0, &[(0.0, Move::Act(Act::Sigh, 0, 1.0))])],
        ),
        acted(
            "sighs, turned aside",
            1,
            &[slow(0.0, &[(0.0, Move::Act(Act::Sigh, 1, 1.0))])],
        ),
        acted(
            "looks down",
            2,
            &[cue(0.0, &[(0.0, Move::Act(Act::LookDown, 0, 1.0))])],
        ),
        acted(
            "trembles",
            2,
            &[cue(0.0, &[(0.0, Move::Act(Act::Tremble, 0, 1.0))])],
        ),
        acted("blinks", 3, BLINKS),
        acted("blinks twice", 1, BLINKS_TWICE),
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

/// A face told: its frames, none twice, the first the resting one, and how to play them.
pub struct Told {
    pub frames: Vec<Drawing>,
    /// The bounds of the pause between two scenes, in milliseconds.
    pub pause: [u32; 2],
    /// Whether it goes on, or plays its first scene once and stays at rest.
    pub loops: bool,
    /// The first is what the expression comes with.
    pub scenes: Vec<Scene>,
}

/// One of the things a face does, from the resting frame back to it.
#[derive(Clone, Debug, PartialEq)]
pub struct Scene {
    pub name: &'static str,
    /// How many chances it has to be the next one.
    pub weight: u32,
    /// Which frame, and how many milliseconds it stays.
    pub play: Vec<(usize, u32)>,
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
    let (life, frames, scenes) = sketched(&score, head, rgb, mouth, style, expression, size);
    // A picture cuts at its edges: a face hops as high, sinks as low and sways as far as its
    // picture lets it.
    let room = room(&life.build(&frames[0]));
    let mut far = [1.0, 1.0];
    let drawn = loop {
        let nearer = frames.iter().map(|frame| frame.nearer(&frames[0], far));
        let drawn: Vec<Drawing> = nearer.map(|frame| life.build(&frame)).collect();
        let cut = |edges: [usize; 2]| {
            let mut past = drawn.iter().map(Drawing::past);
            past.any(|past| edges.iter().any(|&edge| past[edge] > room[edge]))
        };
        let [up, aside] = [cut([0, 1]), cut([2, 3])];
        // Lower does not do: it is what sways that is cut above, and the other way round.
        let less = [
            up || (aside && far[1] <= 0.0),
            aside || (up && far[0] <= 0.0),
        ];
        if !(up || aside) || far == [0.0; 2] {
            break drawn;
        }
        for (far, less) in far.iter_mut().zip(less) {
            if less {
                *far = (*far - 0.1_f64).max(0.0);
            }
        }
    };
    Some(Told {
        frames: drawn,
        pause: score.pause,
        loops: score.loops,
        scenes,
    })
}

/// How far past each edge of its picture a face may go ([`Drawing::past`]) that rests as `rest`:
/// it keeps a quarter of a unit from it, half a pixel at 76 px, or what it keeps at rest.
fn room(rest: &Drawing) -> [f64; 4] {
    rest.past().map(|past| past.max(-0.25))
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
) -> (Life, Vec<Sketch>, Vec<Scene>) {
    let mut life = Life::new(seed_of("told"), expression, head, rgb, size);
    life.set_mouth(mouth, 0.0, true);
    life.set_style(style, 0.0, true);
    life.quieten();
    let rest = life.sketch(0.0, true);
    // The same frame, but for the last bit of some numbers, as one that lives gives it.
    let quiet = life.sketch(0.0, false);

    let mut frames = vec![rest];
    let scenes = score.scenes.iter().map(|acted| {
        let mut play = Vec::new();
        let mut now = 0;
        for cue in acted.cues {
            // One that is late (what is on the head trails the one before) waits for its end. Each
            // begins with the resting frame.
            let at = ((cue.at * 1000.0) as u32).max(now + EACH_MS);
            stays(&mut play, 0, at - now);
            now = at;
            // Each from its own start, so that what is played twice is the same frames.
            for (sketch, ms) in played(&life, &quiet, cue, EACH_MS) {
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
        // It ends on it too: what is shown last is what stays through the pause.
        stays(&mut play, 0, EACH_MS);
        Scene {
            name: acted.name,
            weight: acted.weight,
            play,
        }
    });
    let scenes = scenes.collect();
    (life, frames, scenes)
}

/// What `cue` draws of a face at rest in `life` until it is at rest again, and for how long each
/// stays: `each` milliseconds, twice that for a slow one and, once its moves are over, for what is
/// on the head to settle.
fn played(life: &Life, quiet: &Sketch, cue: &Cue, each: u32) -> Vec<(Sketch, u32)> {
    let mut life = life.clone();
    let mut moves = cue.moves.iter().peekable();
    let (mut out, mut ends) = (Vec::new(), 0.0_f64);
    let mut now = 0;
    loop {
        let t = f64::from(now) / 1000.0;
        while let Some((_, given)) = moves.next_if(|(after, _)| t >= *after) {
            ends = ends.max(t + life.give(*given, t));
        }
        let sketch = life.sketch(t, false);
        let over = moves.peek().is_none() && t >= ends;
        if over && sketch == *quiet {
            return out;
        }
        let ms = if cue.slow || over { 2 * each } else { each };
        // The first is still the resting one: it is not waited for.
        if now > 0 {
            out.push((sketch, ms));
        }
        now += if now > 0 { ms } else { each };
    }
}

#[cfg(test)]
mod tests {
    use super::super::look::{Eyes, Mark, Sailor, Temper, Top};
    use super::super::model::Rng;
    use super::*;

    const TEAL: Rgb = [57.0, 197.0, 187.0];

    type Sketched = (Vec<Sketch>, Vec<Scene>);

    const SIZES: [FaceSize; 6] = [
        FaceSize::Mini,
        FaceSize::Tiny,
        FaceSize::Small,
        FaceSize::Row,
        FaceSize::Medium,
        FaceSize::Large,
    ];

    fn at(expression: Expression, head: Head, style: Style) -> Sketched {
        sized(expression, head, style, FaceSize::Large, true)
    }

    fn sized(
        expression: Expression,
        head: Head,
        style: Style,
        size: FaceSize,
        mouth: bool,
    ) -> Sketched {
        let score = score(expression).unwrap();
        let (_, frames, scenes) = sketched(&score, head, TEAL, mouth, style, expression, size);
        (frames, scenes)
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

    /// What a program shows of `scenes` for ten minutes, by chance, as `docs/reference/face.md`
    /// says to: which frame, and how many milliseconds it stays.
    fn shown(scenes: &[Scene], pause: [u32; 2], r: &mut Rng) -> Vec<(usize, f64)> {
        let (mut out, mut now, mut next) = (Vec::new(), 0.0, 0);
        while now < 600_000.0 {
            let tempo = r.within(TEMPO);
            let play = &scenes[next].play;
            out.extend(
                play.iter()
                    .map(|&(image, ms)| (image, f64::from(ms) * tempo)),
            );
            out.last_mut().unwrap().1 += r.within(pause.map(f64::from));
            now = out.iter().map(|(_, ms)| ms).sum();
            let last = next;
            let others = || (0..scenes.len()).filter(|i| *i != last);
            let mut pick = r.next() * others().map(|i| f64::from(scenes[i].weight)).sum::<f64>();
            next = others()
                .find(|&i| {
                    pick -= f64::from(scenes[i].weight);
                    pick < 0.0
                })
                .unwrap_or(0);
        }
        out
    }

    #[test]
    fn a_scene_begins_and_ends_on_the_resting_picture() {
        for expression in TOLD {
            for (head, style) in looks().into_iter().step_by(5) {
                let (frames, scenes) = at(expression, head, style);
                let mut life = Life::new(7, expression, head, TEAL, FaceSize::Large);
                life.set_mouth(true, 0.0, true);
                life.set_style(style, 0.0, true);
                assert!(
                    frames[0] == life.sketch(0.0, true),
                    "{expression:?} {style:?}"
                );
                for Scene { name, play, .. } in &scenes {
                    let ends = [play[0].0, play[play.len() - 1].0];
                    assert_eq!(ends, [0, 0], "{expression:?} {name} {style:?}");
                    let length: u32 = play.iter().map(|(_, ms)| ms).sum();
                    assert!(length <= 5_000, "{expression:?} {name}: {length} ms");
                }
            }
        }
    }

    #[test]
    fn a_long_play_is_still_two_thirds_of_the_time() {
        // At the fastest it is played, 30 pictures a second.
        assert!(f64::from(EACH_MS) * TEMPO[0] >= 33.0);
        for expression in TOLD {
            let (mut most, mut least) = (0, 1.0_f64);
            let Score { pause, loops, .. } = score(expression).unwrap();
            for (i, size) in SIZES.into_iter().enumerate() {
                for mouth in [true, false] {
                    // Every look at the largest size, some at each of the others.
                    let all = size == FaceSize::Large && mouth;
                    let looks = looks().into_iter().skip(if all { 0 } else { i });
                    for (head, style) in looks.step_by(if all { 1 } else { 5 }) {
                        let (frames, scenes) = sized(expression, head, style, size, mouth);
                        most = most.max(frames.len());
                        let mut each = scenes.iter().flat_map(|scene| &scene.play);
                        assert!(each.all(|(_, ms)| *ms >= EACH_MS), "{expression:?}");
                        if !loops {
                            continue;
                        }
                        let shown = shown(&scenes, pause, &mut Rng::new(seed_of("a long play")));
                        // Still: a picture that stays a quarter of a second.
                        let time = |least: f64| -> f64 {
                            let stays = shown.iter().map(|(_, ms)| *ms);
                            stays.filter(|ms| *ms >= least).sum()
                        };
                        least = least.min(time(250.0) / time(0.0));
                    }
                }
            }
            println!("{expression:?}: {most} frames at most, still {least:.3} at least");
            assert!(least >= 2.0 / 3.0, "{expression:?}: still {least}");
            assert!(most <= 150, "{expression:?}: {most} frames");
        }
    }

    #[test]
    fn done_is_played_once() {
        for expression in TOLD {
            let score = score(expression).unwrap();
            assert_eq!(
                score.loops,
                expression != Expression::Done,
                "{expression:?}"
            );
            // Of one scene there would be no other to follow it.
            assert_eq!(score.loops, score.scenes.len() > 2, "{expression:?}");
        }
    }

    /// Each scene leaves the resting picture and comes back to it as its moves take it, so that any
    /// other may follow. It is played here a picture every 2 ms: what moves goes then a small part of its way at a time, however
    /// fast it is, and what jumps still goes all of it.
    #[test]
    fn any_scene_follows_any_other_without_a_jump() {
        const EACH: u32 = 2;
        // The shares of its whole way the fastest may go at once: a pose (a hat falls behind it in
        // steps of a spring), a lid, a mouth.
        const FAST: [f64; 4] = [0.2, 0.2, 0.2, 0.45];
        // What moves less than this in all is not seen to jump.
        const SEEN: [f64; 4] = [0.05, 0.05, 0.05, 1.5];
        let mut worst = [0.0_f64; 4];
        for (head, style) in looks().into_iter().step_by(23) {
            for expression in TOLD {
                let size = FaceSize::Large;
                let mut life = Life::new(seed_of("told"), expression, head, TEAL, size);
                life.set_mouth(true, 0.0, true);
                life.set_style(style, 0.0, true);
                life.quieten();
                life.sketch(0.0, true);
                let quiet = life.sketch(0.0, false);
                let scenes = score(expression).unwrap().scenes;
                for cue in scenes.iter().flat_map(|scene| scene.cues) {
                    let mut path = vec![quiet];
                    let cue = Cue {
                        slow: false,
                        ..*cue
                    };
                    path.extend(
                        played(&life, &quiet, &cue, EACH)
                            .iter()
                            .map(|(sketch, _)| *sketch),
                    );
                    path.push(quiet);
                    let path: Vec<_> = path.iter().map(Sketch::numbers).collect();
                    for group in 0..4 {
                        for i in 0..path[0][group].len() {
                            let along = || path.iter().map(|numbers| numbers[group][i]);
                            let (lo, hi) = along()
                                .fold((f64::MAX, f64::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
                            let way = (hi - lo).max(SEEN[group]);
                            let steps = along().zip(along().skip(1));
                            let step = steps.fold(0.0, |most: f64, (a, b)| most.max((b - a).abs()));
                            worst[group] = worst[group].max(step / way);
                            assert!(
                                step <= FAST[group] * way,
                                "{expression:?} {:?}, {style:?}: number {i} of group {group} goes \
                                 {step} of {way} at once",
                                cue.moves
                            );
                        }
                    }
                }
            }
        }
        println!("still: the largest steps, as shares of their way: {worst:.3?}");
    }

    #[test]
    fn what_is_played_twice_is_the_same_frames() {
        for expression in TOLD {
            let (frames, scenes) = at(expression, Head::Cloud, Style::default());
            let mut names = Vec::new();
            for (i, frame) in frames.iter().enumerate() {
                assert!(!frames[..i].contains(frame), "{expression:?}: frame {i}");
                let mut plays = scenes.iter().flat_map(|scene| &scene.play);
                assert!(
                    plays.any(|(image, _)| *image == i),
                    "{expression:?}: frame {i}"
                );
            }
            for Scene { name, weight, play } in &scenes {
                assert!(play.windows(2).all(|two| two[0].0 != two[1].0), "{name}");
                assert!(*weight > 0 && !names.contains(name), "{name}");
                names.push(*name);
            }
        }
        // Two blinks are the one of the other scene, twice.
        let (_, scenes) = at(Expression::Unread, Head::Cloud, Style::default());
        let play = |name| &scenes.iter().find(|scene| scene.name == name).unwrap().play;
        let shut = play("blinks")[1].0;
        let twice = play("blinks twice").iter();
        assert_eq!(twice.filter(|(image, _)| *image == shut).count(), 2);
    }

    #[test]
    fn no_edge_of_its_picture_cuts_a_face() {
        let mut worst = f64::NEG_INFINITY;
        for expression in TOLD {
            // Each thing worn, each with another head and another temper from one to the next.
            for (head, style) in looks().into_iter().step_by(5) {
                let told = told(head, TEAL, true, style, expression, FaceSize::Large).unwrap();
                let room = room(&told.frames[0]);
                for frame in &told.frames {
                    let past = frame.past();
                    for edge in 0..4 {
                        worst = worst.max(past[edge] - room[edge]);
                        assert!(
                            past[edge] <= room[edge] + 0.02,
                            "{expression:?} {head:?} {style:?}: {past:?}, room {room:?}"
                        );
                    }
                }
            }
        }
        println!("still: {worst:.3} past its room at the most");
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
        }
    }
}

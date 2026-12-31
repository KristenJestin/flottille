//! A face told for another program (`flottille bot face --sheet`): what it does, written once for
//! each expression, out of the acts it lives by. It is a few short scenes, each from the resting
//! frame back to it, so that any may follow any other, and how a program draws them by chance: it
//! plays pictures and computes nothing of a face. What is played twice is the same pictures.

use super::acts::Act;
use super::life::{Drawing, Life, Rgb, Sketch, seed_of};
use super::look::{Style, Temper};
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
    /// How often it is drawn, the slower the less: a picture stays so many times [`EACH_MS`].
    every: u32,
    /// From when to when it is quick all the same, in seconds of its own: drawn as often as can be.
    quick: [f64; 2],
}

const fn cue(at: f64, moves: &'static [(f64, Move)]) -> Cue {
    Cue {
        at,
        moves,
        every: 1,
        quick: [0.0; 2],
    }
}

/// A short thing it does, from rest back to rest.
struct Acted {
    /// What a person reads of it.
    name: &'static str,
    /// How many chances it has to be the next one; none, and it is only what the expression comes
    /// with.
    weight: u32,
    cues: &'static [Cue],
}

/// A scene of one act, by one of its ways; one that is slow is drawn every so many times.
macro_rules! act {
    ($name:literal, $weight:literal, $act:ident) => {
        act!($name, $weight, $act.0, every 1)
    };
    ($name:literal, $weight:literal, $act:ident, every $every:literal) => {
        act!($name, $weight, $act.0, every $every)
    };
    ($name:literal, $weight:literal, $act:ident . $way:literal, every $every:literal) => {
        Acted {
            name: $name,
            weight: $weight,
            cues: &[Cue {
                at: 0.0,
                moves: &[(0.0, Move::Act(Act::$act, $way, 1.0))],
                every: $every,
                quick: [0.0; 2],
            }],
        }
    };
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

const TAPS: &[(f64, Move)] = &[(0.0, Move::Act(Act::TapTap, 0, 1.0))];
const LOOKS_AWAY: &[(f64, Move)] = &[(0.0, Move::Act(Act::YouAwayYou, 0, 1.0))];

const UNREAD: Score = Score {
    pause: [1800, 6500],
    loops: true,
    scenes: &[
        acted("taps", 3, &[cue(0.0, TAPS)]),
        acted("looks away", 2, &[cue(0.0, LOOKS_AWAY)]),
        acted(
            "looks away, then taps",
            1,
            &[cue(0.0, LOOKS_AWAY), cue(2.6, TAPS)],
        ),
        act!("hops", 2, HopHop),
        act!("leans towards you", 2, LeanGrow),
        act!("sways", 2, Sway, every 2),
        act!("sighs", 1, BigSigh, every 3),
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
const LOOKS_THE_OTHER_WAY: &[(f64, Move)] = &[
    (0.0, Move::Look([-0.4, 0.16])),
    (1.9, Move::Look([0.0, 0.0])),
];

const ASKING: Score = Score {
    pause: [1800, 5200],
    loops: true,
    scenes: &[
        acted("asks", 3, &[cue(0.0, ASKS)]),
        acted("looks aside", 2, &[cue(0.0, LOOKS_ASIDE)]),
        acted("looks the other way", 2, &[cue(0.0, LOOKS_THE_OTHER_WAY)]),
        acted(
            "looks aside, then asks",
            1,
            &[cue(0.0, LOOKS_ASIDE), cue(2.9, ASKS)],
        ),
        acted("blinks", 2, BLINKS),
        acted("blinks twice", 1, BLINKS_TWICE),
    ],
};

const LINE: &[(f64, Move)] = &[(0.0, Move::Act(Act::Phrase, 0, 1.0))];
const LOOKS_UP: &[(f64, Move)] = &[(0.0, Move::Act(Act::Hm2, 0, 1.0))];

/// At work, of a face nobody gave a temper.
const BUSY: Score = at_work(&[
    acted("says a line", 4, &[cue(0.0, LINE)]),
    acted("looks up", 2, &[cue(0.0, LOOKS_UP)]),
    acted(
        "looks up, then says a line",
        1,
        &[cue(0.0, LOOKS_UP), cue(2.3, LINE)],
    ),
    act!("says no to itself", 1, Nono),
    act!("finds it", 1, Aha.1, every 1),
    acted("blinks", 3, BLINKS),
    acted("blinks twice", 1, BLINKS_TWICE),
]);

/// At rest, of a face nobody gave a temper.
const AWAKE: Score = at_rest(
    [2500, 8000],
    &[
        acted("blinks", 4, BLINKS),
        acted("blinks twice", 1, BLINKS_TWICE),
        act!("looks aside", 4, Aside, every 2),
        act!("breathes", 3, Breath, every 2),
        act!("hums", 3, Hum.2, every 1),
        act!("blinks slowly", 2, SlowBlink),
        act!("looks up", 2, LookUp, every 2),
        act!("yawns", 1, Yawn, every 2),
        act!("sneezes", 1, Sneeze, every 2),
    ],
);

const fn at_rest(pause: [u32; 2], scenes: &'static [Acted]) -> Score {
    Score {
        pause,
        loops: true,
        scenes,
    }
}

const fn at_work(scenes: &'static [Acted]) -> Score {
    Score {
        pause: [2600, 8000],
        loops: true,
        scenes,
    }
}

/// At rest, each temper does its own acts, at its own pace, as in the window (`temper.rs`).
fn rests(temper: Temper) -> Score {
    match temper {
        Temper::Calm => {
            const OWN: Score = at_rest(
                [3600, 11_600],
                &[
                    acted("blinks", 3, BLINKS),
                    act!("closes its eyes for a while", 2, LongBlink, every 2),
                    act!("closes its eyes for long", 2, LongBlink.1, every 2),
                    act!("breathes in", 3, DeepIn, every 2),
                    act!("turns slowly", 2, SlowTurn, every 2),
                ],
            );
            OWN
        }
        Temper::Lively => {
            const OWN: Score = at_rest(
                [3100, 10_000],
                &[
                    acted("blinks", 3, BLINKS),
                    act!("beats time", 4, Beat),
                    act!("bounces", 3, Bounce),
                    act!("looks everywhere", 3, LookAll),
                ],
            );
            OWN
        }
        Temper::Dreamy => {
            const OWN: Score = at_rest(
                [4000, 12_800],
                &[
                    acted("blinks", 3, BLINKS),
                    act!("follows something", 4, Follows, every 2),
                    act!("floats", 2, Floats, every 2),
                    act!("comes back", 2, ComesBack),
                ],
            );
            OWN
        }
        Temper::Shy => {
            const OWN: Score = at_rest(
                [3500, 11_200],
                &[
                    acted("blinks", 3, BLINKS),
                    act!("peeks at you", 3, PeekUp),
                    act!("peeks at you twice", 2, PeekUp.1, every 1),
                    act!("shrinks", 2, Shrink, every 2),
                    act!("fidgets", 2, Fidget),
                ],
            );
            OWN
        }
        Temper::Proud => {
            const OWN: Score = at_rest(
                [2900, 9200],
                &[
                    acted("blinks", 3, BLINKS),
                    act!("lifts its chin", 3, ChinUp, every 2),
                    act!("shows its profile", 3, Profile, every 2),
                    act!("swells", 2, Swell, every 2),
                ],
            );
            OWN
        }
        Temper::Grumpy => {
            const OWN: Score = at_rest(
                [2900, 9200],
                &[
                    acted("blinks", 3, BLINKS),
                    act!("eyes you sideways", 4, SideEye, every 2),
                    act!("puffs", 3, Puffs),
                    act!("says no", 2, SaysNo),
                ],
            );
            OWN
        }
        Temper::Gloomy => {
            const OWN: Score = at_rest(
                [4300, 13_600],
                &[
                    acted("blinks", 3, BLINKS),
                    act!("breathes in", 5, DeepIn, every 2),
                    act!("closes its eyes for a while", 2, LongBlink, every 2),
                    act!("closes its eyes for long", 1, LongBlink.1, every 2),
                    act!("turns slowly", 2, SlowTurn, every 2),
                    act!("shrinks", 1, Shrink, every 2),
                ],
            );
            OWN
        }
        Temper::Deckhand => {
            const OWN: Score = at_rest(
                [2600, 8400],
                &[
                    acted("blinks", 3, BLINKS),
                    act!("rolls as on a deck", 5, OnDeck, every 2),
                    act!("looks at the horizon", 3, Horizon, every 2),
                    act!("pushes its cap", 3, PushCap),
                ],
            );
            OWN
        }
        Temper::SeaDog => {
            const OWN: Score = at_rest(
                [3200, 10_400],
                &[
                    acted("blinks", 3, BLINKS),
                    act!("looks at the horizon", 5, Horizon, every 2),
                    act!("chews", 3, Chews),
                    act!("rolls as on a deck", 3, OnDeck, every 2),
                ],
            );
            OWN
        }
        Temper::Dandy => {
            const OWN: Score = at_rest(
                [2900, 9200],
                &[
                    acted("blinks", 3, BLINKS),
                    act!("winks", 3, Winks),
                    act!("shows its profile", 3, Profile, every 2),
                    act!("rolls as on a deck", 2, OnDeck, every 2),
                    act!("looks at the horizon", 2, Horizon, every 2),
                ],
            );
            OWN
        }
    }
}

/// At work, each temper talks to itself its own way.
fn works(temper: Temper) -> Score {
    match temper {
        Temper::Calm => {
            const OWN: Score = at_work(&[
                act!("reads slowly", 5, ReadSlow),
                act!("closes its eyes for a while", 2, LongBlink, every 2),
                act!("nods slowly", 2, SlowNod, every 2),
                acted("blinks", 3, BLINKS),
            ]);
            OWN
        }
        Temper::Lively => {
            const OWN: Score = at_work(&[
                act!("sings what it reads", 4, Sing),
                act!("hurries through a line", 3, Hurried),
                act!("says a word", 2, Exclaim),
                act!("bounces", 1, Bounce),
                acted("blinks", 3, BLINKS),
            ]);
            OWN
        }
        Temper::Dreamy => {
            const OWN: Score = at_work(&[
                act!("murmurs", 4, Murmur),
                act!("is lost up there", 3, Lost),
                acted("blinks", 2, BLINKS),
            ]);
            OWN
        }
        Temper::Shy => {
            const OWN: Score = at_work(&[
                act!("whispers", 5, Whisper),
                act!("peeks at you", 1, PeekUp),
                act!("peeks at you twice", 1, PeekUp.1, every 1),
                act!("shrinks", 1, Shrink, every 2),
                acted("blinks", 3, BLINKS),
            ]);
            OWN
        }
        Temper::Proud => {
            const OWN: Score = at_work(&[
                act!("dictates", 5, Dictate),
                act!("approves", 3, Approves),
                act!("swells", 1, Swell),
                acted("blinks", 3, BLINKS),
            ]);
            OWN
        }
        Temper::Grumpy => {
            const OWN: Score = at_work(&[
                act!("mumbles", 5, Mumble),
                act!("says no", 2, SaysNo),
                act!("puffs", 2, Puffs),
                acted("blinks", 3, BLINKS),
            ]);
            OWN
        }
        Temper::Gloomy => {
            const OWN: Score = at_work(&[
                act!("mumbles", 5, Mumble),
                act!("closes its eyes for a while", 2, LongBlink, every 2),
                act!("nods slowly", 1, SlowNod, every 2),
                acted("blinks", 3, BLINKS),
            ]);
            OWN
        }
        Temper::Deckhand => {
            const OWN: Score = at_work(&[
                act!("hurries through a line", 3, Hurried),
                act!("dictates", 2, Dictate),
                act!("pushes its cap", 1, PushCap),
                acted("blinks", 3, BLINKS),
            ]);
            OWN
        }
        Temper::SeaDog => {
            const OWN: Score = at_work(&[
                act!("mumbles", 5, Mumble),
                act!("chews", 2, Chews),
                act!("nods slowly", 2, SlowNod, every 2),
                acted("blinks", 3, BLINKS),
            ]);
            OWN
        }
        Temper::Dandy => {
            const OWN: Score = at_work(&[
                act!("dictates", 5, Dictate),
                act!("approves", 3, Approves),
                acted("blinks", 3, BLINKS),
            ]);
            OWN
        }
    }
}

const DONE: Score = Score {
    pause: [0, 0],
    loops: false,
    scenes: &[acted(
        "hops for joy",
        1,
        &[cue(
            0.0,
            &[(0.0, Move::Beat), (0.97, Move::Act(Act::Joy, 0, 1.0))],
        )],
    )],
};

const ERROR: Score = Score {
    pause: [2500, 8000],
    loops: true,
    scenes: &[
        acted(
            "oh no",
            0,
            &[cue(
                0.0,
                &[(0.0, Move::Beat), (0.25, Move::Act(Act::Ohno, 0, 1.0))],
            )],
        ),
        act!("sighs", 2, Sigh, every 2),
        act!("sighs, turned aside", 1, Sigh.1, every 2),
        act!("looks down", 2, LookDown),
        act!("trembles", 2, Tremble),
        acted("blinks", 3, BLINKS),
        acted("blinks twice", 1, BLINKS_TWICE),
    ],
};

/// As in the window, at its pace: drawn seven times a second, for a face that is on the screen all
/// day beside others, but for the start of a snore, which is rare.
const ASLEEP: Score = Score {
    pause: [6000, 12_000],
    loops: true,
    scenes: &[
        act!("breathes", 3, SleepBreath, every 4),
        act!("breathes lightly", 3, SleepBreath.1, every 4),
        act!("breathes deeply", 3, DeepBreath, every 4),
        act!("turns over", 2, Shift, every 4),
        acted(
            "snores",
            1,
            &[Cue {
                at: 0.0,
                moves: &[(0.0, Move::Act(Act::Snort, 0, 1.0))],
                every: 4,
                quick: [1.1, 1.75],
            }],
        ),
    ],
};

const WAITING: Score = Score {
    pause: [2500, 7500],
    loops: true,
    scenes: &[
        act!("watches something go by", 5, GoesBy, every 2),
        act!("follows it overhead", 2, PassesOver, every 2),
        act!("sees something zip by", 2, Zips, every 2),
        act!("nods along", 2, FollowsNod, every 2),
        act!("glances at you", 2, GlanceBack),
        act!("yawns", 1, Yawn, every 2),
        acted("blinks", 4, BLINKS),
        acted("blinks twice", 1, BLINKS_TWICE),
    ],
};

const BLOCKED: Score = Score {
    pause: [2500, 8000],
    loops: true,
    scenes: &[
        acted("fumes", 0, &[cue(0.0, &[(0.0, Move::Beat)])]),
        act!("huffs", 3, Huff),
        act!("puffs its cheeks", 2, Huff.1, every 1),
        act!("sulks", 3, Sulk),
        act!("sighs", 2, Sigh, every 2),
        act!("taps", 1, TapTap),
        acted("blinks", 3, BLINKS),
        acted("blinks twice", 1, BLINKS_TWICE),
    ],
};

const HOPS_ITS_EYES: &[(f64, Move)] = &[(0.0, Move::Act(Act::Wave, 0, 1.0))];

const LOADING: Score = Score {
    pause: [1500, 4200],
    loops: true,
    scenes: &[
        acted("hops its eyes", 3, &[cue(0.0, HOPS_ITS_EYES)]),
        act!("hops them back", 3, WaveBack),
        acted(
            "hops them twice",
            1,
            &[cue(0.0, HOPS_ITS_EYES), cue(1.2, HOPS_ITS_EYES)],
        ),
        act!("swaps them", 2, Swap),
        act!("juggles with them", 2, Juggle),
        act!("yawns", 1, Yawn, every 2),
    ],
};

/// Quite still, in the window too: one picture, and a scene that shows it.
const OFFLINE: Score = Score {
    pause: [0, 0],
    loops: false,
    scenes: &[acted("stays still", 1, &[])],
};

/// Of every expression and every temper: one that comes has a score, or this does not compile.
fn score(expression: Expression, temper: Option<Temper>) -> Score {
    match (expression, temper) {
        (Expression::Awake, Some(temper)) => rests(temper),
        (Expression::Busy, Some(temper)) => works(temper),
        (Expression::Awake, None) => AWAKE,
        (Expression::Busy, None) => BUSY,
        (Expression::Unread, _) => UNREAD,
        (Expression::Asking, _) => ASKING,
        (Expression::Done, _) => DONE,
        (Expression::Error, _) => ERROR,
        (Expression::Asleep, _) => ASLEEP,
        (Expression::Waiting, _) => WAITING,
        (Expression::Blocked, _) => BLOCKED,
        (Expression::Loading, _) => LOADING,
        (Expression::Offline, _) => OFFLINE,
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
    /// How many chances it has to be the next one; none, and it is only what the expression comes
    /// with.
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
/// `size`. The same is told the same.
pub fn told(
    head: Head,
    rgb: Rgb,
    mouth: bool,
    style: Style,
    expression: Expression,
    size: FaceSize,
) -> Told {
    let score = score(expression, style.temper);
    let (life, frames, moved, scenes) = sketched(&score, head, rgb, mouth, style, expression, size);
    // A picture cuts at its edges: a face hops as high, sinks as low and sways as far as its
    // picture lets it, each of its moves on its own.
    let rest = life.build(&frames[0]);
    let room = room(&rest);
    let mut drawn = vec![rest];
    for frames_of in moved.windows(2) {
        let its = &frames[frames_of[0]..frames_of[1]];
        drawn.extend(within(&life, &frames[0], its, room));
    }
    Told {
        frames: drawn,
        pause: score.pause,
        loops: score.loops,
        scenes,
    }
}

/// The drawings of `frames`, what one cue plays, as far from `rest` as `room` lets them all.
fn within(life: &Life, rest: &Sketch, frames: &[Sketch], room: [f64; 4]) -> Vec<Drawing> {
    let mut far = [1.0, 1.0];
    loop {
        let nearer = frames.iter().map(|frame| frame.nearer(rest, far));
        let drawn: Vec<Drawing> = nearer.map(|frame| life.build(&frame)).collect();
        let cut = |edges: [usize; 2]| {
            let mut past = drawn.iter().map(Drawing::past);
            past.any(|past| edges.iter().any(|&edge| past[edge] > room[edge] + NEAR))
        };
        let [up, aside] = [cut([0, 1]), cut([2, 3])];
        if !(up || aside) || far == [0.0; 2] {
            return drawn;
        }
        // Lower does not do: it is what sways that is cut above, and the other way round.
        let less = [
            up || (aside && far[1] <= 0.0),
            aside || (up && far[0] <= 0.0),
        ];
        for (far, less) in far.iter_mut().zip(less) {
            if less {
                *far = (*far - 0.1_f64).max(0.0);
            }
        }
    }
}

/// How much nearer than its [`room`] a move may still come, in units: a fifth of a pixel at 76 px.
const NEAR: f64 = 0.1;

/// How far past each edge of its picture a face may go ([`Drawing::past`]) that rests as `rest`:
/// it keeps a quarter of a unit from it, half a pixel at 76 px, or what it keeps at rest.
fn room(rest: &Drawing) -> [f64; 4] {
    rest.past().map(|past| past.max(-0.25))
}

/// What `score` plays, before its frames are built, which costs: its frames, where those of each
/// cue begin after the resting one (and where the last end), and its scenes.
fn sketched(
    score: &Score,
    head: Head,
    rgb: Rgb,
    mouth: bool,
    style: Style,
    expression: Expression,
    size: FaceSize,
) -> (Life, Vec<Sketch>, Vec<usize>, Vec<Scene>) {
    let mut life = Life::of(seed_of("told"), expression, (head, rgb), mouth, style, size);
    life.quieten();
    let rest = life.sketch(0.0, true);
    // The same frame, but for the last bit of some numbers, as one that lives gives it.
    let quiet = life.sketch(0.0, false);

    let mut frames = vec![rest];
    let mut moved = vec![1];
    let scenes = score.scenes.iter().map(|acted| {
        let mut play = Vec::new();
        let mut now = 0;
        for cue in acted.cues {
            // One that is late (what is on the head trails the one before) waits for its end. Each
            // begins with the resting frame.
            let at = ((cue.at * 1000.0) as u32).max(now + cue.every * EACH_MS);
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
            moved.push(frames.len());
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
    (life, frames, moved, scenes)
}

/// What `cue` draws of a face at rest in `life` until it is at rest again, and for how long each
/// stays: `each` milliseconds, more for a slow one, and twice that at least once its moves are over,
/// for what is on the head to settle.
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
        let quick = (cue.quick[0]..cue.quick[1]).contains(&t);
        let every = if quick { 1 } else { cue.every };
        let ms = each * if over { every.max(2) } else { every };
        // The first is the resting one, which is there already.
        if now > 0 {
            out.push((sketch, ms));
        }
        now += ms;
    }
}

#[cfg(test)]
mod tests {
    use super::super::look::{Sailor, Temper, Top};
    use super::super::model::{Rng, expression_def};
    use super::super::pieces::NEW_PIECES;
    use super::super::temper::habit;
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
        let score = score(expression, style.temper);
        let (_, frames, _, scenes) = sketched(&score, head, TEAL, mouth, style, expression, size);
        (frames, scenes)
    }

    fn tempers() -> impl Iterator<Item = Option<Temper>> {
        let sailors = Sailor::ALL.map(|sailor| sailor.look().style.temper);
        let all = Temper::ALL.iter().copied().chain([Temper::Gloomy]);
        all.map(Some).chain(sailors).chain([None])
    }

    /// Looks that differ in what changes a sheet's times: what is on the head trails it, a temper
    /// begins and ends a move its own way.
    fn looks() -> Vec<(Head, Style)> {
        let mut looks = vec![(Head::Dome, Style::default())];
        let pieces = |family: &str| NEW_PIECES.iter().find(|(key, _)| *key == family).unwrap().1;
        for (i, top) in pieces("top").iter().enumerate() {
            for temper in pieces("temper") {
                let mut style = Style::default();
                // The others in turn, each family at its own pace.
                for (nth, (family, names)) in NEW_PIECES.iter().enumerate() {
                    style.wear(family, names[(i + i / names.len() * nth) % names.len()]);
                }
                style.wear("top", top);
                style.wear("temper", temper);
                looks.push((Head::REDRAWN[i % Head::REDRAWN.len()], style));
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
        for expression in Expression::ALL {
            for (head, style) in looks().into_iter().step_by(5) {
                let (frames, scenes) = at(expression, head, style);
                let size = FaceSize::Large;
                let mut life = Life::of(7, expression, (head, TEAL), true, style, size);
                assert!(
                    frames[0] == life.sketch(0.0, true),
                    "{expression:?} {style:?}"
                );
                for Scene { name, play, .. } in &scenes {
                    let ends = [play[0].0, play[play.len() - 1].0];
                    assert_eq!(ends, [0, 0], "{expression:?} {name} {style:?}");
                    let length: u32 = play.iter().map(|(_, ms)| ms).sum();
                    assert!(length <= 7_000, "{expression:?} {name}: {length} ms");
                }
            }
        }
    }

    #[test]
    fn a_long_play_is_still_two_thirds_of_the_time() {
        // At the fastest it is played, 30 pictures a second.
        assert!(f64::from(EACH_MS) * TEMPO[0] >= 33.0);
        for expression in Expression::ALL {
            let (mut most, mut least, mut drawn) = (0, 1.0_f64, 0.0_f64);
            for (i, size) in SIZES.into_iter().enumerate() {
                for mouth in [true, false] {
                    // Every look at the largest size, some at each of the others.
                    let all = size == FaceSize::Large && mouth;
                    let looks = looks().into_iter().skip(if all { 0 } else { i });
                    for (head, style) in looks.step_by(if all { 1 } else { 5 }) {
                        let Score { pause, loops, .. } = score(expression, style.temper);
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
                        drawn = drawn.max(shown.len() as f64 / time(0.0) * 1000.0);
                    }
                }
            }
            println!(
                "{expression:?}: {most} frames at most, still {least:.3} at least, {drawn:.2} \
                 pictures a second at most"
            );
            assert!(least >= 2.0 / 3.0, "{expression:?}: still {least}");
            assert!(most <= 220, "{expression:?}: {most} frames");
        }
    }

    #[test]
    fn done_is_played_once() {
        for expression in Expression::ALL {
            for temper in tempers() {
                let score = score(expression, temper);
                let once = matches!(expression, Expression::Done | Expression::Offline);
                assert_eq!(score.loops, !once, "{expression:?}");
                // Of one scene there would be no other to follow it, nor of one that is only first.
                let drawn = score.scenes.iter().filter(|scene| scene.weight > 0).count();
                assert_eq!(score.loops, drawn > 2, "{expression:?}");
                assert!(score.scenes[1..].iter().all(|scene| scene.weight > 0));
            }
        }
    }

    /// What the window plays of an expression and no sheet does (`docs/reference/face.md` says why).
    const LEFT_OUT: [(Expression, &[Act]); 2] = [
        (Expression::Unread, &[Act::Swing, Act::HuffWell, Act::Peek]),
        (
            Expression::Busy,
            &[
                Act::Rush,
                Act::Grumble,
                Act::List,
                Act::Exclaim,
                Act::Sneeze,
            ],
        ),
    ];

    #[test]
    fn a_sheet_has_every_act_of_the_window_but_those_said_left_out() {
        for expression in Expression::ALL {
            for temper in tempers() {
                let life = expression_def(expression).life;
                let mut acts: Vec<Act> = match habit(temper, expression).acts {
                    [] => life
                        .iter()
                        .flat_map(|life| life.acts)
                        .map(|act| act.0)
                        .collect(),
                    own => own.iter().map(|act| act.0).collect(),
                };
                acts.extend(life.and_then(|life| life.start));
                if expression == Expression::Unread {
                    use Act::*;
                    // Drawn by its crescendo (`Acts::impatient`).
                    acts.extend([Sway, Swing, TapTap, HuffWell, LeanGrow, HopHop, YouAwayYou]);
                    acts.extend([Peek, BigSigh]);
                }
                let scenes = score(expression, temper).scenes;
                let moves = scenes
                    .iter()
                    .flat_map(|scene| scene.cues)
                    .flat_map(|cue| cue.moves);
                let played: Vec<Act> = moves
                    .filter_map(|(_, given)| match given {
                        Move::Act(act, _, _) => Some(*act),
                        _ => None,
                    })
                    .collect();
                let missing = acts.into_iter().filter(|act| !played.contains(act));
                let missing: Vec<Act> = missing.collect();
                let said = LEFT_OUT.iter().find(|(of, _)| *of == expression);
                // A temper at work has all of its own.
                let said = said.filter(|_| expression != Expression::Busy || temper.is_none());
                let mut said = said.map_or(Vec::new(), |(_, acts)| acts.to_vec());
                // What follows done's joy is never seen: it plays for three seconds and a half.
                if expression == Expression::Done {
                    said = vec![Act::Nod, Act::SlowBlink, Act::Hum];
                }
                let same = missing.len() == said.len() && missing.iter().all(|a| said.contains(a));
                assert!(same, "{expression:?} {temper:?}: {missing:?} are missing");
            }
        }
    }

    /// Each scene leaves the resting picture and comes back to it as its moves take it, so that any
    /// other may follow. It is played here a picture every 2 ms: what moves goes then a small part
    /// of its way at a time, however fast it is, and what jumps still goes all of it.
    #[test]
    fn any_scene_follows_any_other_without_a_jump() {
        const EACH: u32 = 2;
        // The shares of its whole way the fastest may go at once: a pose (a hat falls behind it in
        // steps of a spring), a lid, a mouth, whose clench trembles at 9 Hz.
        const FAST: [f64; 4] = [0.2, 0.2, 0.25, 0.45];
        // What moves less than this in all is not seen to jump.
        const SEEN: [f64; 4] = [0.05, 0.05, 0.05, 1.5];
        let mut worst = [0.0_f64; 4];
        for (head, style) in looks().into_iter().step_by(23) {
            for expression in Expression::ALL {
                let size = FaceSize::Large;
                let seed = seed_of("told");
                let mut life = Life::of(seed, expression, (head, TEAL), true, style, size);
                life.quieten();
                life.sketch(0.0, true);
                let quiet = life.sketch(0.0, false);
                let scenes = score(expression, style.temper).scenes;
                for cue in scenes.iter().flat_map(|scene| scene.cues) {
                    let mut path = vec![quiet];
                    let cue = Cue { every: 1, ..*cue };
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
        for expression in Expression::ALL {
            let (frames, scenes) = at(expression, Head::Egg, Style::default());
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
                assert!(*weight > 0 || names.is_empty(), "{name}");
                assert!(!names.contains(name), "{name}");
                names.push(*name);
            }
        }
        // Two blinks are the one of the other scene, twice.
        let (_, scenes) = at(Expression::Unread, Head::Egg, Style::default());
        let play = |name| &scenes.iter().find(|scene| scene.name == name).unwrap().play;
        let shut = play("blinks")[1].0;
        let twice = play("blinks twice").iter();
        assert_eq!(twice.filter(|(image, _)| *image == shut).count(), 2);
    }

    #[test]
    fn no_edge_of_its_picture_cuts_a_face() {
        let mut worst = f64::NEG_INFINITY;
        for expression in Expression::ALL {
            // Each thing worn, each with another head and another temper from one to the next. The
            // deckhand's pompom passes its room by a fifth of a unit at rest, as it always did.
            let looks = looks().into_iter().step_by(5);
            for (head, style) in looks.filter(|(head, _)| *head != Head::Deckhand) {
                let told = told(head, TEAL, true, style, expression, FaceSize::Large);
                let room = room(&told.frames[0]);
                for frame in &told.frames {
                    let past = frame.past();
                    for edge in 0..4 {
                        worst = worst.max(past[edge] - room[edge]);
                        assert!(
                            past[edge] <= room[edge] + NEAR,
                            "{expression:?} {head:?} {style:?}: {past:?}, room {room:?}"
                        );
                    }
                }
            }
        }
        println!("still: {worst:.3} past its room at the most");
        // It still hops, as high as a composed face does.
        let hop = |top| {
            let style = Style {
                top,
                ..Style::default()
            };
            let done = Expression::Done;
            let told = told(Head::Dome, TEAL, true, style, done, FaceSize::Large);
            let up = told.frames.iter().map(|frame| -frame.moved().0[1]);
            up.fold(0.0, f64::max)
        };
        assert!(hop(Top::None) > 1.1, "{}", hop(Top::None));
        assert!(hop(Top::Cook) > 0.5, "{}", hop(Top::Cook));
    }

    #[test]
    fn every_expression_of_the_window_has_its_sheet() {
        for expression in Expression::ALL {
            let (style, size) = (Style::default(), FaceSize::Small);
            let told = told(Head::Egg, TEAL, false, style, expression, size);
            // As the window has it: one that lives there moves, one that is still is one picture,
            // shown by its scene as any other.
            let def = expression_def(expression);
            let lives = def.life.is_some() || def.blink.is_some();
            assert_eq!(told.frames.len() > 1, lives, "{expression:?}");
            assert!(!told.scenes[0].play.is_empty(), "{expression:?}");
        }
    }

    #[test]
    fn a_sleeping_face_is_drawn_ten_times_a_second_at_most() {
        let (mut most, mut least) = (0.0_f64, 1.0_f64);
        for (head, style) in looks() {
            let (_, scenes) = at(Expression::Asleep, head, style);
            let pause = score(Expression::Asleep, None).pause;
            let shown = shown(&scenes, pause, &mut Rng::new(seed_of("a long play")));
            // What is drawn: the same picture twice in a row is drawn once.
            let mut drawn: Vec<(usize, f64)> = Vec::new();
            for (image, ms) in shown {
                match drawn.last_mut() {
                    Some((last, stays)) if *last == image => *stays += ms,
                    _ => drawn.push((image, ms)),
                }
            }
            let all: f64 = drawn.iter().map(|(_, ms)| ms).sum();
            // But for its snore, which starts.
            let snore = scenes.iter().find(|scene| scene.name == "snores").unwrap();
            let quick = |image| snore.play.iter().any(|(of, _)| image == *of && image != 0);
            let slow = drawn
                .iter()
                .all(|(image, ms)| *ms >= 100.0 || quick(*image));
            assert!(slow, "{style:?}");
            let still = drawn.iter().map(|(_, ms)| *ms).filter(|ms| *ms >= 250.0);
            least = least.min(still.sum::<f64>() / all);
            most = most.max(drawn.len() as f64 / all * 1000.0);
        }
        println!("still: asleep {least:.3} at least, {most:.2} pictures a second at most");
        assert!(least >= 2.0 / 3.0, "still {least}");
        assert!(most <= 3.0, "{most} pictures a second");
    }
}

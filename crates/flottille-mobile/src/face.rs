//! The bots' faces (`docs/bots.md`, "Its face"): the phone keeps no model of its own, it fills the
//! outlines `flottille-face` gives, as the window does.
//!
//! What crosses is one call a tick, [`FaceLife::tick`], and its answer one block of bytes: UniFFI
//! would box each number of a list. A tick on which the face did not move answers its first 20 bytes
//! alone. All of it little-endian:
//!
//! - `u32` the number of the drawing, `u32` its flags ([`MOVING`]…), `f64` when its next event is
//!   due (infinite when it has none), `f32` how much of the whole is seen, once drawn;
//! - when [`DRAWN`]: `f32` the side of the square it is drawn in, `u32` how many fills, back to
//!   front, and for each: `u32` its colour (`0xaarrggbb`), `u32` how many outlines, filled even-odd,
//!   and for each: `u32` how many points, then `f32` x and y of each, from the square's corner.

use std::sync::{Arc, Mutex};

use flottille_face::{
    Drawing, Expression, FaceSize, Head, Life, Look, PALETTE, Rgb, Sketch, Style, VIEW, free_shade,
    seed_of,
};

/// Something moves: it is to be drawn at the next tick.
const MOVING: u32 = 1;
/// What moves is a change, which ends.
const CHANGING: u32 = 2;
/// What moves is slow, and drawn at every other tick (`Life::at_ease`).
const AT_EASE: u32 = 4;
/// The drawing follows: it is not the one the caller has.
const DRAWN: u32 = 8;

/// How long after it was due a face is asked for again to have been out of sight, as the window's.
const AWAY: f64 = 1.0;

/// A face as a bot's look names it, each part empty when the look does not say it. A name of a later
/// version draws nothing in its place.
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct FaceLook {
    pub head: String,
    /// A name of the palette, or any `#rrggbb`.
    pub colour: String,
    pub mouth: bool,
    pub eyes: String,
    pub top: String,
    pub mark: String,
    pub temper: String,
}

impl FaceLook {
    /// The `face` of a bot's look as its machine says it, none for another look.
    pub(crate) fn said(face: &serde_json::Value) -> Option<Self> {
        let text = |key: &str| face[key].as_str().unwrap_or_default().to_owned();
        face.is_object().then(|| Self {
            head: text("head"),
            colour: text("colour"),
            mouth: face["mouth"] == true,
            eyes: text("eyes"),
            top: text("top"),
            mark: text("mark"),
            temper: text("temper"),
        })
    }

    fn head(&self) -> Head {
        let named = Head::ALL.into_iter().find(|head| head.name() == self.head);
        named.unwrap_or(Head::Squircle)
    }

    /// The face as the model draws it.
    pub(crate) fn drawn(&self) -> Look {
        let [r, g, b] = shade(&self.colour).map(|v| v.round() as u32);
        Look {
            head: self.head(),
            colour: r << 16 | g << 8 | b,
            mouth: self.mouth,
            style: self.style(),
        }
    }

    /// What it has beside its head, its colour and its mouth, by its key in a look.
    pub(crate) fn worn(&self) -> [(&'static str, &str); 4] {
        [
            ("eyes", &self.eyes),
            ("top", &self.top),
            ("mark", &self.mark),
            ("temper", &self.temper),
        ]
    }

    fn style(&self) -> Style {
        let [eyes, top, mark, temper] =
            [&self.eyes, &self.top, &self.mark, &self.temper].map(|name| Some(name.as_str()));
        Style::named(eyes, top, mark, temper)
    }
}

/// The shade a face is drawn in for a colour of a look: a name of the palette in its own, any
/// `#rrggbb` in the one [`free_shade`] gives it, grey for another word.
fn shade(colour: &str) -> Rgb {
    let rgb = |v: u32| [v >> 16 & 0xff, v >> 8 & 0xff, v & 0xff].map(f64::from);
    let hex = colour
        .strip_prefix('#')
        .filter(|hex| hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()));
    if let Some(free) = hex.and_then(|hex| u32::from_str_radix(hex, 16).ok()) {
        return free_shade(rgb(free));
    }
    let named = PALETTE.iter().find(|(name, _)| *name == colour);
    rgb(named.unwrap_or(&PALETTE[0]).1)
}

fn expression_of(said: &str) -> Expression {
    Expression::named(said).unwrap_or(Expression::Loading)
}

/// What a bot's face shows (`docs/bots.md`, "Its face"), by name: the expression its machine `said`;
/// while a message sent to it waits to be read (`listening`), a bot at rest listens as in a turn.
/// `loading` for a word this version does not know.
#[uniffi::export]
pub fn face_expression(said: &str, listening: bool) -> String {
    let said = expression_of(said);
    let rests = matches!(
        said,
        Expression::Awake | Expression::Asleep | Expression::Unread | Expression::Waiting
    );
    let shown = if listening && rests {
        Expression::Busy
    } else {
        said
    };
    shown.name().to_owned()
}

/// What a face is over time, drawn by each of the bot's faces on the phone at its own size. Times
/// are in seconds since it was first drawn; `still` is for a phone that moves nothing: a change is
/// there at once.
#[derive(uniffi::Object)]
pub struct FaceLife(Mutex<Lived>);

struct Lived {
    life: Life,
    /// When it was due to be drawn again: asked long after, it was out of sight meanwhile.
    due: f64,
    /// The last drawing made at each size.
    drawn: Vec<Drawn>,
    drawings: u32,
}

struct Drawn {
    size: FaceSize,
    from: Sketch,
    nth: u32,
    dim: f32,
    fills: Vec<u8>,
}

#[uniffi::export]
impl FaceLife {
    /// A life seeded by `id`, the same one for the same id: `look` and `expression` (by name) are
    /// simply there.
    #[uniffi::constructor]
    pub fn new(id: &str, expression: &str, look: &FaceLook) -> Arc<Self> {
        let mut life = Life::new(
            seed_of(id),
            expression_of(expression),
            look.head(),
            shade(&look.colour),
            FaceSize::Small,
        );
        life.set_mouth(look.mouth, 0.0, true);
        life.set_style(look.style(), 0.0, true);
        Arc::new(Self(Mutex::new(Lived {
            life,
            due: 0.0,
            drawn: Vec::new(),
            drawings: 0,
        })))
    }

    /// What its bot does at `t`, by an expression's name, since `since`; and its look.
    pub fn tell(&self, expression: &str, since: f64, look: &FaceLook, t: f64, still: bool) {
        let life = &mut self.0.lock().unwrap().life;
        life.settle(t, still);
        life.say(expression_of(expression), since, t, still);
        life.set_head(look.head(), t, still);
        life.set_colour(shade(&look.colour), t, still);
        life.set_mouth(look.mouth, t, still);
        life.set_style(look.style(), t, still);
    }

    /// Something of its bot's went well, or wrong when `error`: played once over what it does.
    pub fn react(&self, error: bool, t: f64, still: bool) {
        let kind = match error {
            true => Expression::Error,
            false => Expression::Done,
        };
        let life = &mut self.0.lock().unwrap().life;
        life.settle(t, still);
        life.react(kind, t, still);
    }

    /// The face at `t`, `side` dp a side, as a block of bytes (the head of this file): its drawing
    /// only when it is not the one numbered `has`, 0 for none.
    pub fn tick(&self, side: f32, t: f64, still: bool, has: u32) -> Vec<u8> {
        self.0
            .lock()
            .unwrap()
            .tick(FaceSize::of_side(side), t, still, has)
    }
}

impl Lived {
    fn tick(&mut self, size: FaceSize, t: f64, still: bool, has: u32) -> Vec<u8> {
        let life = &mut self.life;
        life.tune(size);
        // What it missed out of sight is not played at once when it is seen again.
        if !still && t > self.due + AWAY {
            life.wake(t);
        }
        life.settle(t, still);
        let sketch = life.sketch(t, still);
        let kept = self.drawn.iter().position(|drawn| drawn.size == size);
        let at = match kept {
            Some(at) if self.drawn[at].from == sketch => at,
            _ => {
                let drawing = life.build(&sketch);
                self.drawings += 1;
                let drawn = Drawn {
                    size,
                    from: sketch,
                    nth: self.drawings,
                    dim: match drawing.dims_whole() {
                        true => drawing.alpha as f32,
                        false => 1.0,
                    },
                    fills: fills(&drawing),
                };
                match kept {
                    Some(at) => {
                        self.drawn[at] = drawn;
                        at
                    }
                    None => {
                        self.drawn.push(drawn);
                        self.drawn.len() - 1
                    }
                }
            }
        };
        let moving = !still && life.moving(t);
        let next = life.next_event(t, still).unwrap_or(f64::INFINITY);
        self.due = if moving { t } else { next };
        let drawn = &self.drawn[at];
        let flags = [
            (MOVING, moving),
            (CHANGING, moving && life.changing(t)),
            (AT_EASE, life.at_ease(t)),
            (DRAWN, drawn.nth != has),
        ];
        let flags = flags.iter().filter(|(_, on)| *on);
        let mut block = Vec::with_capacity(20 + drawn.fills.len());
        block.extend(drawn.nth.to_le_bytes());
        block.extend(flags.map(|(flag, _)| flag).sum::<u32>().to_le_bytes());
        block.extend(next.to_le_bytes());
        block.extend(drawn.dim.to_le_bytes());
        if drawn.nth != has {
            block.extend(&drawn.fills);
        }
        block
    }
}

/// What `drawing` fills, as the block says it: nothing of what is not seen.
fn fills(drawing: &Drawing) -> Vec<u8> {
    let [left, top, side] = VIEW;
    // Dimmed as a whole once drawn, or each of its fills.
    let share = match drawing.dims_whole() {
        true => 1.0,
        false => drawing.alpha,
    };
    let mut layers = drawing.layers();
    layers.retain(|layer| layer.alpha * drawing.alpha > 0.0);
    let mut out = Vec::new();
    out.extend((side as f32).to_le_bytes());
    out.extend((layers.len() as u32).to_le_bytes());
    for layer in &layers {
        let byte = |v: f64| v.round().clamp(0.0, 255.0) as u32;
        let [r, g, b] = layer.rgb.map(byte);
        let argb = byte(layer.alpha * share * 255.0) << 24 | r << 16 | g << 8 | b;
        out.extend(argb.to_le_bytes());
        out.extend((layer.outlines.len() as u32).to_le_bytes());
        for outline in &layer.outlines {
            out.extend((outline.len() as u32).to_le_bytes());
            for &point in *outline {
                let [x, y] = drawing.place(point);
                out.extend(((x - left) as f32).to_le_bytes());
                out.extend(((y - top) as f32).to_le_bytes());
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A block, read back as Kotlin reads it.
    #[derive(Debug, PartialEq)]
    struct Read {
        nth: u32,
        flags: u32,
        next: f64,
        dim: f32,
        /// The colour of each fill, and its outlines.
        fills: Vec<(u32, Vec<Vec<[f32; 2]>>)>,
    }

    fn read(block: &[u8]) -> Read {
        let mut at = 0;
        let mut word = || {
            at += 4;
            u32::from_le_bytes(block[at - 4..at].try_into().unwrap())
        };
        let (nth, flags) = (word(), word());
        let next = f64::from_bits(u64::from(word()) | u64::from(word()) << 32);
        let dim = f32::from_bits(word());
        let mut fills = Vec::new();
        if flags & DRAWN != 0 {
            assert_eq!(f32::from_bits(word()), VIEW[2] as f32);
            for _ in 0..word() {
                let argb = word();
                let outlines = (0..word())
                    .map(|_| {
                        let points = 0..word();
                        points
                            .map(|_| [f32::from_bits(word()), f32::from_bits(word())])
                            .collect()
                    })
                    .collect();
                fills.push((argb, outlines));
            }
        }
        assert_eq!(at, block.len(), "nothing left of the block");
        Read {
            nth,
            flags,
            next,
            dim,
            fills,
        }
    }

    fn look(head: &str, colour: &str) -> FaceLook {
        FaceLook {
            head: head.into(),
            colour: colour.into(),
            mouth: true,
            ..FaceLook::default()
        }
    }

    /// Looks that wear every value of every family, and one that wears nothing.
    fn looks() -> Vec<FaceLook> {
        use flottille_face::{Eyes, Mark, Temper, Top};
        let most = [
            Eyes::ALL.len(),
            Top::ALL.len(),
            Mark::ALL.len(),
            Temper::ALL.len(),
            Head::ALL.len(),
        ];
        let worn = (0..most.into_iter().max().unwrap()).map(|i| FaceLook {
            eyes: Eyes::ALL[i % Eyes::ALL.len()].name().into(),
            top: Top::ALL[i % Top::ALL.len()].name().into(),
            mark: Mark::ALL[i % Mark::ALL.len()].name().into(),
            temper: Temper::ALL[i % Temper::ALL.len()].name().into(),
            ..look(
                Head::ALL[i % Head::ALL.len()].name(),
                PALETTE[i % PALETTE.len()].0,
            )
        });
        worn.chain([look("dome", "teal")]).collect()
    }

    /// The model's own life of a face of `look`, asked for by the names of its parts, as the window
    /// asks it.
    fn window(id: &str, expression: Expression, look: &FaceLook, size: FaceSize) -> Life {
        let head = Head::ALL.into_iter().find(|head| head.name() == look.head);
        let shade = PALETTE.iter().find(|(name, _)| *name == look.colour);
        let [_, r, g, b] = shade.expect("a colour of the palette").1.to_be_bytes();
        let rgb = [r, g, b].map(f64::from);
        let mut life = Life::new(seed_of(id), expression, head.expect("a head"), rgb, size);
        life.set_mouth(look.mouth, 0.0, true);
        let style = Style::named(
            Some(&look.eyes),
            Some(&look.top),
            Some(&look.mark),
            Some(&look.temper),
        );
        life.set_style(style, 0.0, true);
        life
    }

    fn assert_draws(read: &Read, drawing: &Drawing, what: &str) {
        let whole = drawing.dims_whole();
        let dim = if whole { drawing.alpha } else { 1.0 };
        assert_eq!(read.dim, dim as f32, "{what}");
        let layers = drawing.layers();
        let layers: Vec<_> = layers.iter().filter(|layer| layer.alpha > 0.0).collect();
        assert_eq!(read.fills.len(), layers.len(), "{what}");
        for ((argb, outlines), layer) in read.fills.iter().zip(layers) {
            let share = if whole { 1.0 } else { drawing.alpha };
            let alpha = (layer.alpha * share * 255.0).round() as u32;
            assert_eq!(argb >> 24, alpha, "{what}, {}", layer.part);
            for (i, channel) in layer.rgb.iter().enumerate() {
                let ours = argb >> (16 - 8 * i) & 0xff;
                assert_eq!(ours, channel.round() as u32, "{what}, {}", layer.part);
            }
            assert_eq!(outlines.len(), layer.outlines.len(), "{what}");
            for (ours, theirs) in outlines.iter().zip(&layer.outlines) {
                assert_eq!(ours.len(), theirs.len(), "{what}, {}", layer.part);
                for ([x, y], point) in ours.iter().zip(*theirs) {
                    let [px, py] = drawing.place(*point);
                    let far = (f64::from(*x) - (px - VIEW[0])).abs()
                        + (f64::from(*y) - (py - VIEW[1])).abs();
                    assert!(far < 1e-4, "{what}, {}: {far}", layer.part);
                }
            }
        }
    }

    #[test]
    fn the_phone_draws_what_the_model_gives() {
        // The still of every expression, in every look, at each size's tuning.
        for (i, look) in looks().iter().enumerate() {
            for (j, expression) in Expression::ALL.into_iter().enumerate() {
                let side = [14.0, 16.0, 22.0, 36.0, 40.0, 128.0][(i + j) % 6];
                let face = FaceLife::new("ada", expression.name(), look);
                let ours = read(&face.tick(side, 0.0, true, 0));
                let mut life = window("ada", expression, look, FaceSize::of_side(side));
                let sketch = life.sketch(0.0, true);
                let what = format!("{look:?}, {expression:?} at {side}");
                assert_draws(&ours, &life.build(&sketch), &what);
            }
        }
        // And as it lives: thirty ticks a second, through a change and its acts.
        for look in looks().iter().step_by(4) {
            let face = FaceLife::new("grace", "awake", look);
            let mut life = window("grace", Expression::Awake, look, FaceSize::Row);
            let mut has = 0;
            let mut drawings = 0;
            for tick in 0..300 {
                let t = f64::from(tick) / 30.0;
                if tick == 150 {
                    face.tell("busy", t, look, t, false);
                    life.say(Expression::Busy, t, t, false);
                }
                let ours = read(&face.tick(36.0, t, false, has));
                let sketch = life.sketch(t, false);
                assert_eq!(ours.flags & MOVING != 0, life.moving(t));
                assert_eq!(ours.flags & AT_EASE != 0, life.at_ease(t));
                assert_eq!(
                    ours.next,
                    life.next_event(t, false).unwrap_or(f64::INFINITY)
                );
                if ours.flags & DRAWN != 0 {
                    assert_draws(&ours, &life.build(&sketch), &format!("{look:?} at {t}"));
                    has = ours.nth;
                    drawings += 1;
                }
            }
            assert!((40..300).contains(&drawings), "{drawings} drawings in 10 s");
        }
    }

    #[test]
    fn a_bot_wears_the_same_on_the_phone_and_in_the_window() {
        use flottille_core::bot::{FaceStyle, Look};
        for (i, wears) in looks().iter().enumerate() {
            // As the daemon keeps it and lists it to the phone; the last is a bot's of before.
            let said = |name: &String| (!name.is_empty()).then(|| name.clone());
            let kept = Look::Face {
                head: wears.head.clone(),
                colour: wears.colour.clone(),
                mouth: i % 2 == 0,
                style: FaceStyle {
                    eyes: said(&wears.eyes),
                    top: said(&wears.top),
                    mark: said(&wears.mark),
                    temper: said(&wears.temper),
                    ..FaceStyle::default()
                },
            };
            let mut view = crate::view::View::default();
            view.bots(
                "server",
                &serde_json::json!({"bots": [{"id": "b1", "name": "Ada", "look": kept}]}),
            );
            let bot = view.state().bots.remove(0);
            let face = FaceLife::new("ada", "awake", &bot.face.expect("a face"));
            let ours = read(&face.tick(36.0, 0.0, true, 0));

            let window_s = FaceLook {
                mouth: i % 2 == 0,
                ..wears.clone()
            };
            let mut life = window("ada", Expression::Awake, &window_s, FaceSize::Row);
            let sketch = life.sketch(0.0, true);
            assert_draws(&ours, &life.build(&sketch), &format!("{wears:?}"));
        }
    }

    #[test]
    fn a_face_that_did_not_move_crosses_nothing_but_its_times() {
        let face = FaceLife::new("ada", "offline", &look("egg", "blue"));
        let first = read(&face.tick(22.0, 0.0, false, 0));
        assert!(first.fills.len() >= 3, "a head and its eyes");
        let again = face.tick(22.0, 5.0, false, first.nth);
        assert_eq!(again.len(), 20);
        let again = read(&again);
        assert_eq!(again.nth, first.nth);
        assert_eq!(again.flags & !AT_EASE, 0, "nothing moves, nothing is drawn");
        assert_eq!(again.next, f64::INFINITY, "it asks for nothing more");
        // Another of its faces has none yet, and is given the same drawing.
        assert_eq!(read(&face.tick(22.0, 5.0, false, 0)).fills, first.fills);
    }

    #[test]
    fn a_name_the_phone_does_not_know_draws_nothing_in_its_place() {
        let still = |look: &FaceLook| {
            read(&FaceLife::new("ada", "awake", look).tick(40.0, 0.0, true, 0)).fills
        };
        let plain = look("dome", "teal");
        let later = FaceLook {
            eyes: "spirals".into(),
            top: "halo".into(),
            mark: "tattoo".into(),
            temper: "brooding".into(),
            ..plain.clone()
        };
        assert_eq!(still(&later), still(&plain));
        assert_eq!(
            still(&look("star", "teal")),
            still(&look("squircle", "teal"))
        );
        assert_eq!(still(&look("dome", "mauve")), still(&look("dome", "grey")));
        // A sailor is no look of a bot's.
        let hat = FaceLook {
            top: "sea-dog".into(),
            ..plain.clone()
        };
        assert_eq!(still(&hat), still(&plain));
    }

    #[test]
    fn a_free_colour_is_drawn_in_the_shade_of_the_rule() {
        assert_eq!(
            shade("#7b4fd6"),
            [123.0, 79.0, 214.0],
            "in the band: its own"
        );
        assert_eq!(shade("#12ab34"), free_shade([18.0, 171.0, 52.0]));
        assert_eq!(shade("teal"), [57.0, 197.0, 187.0]);
        assert_eq!(shade("#+12345"), shade("grey"));
    }

    #[test]
    fn a_bot_at_rest_listens_as_in_a_turn() {
        let shows = |said: &str, listening| face_expression(said, listening);
        assert_eq!(shows("awake", true), "busy");
        assert_eq!(shows("unread", true), "busy");
        assert_eq!(shows("asking", true), "asking");
        assert_eq!(shows("awake", false), "awake");
        assert_eq!(shows("thinking", false), "busy", "of before 0.7.4");
        assert_eq!(shows("dreaming", false), "loading");
    }

    #[test]
    fn a_reaction_plays_over_what_the_bot_does_then_leaves_it() {
        let looks = look("pill", "green");
        let face = FaceLife::new("row", "busy", &looks);
        let still = |face: &FaceLife, t| read(&face.tick(22.0, t, true, 0)).fills;
        let busy = still(&face, 0.0);
        face.react(true, 1.0, true);
        let wrong = still(&FaceLife::new("row", "error", &looks), 0.0);
        assert_eq!(still(&face, 1.1), wrong);
        assert_eq!(still(&face, 60.0), busy);
    }
}

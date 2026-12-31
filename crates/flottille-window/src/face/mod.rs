//! [`Face`]: round eyes on a chosen head, whose expression follows a state.
//!
//! The design is the prototype's (`docs/research/face.html`), and so are its numbers: nine heads,
//! filled with the caller's colour, any of which morphs into any other; round, near-black eyes, an
//! expression moving only the lids, the size and the place of the eyes, and a mouth as an option
//! (`.mouth(true)`: each expression's own, morphing into the next as the eyes do); a white glint
//! in each eye from 22 px; blinks; a flat face. A change from any expression to any other starts from
//! what is on screen and goes straight there. A face says its state by its expression and its moves alone: nothing is drawn beside it nor on it.
//!
//! What a face is over time is `flottille-face`'s [`Life`], with no GPUI in it; this module tells
//! it what the bot does and when it is, and paints the outlines it gives.
//!
//! A face lives by acts (its `acts.rs`): short scores drawn by chance from its seed, which is its id,
//! with nothing moving between two of them. It is drawn again on the window's clock (`clock.rs`),
//! which all the faces of the window share: at each tick while something moves, then at the one of
//! its next event (a blink, an act); one out of sight, or in a window nobody sees, asks for none.
//! A list of faces in one view is drawn again whenever one of them moves: a face whose pose did
//! not change keeps its built drawing, and only paints it. With reduced motion, the expressions
//! are stills, and a change jumps to the next, as everything in the window does.
//!
//! The faces of one bot are one life ([`Face::life`]) drawn at each one's size: they do the same
//! at the same moment, and one that comes into sight joins the others.
//!
//! The face is drawn with GPUI's paths on a canvas: every outline a polygon, an eye's stroke its
//! outline grown with round joins, a glint fitted to what the lids leave of its eye.

mod dim;
mod picture;
#[cfg(feature = "test-support")]
pub mod seen;
mod sheet;
mod still;

pub use flottille_face::{
    Beard, Expression, Eyes, FaceSize, Glasses, Hair, HairColour, Head, Kept, Look, Mark, Outfit,
    PALETTE, Part, Shuffle, Spacing, Style, Temper, Top, hat_for,
};
pub(crate) use picture::Picture;
pub use sheet::Sheet;
pub use still::Still;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::{Duration, Instant};

use flottille_face::{Drawing, Life, Rgb, Sketch, VIEW, seed_of};
use gpui_kit::{
    AnyElement, AnyWeakEntity, App, AppContext as _, Bounds, ElementId, Entity, EntityId,
    FillOptions, FillRule, Global, Hsla, InteractiveElement, IntoElement, ParentElement,
    PathBuilder, PathStyle, Pixels, Render, RenderOnce, Rgba, SharedString, Styled, Subscription,
    TestSupportExt, Window, WindowId, canvas, div, point, px,
};

use crate::a11y::Told as _;
use crate::clock;

/// Something of a bot's that went well ([`Expression::Done`]) or wrong ([`Expression::Error`]):
/// its face plays it once, over its state. `nth` tells it from the one before: a face first drawn
/// after it does not play it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reaction {
    pub kind: Expression,
    pub nth: u64,
}

/// A face: `Face::new(id, head, colour, expression)`, 22 px unless `.size(..)` says otherwise.
/// Build it on every frame with the expression of the moment: it is its
/// own state, and a first expression is simply there. A new head or colour eases in.
///
/// `id` is the stable identity of what the face stands for, never a place in a list: the face's
/// state and the seed of its blinks and life come from it, with the ids of the elements around
/// it. Two faces with the same `id` in two rows with their own ids are two faces, out of step.
///
/// The element is `<id>`, labelled with its expression. With `test-support`, it notes for the tests in `seen`
/// how far its change is under `<id>`, its blink under `<id>-blink`, its head's tilt in degrees
/// under `<id>-tilt`, its mouth's opacity under `<id>-mouth` (0 without one), its head's morph and
/// the colour of its head under `<id>-head`, how many
/// drawings it built under `<id>-builds`, its head, by its place in [`Head::REDRAWN`], under
/// `<id>-shape`, how many outlines it filled under `<id>-outlines`, and what it shows, by its place
/// in [`Expression::ALL`], under `<id>-shows`.
#[derive(Clone, IntoElement, PartialEq)]
pub struct Face {
    id: ElementId,
    head: Head,
    colour: Hsla,
    expression: Expression,
    size: FaceSize,
    side: Option<f32>,
    mouth: bool,
    style: Style,
    since: Option<u64>,
    reaction: Option<Reaction>,
    life: Option<SharedString>,
    eager: bool,
    still: bool,
}

impl Face {
    pub fn new(id: impl Into<ElementId>, head: Head, colour: Hsla, expression: Expression) -> Self {
        Self {
            id: id.into(),
            head,
            colour,
            expression,
            size: FaceSize::Small,
            side: None,
            mouth: false,
            style: Style::default(),
            since: None,
            reaction: None,
            life: None,
            eager: false,
            still: false,
        }
    }

    /// It does not live: its expression at rest, as with reduced motion, and no frame asked. The
    /// other faces of its life go on, and it joins them once it is no longer still.
    pub fn still(mut self, still: bool) -> Self {
        self.still = still;
        self
    }

    /// With a mouth or without (the default). Turning it on or off morphs: it grows in and fades
    /// in, the eyes rising to make room.
    pub fn mouth(mut self, mouth: bool) -> Self {
        self.mouth = mouth;
        self
    }

    /// Its eyes, what it wears and its temper; none by default. New ones ease in: the eyes and the
    /// posture move to theirs, what it wore shrinks away and what it wears grows.
    pub fn style(mut self, style: Style) -> Self {
        self.style = style;
        self
    }

    pub fn size(mut self, size: FaceSize) -> Self {
        self.size = size;
        self
    }

    /// `side` px, tuned as the size it is nearest to.
    pub fn side(mut self, side: f32) -> Self {
        self.size = FaceSize::of_side(side);
        self.side = Some(side);
        self
    }

    /// Its first act comes as it is first drawn: it is looked at for its habits.
    pub fn eager(mut self) -> Self {
        self.eager = true;
        self
    }

    /// Since when its expression is what it is, in ms after the epoch: an unread message's face is
    /// tired ten minutes after the message came, whenever the face was first drawn.
    pub fn since(mut self, since: Option<u64>) -> Self {
        self.since = since;
        self
    }

    /// The last thing that went well or wrong, played once as it comes.
    pub fn reaction(mut self, reaction: Option<Reaction>) -> Self {
        self.reaction = reaction;
        self
    }

    /// Whose life it is: the faces of the window that say the same (a bot's, in the sidebar and on
    /// its page) are one life, each drawn at its own size. Its blinks and acts are then drawn from
    /// this name, not from the face's id. Without it, the face has a life of its own.
    pub fn life(mut self, life: impl Into<SharedString>) -> Self {
        self.life = Some(life.into());
        self
    }

    /// The face as a view of its own, kept under its id: what it moves (a tick of
    /// the window's clock) redraws it alone. GPUI marks the views around a view it notifies dirty,
    /// and draws such a view, notified for nothing of its own, again from its last frame with the
    /// face built in its place (`gpui-fast`'s `splice`): the page around a face that lives is not
    /// built again while it does. A face drawn as an element instead asks the view it is drawn in
    /// for each tick, and the whole of that view is built again.
    pub fn view(self, window: &mut Window, cx: &mut App) -> AnyElement {
        self.entity(window, cx).into_any_element()
    }

    /// The view of [`Face::view`], to be placed later (in what a builder draws).
    pub fn entity(self, window: &mut Window, cx: &mut App) -> Entity<FaceView> {
        let key = ElementId::NamedChild(Arc::new(self.id.clone()), "view".into());
        // Kept as the element's state with the face it last drew, not as a keyed state: GPUI
        // has the view that makes a keyed state observe it, so each frame of the face would
        // render the view around it again; and the view around reads the face's entity only to
        // give it a new face, never on a frame where nothing of it changed.
        window.with_global_id(key, |id, window| {
            window.with_element_state(id, |kept: Option<(Entity<FaceView>, Face)>, _| {
                let view = match kept {
                    Some((view, drawn)) => {
                        if drawn != self {
                            let face = self.clone();
                            view.update(cx, |view, cx| {
                                view.face = face;
                                cx.notify();
                            });
                        }
                        view
                    }
                    None => {
                        let face = self.clone();
                        cx.new(|_| FaceView { face })
                    }
                };
                (view.clone(), (view, self))
            })
        })
    }
}

/// A face drawn as a view of its own ([`Face::view`]).
pub struct FaceView {
    face: Face,
}

impl Render for FaceView {
    fn render(&mut self, _: &mut Window, _: &mut gpui_kit::Context<Self>) -> impl IntoElement {
        self.face.clone()
    }
}

/// The lives the faces of each window share, by whose they are ([`Face::life`]): one goes with the
/// last face that draws it. The global itself is never written once set: it is asked while a view
/// is drawn.
#[derive(Default)]
struct Lives(RefCell<HashMap<Whose, Weak<RefCell<Lived>>>>);

impl Global for Lives {}

/// The window a life is in, and whose it is.
type Whose = (WindowId, SharedString);

pub(crate) fn init(cx: &mut App) {
    cx.set_global(Lives::default());
}

/// A life, and what it was told, by one face or by several.
struct Lived {
    /// Its time 0.
    epoch: Instant,
    life: Life,
    /// Since when its expression is said to be what it is, as said and on its own clock.
    since: (Expression, Option<u64>, f64),
    /// The last reaction it was given.
    reacted: Option<u64>,
    /// When it was due to be drawn again: seen long after, it was out of sight meanwhile.
    due: f64,
    /// The faces that draw it, each with the view it is drawn in.
    faces: Vec<(AnyWeakEntity, EntityId)>,
}

/// What a face was built with: it tells its life only what changed, so that of two faces built one
/// after the other with something new, the one not built yet does not take it back.
#[derive(Clone, Copy, PartialEq)]
struct Told {
    expression: Expression,
    since: Option<u64>,
    reaction: Option<Reaction>,
    head: Head,
    rgb: Rgb,
    mouth: bool,
    style: Style,
}

/// A face as it is painted.
struct Drawn {
    drawing: Drawing,
    /// Its layers cut into pieces, when it is dimmed as a whole: that costs, and is done once.
    pieces: Option<Vec<dim::Piece>>,
}

impl Drawn {
    fn of(drawing: Drawing) -> Self {
        let pieces = drawing.dims_whole().then(|| {
            let laid: Vec<_> = drawing.layers().iter().map(dim::Laid::of).collect();
            dim::flattened(&laid)
        });
        Self { drawing, pieces }
    }
}

/// What a face remembers.
struct FaceState {
    lived: Rc<RefCell<Lived>>,
    told: Told,
    size: FaceSize,
    /// What is on screen and what it was built from: built again only when that changed.
    drawn: Option<(Sketch, Arc<Drawn>)>,
    /// How many drawings it built, for the tests.
    builds: u32,
    /// Draws it again when its window is seen again: it asks for nothing meanwhile.
    _seen: Subscription,
}

fn rgb_of(colour: Hsla) -> Rgb {
    let c = Rgba::from(colour);
    [c.r, c.g, c.b].map(|v| f64::from(v) * 255.0)
}

/// What the `face` of a bot's look, as the protocol says it, has beside its head, its colour and its
/// mouth: a piece of before is drawn as the new one nearest to it; what it does not say, or says by a
/// name of a later version, draws nothing.
pub fn style_of(face: &serde_json::Value) -> Style {
    Style::redrawn(|family| face[family].as_str())
}

/// The look the names of a bot's face draw: its colour is one of the palette's, or any `#rrggbb` in
/// the rule's shade. `None` for a head or a colour it does not know.
pub fn look_of(head: &str, colour: &str, mouth: bool, style: Style) -> Option<Look> {
    let shade = match PALETTE.iter().find(|(name, _)| *name == colour) {
        Some((_, shade)) => *shade,
        None if flottille_core::bot::is_hex(colour) => {
            let [_, r, g, b] = u32::from_str_radix(&colour[1..], 16).ok()?.to_be_bytes();
            let [r, g, b] = flottille_face::free_shade([r, g, b].map(f64::from));
            u32::from_be_bytes([0, r.round() as u8, g.round() as u8, b.round() as u8])
        }
        None => return None,
    };
    Some(Look {
        head: Head::redrawn(head)?,
        colour: shade,
        mouth,
        style,
    })
}

/// The shade a face takes for a free colour (`#rrggbb`), in every theme: its hue kept, its
/// lightness held in the palette's band, so that its eyes and glints read on it.
pub fn free_shade(colour: Hsla) -> Hsla {
    hsla_of(
        flottille_face::free_shade(rgb_of(colour)),
        f64::from(colour.a),
    )
}

fn hsla_of(rgb: Rgb, alpha: f64) -> Hsla {
    Hsla::from(Rgba {
        r: (rgb[0] / 255.0) as f32,
        g: (rgb[1] / 255.0) as f32,
        b: (rgb[2] / 255.0) as f32,
        a: alpha as f32,
    })
}

impl RenderOnce for Face {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let now = cx.background_executor().now();
        let reduce = cx.reduce_motion();
        let size = self.size;
        let told = Told {
            expression: self.expression,
            since: self.since,
            reaction: self.reaction,
            head: self.head,
            rgb: rgb_of(self.colour),
            mouth: self.mouth,
            style: self.style,
        };
        let key = ElementId::NamedChild(Arc::new(self.id.clone()), "face".into());
        let whose = self.life.clone();
        let eager = self.eager;
        let still = self.still && !reduce;
        let state = window.use_keyed_state(key.clone(), cx, move |window, cx| {
            let begin = |seed| {
                // A first look is simply there, its mouth and what it wears with it.
                let of = (told.head, told.rgb);
                let mut life = Life::of(seed, told.expression, of, told.mouth, told.style, size);
                if eager {
                    life.hurry(0.0);
                }
                Rc::new(RefCell::new(Lived {
                    epoch: now,
                    life,
                    since: (told.expression, None, 0.0),
                    // What came before it was drawn is not played again.
                    reacted: told.reaction.map(|reaction| reaction.nth),
                    due: 0.0,
                    faces: Vec::new(),
                }))
            };
            let lived = match whose {
                Some(whose) => {
                    let mut lives = cx.global::<Lives>().0.borrow_mut();
                    let key = (window.window_handle().window_id(), whose);
                    match lives.get(&key).and_then(Weak::upgrade) {
                        Some(lived) => lived,
                        None => {
                            lives.retain(|_, lived| lived.strong_count() > 0);
                            let lived = begin(seed_of(&key.1));
                            lives.insert(key, Rc::downgrade(&lived));
                            lived
                        }
                    }
                }
                // The whole path of ids, as the keyed state has it, once: the same local id in two
                // rows of a list is two faces, which must not blink in step.
                None => begin(window.with_global_id(key, |path, _| seed_of(&path.to_string()))),
            };
            let view = window.current_view();
            lived
                .borrow_mut()
                .faces
                .push((cx.weak_entity().into(), view));
            FaceState {
                lived,
                // Nothing yet of when its expression began.
                told: Told {
                    since: None,
                    ..told
                },
                size,
                drawn: None,
                builds: 0,
                _seen: window.observe_window_visibility(move |shown, _, cx| {
                    if shown.is_visible() {
                        cx.notify(view);
                    }
                }),
            }
        });

        let itself = state.entity_id();
        let (drawn, due, pace, others) = state.update(cx, |face, _| {
            let mut lived = face.lived.borrow_mut();
            let lived = &mut *lived;
            let t = now.saturating_duration_since(lived.epoch).as_secs_f64();
            if face.size != size {
                face.size = size;
                face.drawn = None;
            }
            lived.life.tune(size);
            // What it missed out of sight is not played at once when it is seen again.
            if t > lived.due + AWAY {
                lived.life.wake(t);
            }
            // With reduced motion, what changes jumps: the new expression, head or colour is a
            // still at once.
            lived.life.settle(t, reduce);
            let before = std::mem::replace(&mut face.told, told);
            let mut others = Vec::new();
            if before != told {
                if (before.expression, before.since) != (told.expression, told.since) {
                    if (lived.since.0, lived.since.1) != (told.expression, told.since) {
                        let age = told.since.map_or(0.0, |since| {
                            flottille_core::store::now_ms().saturating_sub(since) as f64 / 1000.0
                        });
                        lived.since = (told.expression, told.since, t - age);
                    }
                    lived.life.say(told.expression, lived.since.2, t, reduce);
                }
                if let Some(Reaction { kind, nth }) = told.reaction
                    && before.reaction != told.reaction
                    && lived.reacted.replace(nth) != Some(nth)
                {
                    lived.life.react(kind, t, reduce);
                }
                if before.head != told.head {
                    lived.life.set_head(told.head, t, reduce);
                }
                if before.rgb != told.rgb {
                    lived.life.set_colour(told.rgb, t, reduce);
                }
                if before.mouth != told.mouth {
                    lived.life.set_mouth(told.mouth, t, reduce);
                }
                if before.style != told.style {
                    lived.life.set_style(told.style, t, reduce);
                }
                // The others show it at once too, whatever they were built with.
                lived.faces.retain(|(face, _)| face.is_upgradable());
                let faces = lived.faces.iter();
                let faces = faces.filter(|(face, _)| face.entity_id() != itself);
                others.extend(faces.map(|(_, view)| *view));
            }

            // Every face of a list is drawn again whenever its view is (one face's blink, a
            // row's hover): its outlines are built again only when what they are built from
            // moved.
            let sketch = match still {
                // Asked of a copy: the life itself is the one of the faces that live.
                true => lived.life.clone().sketch(t, true),
                false => lived.life.sketch(t, reduce),
            };
            let drawn = match &face.drawn {
                Some((from, drawn)) if *from == sketch => drawn.clone(),
                _ => {
                    let drawn = Arc::new(Drawn::of(lived.life.build(&sketch)));
                    face.builds += 1;
                    face.drawn = Some((sketch, drawn.clone()));
                    drawn
                }
            };
            #[cfg(feature = "test-support")]
            let drawing = &drawn.drawing;
            #[cfg(feature = "test-support")]
            seen::note_face(
                &self.id,
                &seen::Notes {
                    progress: if reduce { 1.0 } else { lived.life.progress(t) },
                    blink: drawing.blink,
                    tilt: drawing.tilt(),
                    mouth: drawing.mouth_alpha,
                    head: if reduce {
                        1.0
                    } else {
                        lived.life.head_progress(t)
                    },
                    colour: hsla_of(drawing.rgb, drawing.alpha * f64::from(self.colour.a)),
                    builds: face.builds,
                    outlines: drawing.layers().len(),
                    shape: (Head::REDRAWN.iter())
                        .position(|h| *h == told.head)
                        .unwrap_or(0),
                    shows: Expression::ALL
                        .iter()
                        .position(|e| *e == lived.life.shows())
                        .unwrap_or(0),
                },
            );
            let moving = !reduce && !still && lived.life.moving(t);
            let next = match moving {
                true => Some(t),
                false => lived.life.next_event(t, reduce || still),
            };
            if !still {
                lived.due = next.unwrap_or(f64::INFINITY);
            }
            let pace = match lived.life.at_ease(t) {
                true => AT_EASE,
                false => clock::EACH,
            };
            // Whole nanoseconds, rounded up: never drawn just before what it is drawn for.
            let due = next.map(|at| lived.epoch + Duration::from_nanos((at * 1e9).ceil() as u64));
            (drawn, due, pace, others)
        });

        if !others.is_empty() {
            // Once this frame is drawn: a view cannot be asked again while one is.
            cx.defer(move |cx| others.into_iter().for_each(|view| cx.notify(view)));
        }

        let alpha = f64::from(self.colour.a);
        div()
            .id(self.id)
            .noted(self.expression.label())
            .flex_none()
            .size(px(self.side.unwrap_or(size.side())))
            .child(
                canvas(
                    // One out of sight asks for nothing: what brings it back draws it again.
                    move |bounds, window, cx| {
                        let seen =
                            window.is_visible() && window.content_mask().bounds.intersects(&bounds);
                        match due.filter(|_| seen) {
                            Some(due) => {
                                let view = window.current_view();
                                clock::draw_at(
                                    "face",
                                    state.downgrade(),
                                    view,
                                    due,
                                    pace,
                                    window,
                                    cx,
                                );
                            }
                            None => clock::forget(state.entity_id(), window, cx),
                        }
                    },
                    move |bounds, (), window, _| {
                        paint(bounds, &drawn, alpha, window);
                    },
                )
                .size_full(),
            )
            .test_support()
    }
}

/// How often an act of an expression that lasts is drawn: at every other tick, fifteen times a
/// second.
const AT_EASE: u64 = clock::EVERY_OTHER;

/// How long after it was due a face is seen again to have been out of sight.
const AWAY: f64 = 1.0;

fn paint(bounds: Bounds<Pixels>, drawn: &Drawn, opacity: f64, window: &mut Window) {
    for (path, ink) in paths(bounds, drawn, opacity) {
        if let Ok(path) = path.build() {
            window.paint_path(path, ink);
        }
    }
}

/// What a face fills in `bounds`, back to front.
fn paths(bounds: Bounds<Pixels>, drawn: &Drawn, opacity: f64) -> Vec<(PathBuilder, Hsla)> {
    let Drawn { drawing, pieces } = drawn;
    let alpha = drawing.alpha * opacity;
    let mut out = Vec::new();
    if alpha <= 0.0 {
        return out;
    }
    let side = f64::from(f32::from(bounds.size.width.min(bounds.size.height)));
    let [left, top, view] = VIEW;
    let unit = side / view;
    let origin = bounds.origin;
    let at = |p| {
        let [x, y] = drawing.place(p);
        origin
            + point(
                px(((x - left) * unit) as f32),
                px(((y - top) * unit) as f32),
            )
    };
    if let Some(pieces) = pieces {
        for piece in pieces {
            // The edges two of them share are no edge of the piece: gone the same way round, they
            // cancel out.
            let mut path = PathBuilder::fill().with_style(PathStyle::Fill(FillOptions {
                fill_rule: FillRule::NonZero,
            }));
            for quad in &piece.quads {
                path.add_polygon(&quad.map(at), true);
            }
            out.push((path, hsla_of(piece.rgb, piece.alpha * alpha)));
        }
        return out;
    }
    for layer in drawing.layers() {
        // A glint a lid hides.
        if layer.alpha <= 0.0 {
            continue;
        }
        let mut path = PathBuilder::fill();
        for points in layer.outlines {
            path.add_polygon(&points.iter().map(|&p| at(p)).collect::<Vec<_>>(), true);
        }
        out.push((path, hsla_of(layer.rgb, layer.alpha * alpha)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEAL: Rgb = [46.0, 196.0, 182.0];

    fn asleep() -> Life {
        let (of, style) = ((Head::Dome, TEAL), Style::default());
        Life::of(7, Expression::Asleep, of, false, style, FaceSize::Small)
    }

    /// What a frame of a face costs the window, its outlines built and cut into triangles: today's
    /// and the new ones. `cargo test --release -p flottille-window what_a_frame_costs -- --ignored
    /// --nocapture`, on the machine that is asked about.
    #[test]
    #[ignore = "a measure, not a check"]
    fn what_a_frame_costs() {
        let of = |said: &[(&str, &str)]| {
            let mut style = Style::default();
            said.iter()
                .for_each(|(family, piece)| style.wear(family, piece));
            style
        };
        let was = |eyes, top, mark| Style {
            eyes,
            top,
            mark,
            ..Style::default()
        };
        // Pieces of before, as they were drawn, and the heaviest of the new.
        let faces = [
            (
                "today, plain",
                false,
                was(Eyes::Round, Top::None, Mark::None),
            ),
            (
                "today, a captain with glasses",
                false,
                was(Eyes::Tall, Top::Captain, Mark::RoundGlasses),
            ),
            (
                "today, a gardener with a beard",
                false,
                was(Eyes::Round, Top::Gardener, Mark::SeaBeard),
            ),
            (
                "today, a scientist in a jersey",
                false,
                was(Eyes::Lashes, Top::Scientist, Mark::Jersey),
            ),
            ("new, plain", true, Style::default()),
            (
                "new, curls, captain, glasses, beard, shirt",
                true,
                of(&[
                    ("hair", "curls"),
                    ("top", "captain"),
                    ("glasses", "round"),
                    ("beard", "short"),
                    ("outfit", "shirt-and-tie"),
                    ("brows", "brows"),
                ]),
            ),
            (
                "new, tied back, boater, glasses, beard, jumper",
                true,
                of(&[
                    ("hair", "tied-back"),
                    ("top", "shopkeeper"),
                    ("glasses", "square"),
                    ("beard", "short"),
                    ("outfit", "sailor-jumper"),
                    ("lashes", "lashes"),
                ]),
            ),
            (
                "new, short, beanie, glasses, stubble, roll neck",
                true,
                of(&[
                    ("hair", "short"),
                    ("top", "beanie"),
                    ("glasses", "round"),
                    ("beard", "stubble"),
                    ("outfit", "roll-neck"),
                    ("brows", "brows"),
                ]),
            ),
        ];
        const FRAMES: u32 = 1500;
        for (name, new, style) in faces {
            for (side, size) in [(36.0, FaceSize::Row), (50.0, FaceSize::Large)] {
                let mut life = match new {
                    true => Life::of(7, Expression::Busy, (Head::Circle, TEAL), true, style, size),
                    false => {
                        let mut life = Life::new(7, Expression::Busy, Head::Circle, TEAL, size);
                        life.set_mouth(true, 0.0, true);
                        life.set_style(style, 0.0, true);
                        life
                    }
                };
                let (mut built, mut cut, mut layers) = (Duration::ZERO, Duration::ZERO, 0);
                for frame in 0..FRAMES {
                    let start = std::time::Instant::now();
                    let sketch = life.sketch(f64::from(frame) / 30.0, false);
                    let drawing = life.build(&sketch);
                    let outlines = start.elapsed();
                    let bounds =
                        Bounds::new(point(px(0.), px(0.)), gpui_kit::size(px(side), px(side)));
                    let drawn = Drawn::of(drawing);
                    layers = drawn.drawing.layers().len();
                    for (path, _) in paths(bounds, &drawn, 1.0) {
                        std::hint::black_box(path.build().is_ok());
                    }
                    built += outlines;
                    cut += start.elapsed() - outlines;
                }
                let us = |time: Duration| time.as_secs_f64() * 1e6 / f64::from(FRAMES);
                println!(
                    "{name}, {side} px: {layers} layers, {:.0} us built, {:.0} us cut, {:.0} us in all",
                    us(built),
                    us(cut),
                    us(built + cut)
                );
            }
        }
    }

    #[test]
    fn a_new_colour_eases_as_the_theme_cross_fades() {
        use gpui_design_system::motion::{COVER, Motion};
        // The theme's palette moves over COVER with the kit's easing: a face's colour that
        // follows it moves on the same curve, never behind it.
        let red: Rgb = [229.0, 83.0, 75.0];
        let mut life = asleep();
        let at = 10.0;
        life.set_colour(red, at, false);
        let start = std::time::Instant::now();
        let mut theme = Motion::settled(0.0);
        theme.animate(1.0, COVER, start, false);
        for step in 0..=10 {
            let gone = COVER.mul_f64(f64::from(step) / 10.0);
            let k = f64::from(theme.value(start + gone));
            let drawn = {
                let sketch = life.sketch(at + gone.as_secs_f64(), false);
                life.build(&sketch).rgb
            };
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
        let mut life = asleep();
        let at = 10.0;
        life.set_head(Head::Egg, at, false);
        for step in 0..=10 {
            let x = f64::from(step) / 10.0;
            let share = life.head_progress(at + x * COVER.as_secs_f64());
            assert!(
                (share - f64::from(ease_out_cubic(x as f32))).abs() < 1e-3,
                "{step}/10 of COVER: {share}"
            );
        }
    }

    #[test]
    fn the_faces_curve_is_the_kits() {
        use gpui_design_system::motion;
        assert_eq!(flottille_face::COVER, motion::COVER);
        for step in 0..=100 {
            let t = step as f32 / 100.0;
            let (face, kit) = (flottille_face::ease_out_cubic(t), motion::ease_out_cubic(t));
            // To the last bit but on Windows, whose own powers round otherwise.
            assert!((face - kit).abs() < 1e-6, "{t}: {face}, {kit}");
        }
    }

    #[test]
    fn the_windows_palette_is_the_faces() {
        assert_eq!(
            crate::machines::COLOURS.map(|(key, _, shade)| (key, shade)),
            flottille_face::PALETTE
        );
    }
}

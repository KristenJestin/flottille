//! [`Face`]: round eyes on a chosen head, whose expression follows a state.
//!
//! The design is the prototype's (`docs/research/face.html`), and so are its numbers: ten heads,
//! filled with the caller's colour, any of which morphs into any other; round, near-black eyes, an
//! expression moving only the lids, the size and the place of the eyes, and a mouth as an option
//! (`.mouth(true)`: each expression's own, morphing into the next as the eyes do); a white glint
//! in each eye from 22 px, a second from 40 px; blinks; a flat face. A change from any expression
//! to any other starts from what is on screen, with anticipation and overshoot. A face says its
//! state by its expression and its moves alone: nothing is drawn beside it nor on it.
//!
//! A face lives by acts (`acts.rs`): short scores drawn by chance from its seed, which is its id,
//! with nothing moving between two of them. It asks for frames only while something moves, and a
//! timer wakes it for its next event (a blink, an act); one out of sight, or in a window
//! nobody sees, asks for none. A list of
//! faces in one view is drawn again whenever one of them moves: a face whose pose did not change
//! keeps its built drawing, and only paints it. With reduced motion, the expressions are stills,
//! and a change jumps to the next, as everything in the window does.
//!
//! The face is drawn with GPUI's paths on a canvas: every outline a polygon, an eye's stroke its
//! outline grown with round joins, a glint fitted to what the lids leave of its eye.

mod acts;
mod geometry;
mod life;
mod model;
#[cfg(test)]
mod phone;
#[cfg(feature = "test-support")]
pub mod seen;
mod still;

pub use still::Still;

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::{
    AnyElement, App, AppContext as _, Bounds, ElementId, Entity, Hsla, InteractiveElement,
    IntoElement, ParentElement, PathBuilder, Pixels, Render, RenderOnce, Rgba, Styled,
    Subscription, Task, TestSupportExt, Window, canvas, div, point, px,
};

use crate::a11y::Told as _;
use life::{Drawing, Life, Rgb, Sketch, seed_of};
use model::EYE_INK;

/// The shape of a head.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Head {
    Squircle,
    Dome,
    Pill,
    Circle,
    /// A hexagon with soft corners.
    Hexagon,
    /// A rounded trapezoid.
    Tv,
    Bean,
    Egg,
    /// A capsule with ears.
    Eared,
    Cloud,
}

impl Head {
    pub const ALL: [Self; 10] = [
        Self::Squircle,
        Self::Dome,
        Self::Pill,
        Self::Circle,
        Self::Hexagon,
        Self::Tv,
        Self::Bean,
        Self::Egg,
        Self::Eared,
        Self::Cloud,
    ];

    /// The head's name, in lower case, as a bot's look keeps it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Squircle => "squircle",
            Self::Dome => "dome",
            Self::Pill => "pill",
            Self::Circle => "circle",
            Self::Hexagon => "hexagon",
            Self::Tv => "tv",
            Self::Bean => "bean",
            Self::Egg => "egg",
            Self::Eared => "eared",
            Self::Cloud => "cloud",
        }
    }
}

/// What a face says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Expression {
    /// At rest: lids at ease, the corners of its mouth just lifted.
    Awake,
    /// At rest for a while: the eyes closed, breathing now and then.
    Asleep,
    /// In its turn: it talks to itself.
    Busy,
    /// What it launched works: it watches something go by.
    Waiting,
    /// A message of it was not seen: it cannot keep still, then it is tired.
    Unread,
    /// Something waits for the user: wide eyes, the head tilted.
    Asking,
    /// Something broke: sad eyes, after a shake.
    Error,
    /// Its usage limit is reached: a frown, a huff now and then.
    Blocked,
    /// Getting ready: the eyes at two heights, hopping one after the other.
    Loading,
    /// Asleep, grey and dim, quite still.
    Offline,
    /// Something went well: happy eyes, after a hop. A reaction, never a state.
    Done,
}

impl Expression {
    pub const ALL: [Self; 11] = [
        Self::Awake,
        Self::Asleep,
        Self::Busy,
        Self::Waiting,
        Self::Unread,
        Self::Asking,
        Self::Error,
        Self::Blocked,
        Self::Loading,
        Self::Offline,
        Self::Done,
    ];

    /// The expression's name, in lower case.
    pub fn name(self) -> &'static str {
        match self {
            Self::Awake => "awake",
            Self::Asleep => "asleep",
            Self::Busy => "busy",
            Self::Waiting => "waiting",
            Self::Unread => "unread",
            Self::Asking => "asking",
            Self::Error => "error",
            Self::Blocked => "blocked",
            Self::Loading => "loading",
            Self::Offline => "offline",
            Self::Done => "done",
        }
    }

    /// The expression of this name ([`Expression::name`]). A machine of before 0.7.4 says
    /// `thinking` of a turn that thinks: a turn is busy.
    pub fn named(name: &str) -> Option<Self> {
        match name {
            "thinking" => Some(Self::Busy),
            _ => Self::ALL.into_iter().find(|e| e.name() == name),
        }
    }

    /// What the face says, read aloud.
    fn label(self) -> &'static str {
        match self {
            Self::Awake => "Awake",
            Self::Asleep => "Asleep",
            Self::Busy => "Busy",
            Self::Waiting => "Waiting for its sessions",
            Self::Unread => "Has a message for you",
            Self::Asking => "Asking a question",
            Self::Error => "Error",
            Self::Blocked => "Blocked",
            Self::Loading => "Loading",
            Self::Offline => "Offline",
            Self::Done => "Done",
        }
    }
}

/// Something of a bot's that went well ([`Expression::Done`]) or wrong ([`Expression::Error`]):
/// its face plays it once, over its state. `nth` tells it from the one before: a face first drawn
/// after it does not play it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reaction {
    pub kind: Expression,
    pub nth: u64,
}

/// The sizes of a face, each with its own tuning.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaceSize {
    /// 14 px, tuned as 16: an avatar beside a line of text (a bell's group, a session's row).
    Mini,
    /// 16 px: no glint.
    Tiny,
    /// 22 px, the main size: a row of a list.
    Small,
    /// 36 px, a bot's row of the sidebar (#2202): tuned between 22 and 40 px, with one glint.
    Row,
    /// 40 px: a second glint.
    Medium,
    /// 128 px: a page's header.
    Large,
}

impl FaceSize {
    /// The size of a face drawn `side` px: the slot's own (14, 16, 22, 36, 40), else the next
    /// one up.
    pub fn of_side(side: f32) -> Self {
        if side <= 14. {
            Self::Mini
        } else if side <= 16. {
            Self::Tiny
        } else if side <= 22. {
            Self::Small
        } else if side <= 36. {
            Self::Row
        } else if side <= 40. {
            Self::Medium
        } else {
            Self::Large
        }
    }

    fn side(self) -> f32 {
        match self {
            Self::Mini => 14.,
            Self::Tiny => 16.,
            Self::Small => 22.,
            Self::Row => 36.,
            Self::Medium => 40.,
            Self::Large => 128.,
        }
    }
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
/// drawings it built under `<id>-builds`, its head, by its place in [`Head::ALL`], under
/// `<id>-shape`, and what it shows, by its place in [`Expression::ALL`], under `<id>-shows`.
#[derive(Clone, IntoElement, PartialEq)]
pub struct Face {
    id: ElementId,
    head: Head,
    colour: Hsla,
    expression: Expression,
    size: FaceSize,
    mouth: bool,
    since: Option<u64>,
    reaction: Option<Reaction>,
}

impl Face {
    pub fn new(id: impl Into<ElementId>, head: Head, colour: Hsla, expression: Expression) -> Self {
        Self {
            id: id.into(),
            head,
            colour,
            expression,
            size: FaceSize::Small,
            mouth: false,
            since: None,
            reaction: None,
        }
    }

    /// With a mouth or without (the default). Turning it on or off morphs: it grows in and fades
    /// in, the eyes rising to make room.
    pub fn mouth(mut self, mouth: bool) -> Self {
        self.mouth = mouth;
        self
    }

    pub fn size(mut self, size: FaceSize) -> Self {
        self.size = size;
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

    /// The face as a view of its own, kept under its id: what it moves (a frame, the timer of a
    /// blink) redraws it alone. GPUI marks the views around a view it notifies dirty, and draws
    /// such a view, notified for nothing of its own, again from its last frame with the face
    /// built in its place (`gpui-fast`'s `splice`): the page around a face that lives is not
    /// built again while it does. A face drawn as an element instead asks the view it is drawn in
    /// for each frame, and the whole of that view is built again.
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

/// What a face remembers.
struct FaceState {
    /// Its time 0.
    epoch: Instant,
    /// What its blinks and life are drawn from: its whole id path.
    seed: u32,
    life: Life,
    /// Since when its expression is said to be what it is, as said and on its own clock.
    since: (Expression, Option<u64>, f64),
    /// The last reaction it was given.
    reacted: Option<u64>,
    /// When it was due to be drawn again: seen long after, it was out of sight meanwhile.
    due: f64,
    /// The drawing on screen and what it was built from: built again only when that changed.
    drawn: Option<(Sketch, Arc<Drawing>)>,
    /// How many drawings it built, for the tests.
    builds: u32,
    /// Draws it again when its window is seen again: it asks for nothing meanwhile.
    _seen: Subscription,
    /// The timer that wakes it for its next event, and when it is due.
    wake: Option<(f64, Task<()>)>,
}

fn rgb_of(colour: Hsla) -> Rgb {
    let c = Rgba::from(colour);
    [c.r, c.g, c.b].map(|v| f64::from(v) * 255.0)
}

/// The shade a face takes for a free colour (`#rrggbb`), in every theme: its hue kept, its
/// lightness held in the palette's band, so that its eyes and glints read on it.
pub fn free_shade(colour: Hsla) -> Hsla {
    hsla_of(model::free_shade(rgb_of(colour)), f64::from(colour.a))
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
        let (expression, head, size, mouth) = (self.expression, self.head, self.size, self.mouth);
        let (since, reaction) = (self.since, self.reaction);
        let rgb = rgb_of(self.colour);
        let key = ElementId::NamedChild(Arc::new(self.id.clone()), "face".into());
        let state = window.use_keyed_state(key.clone(), cx, move |window, _| {
            // The whole path of ids, as the keyed state has it, once: the same local id in two
            // rows of a list is two faces, which must not blink in step.
            let seed = window.with_global_id(key, |path, _| seed_of(&path.to_string()));
            // A first look is simply there, its mouth with it.
            let mut life = Life::new(seed, expression, head, rgb, size);
            life.set_mouth(mouth, 0.0, true);
            FaceState {
                epoch: now,
                seed,
                life,
                since: (expression, None, 0.0),
                // What came before it was drawn is not played again.
                reacted: reaction.map(|reaction| reaction.nth),
                due: 0.0,
                drawn: None,
                builds: 0,
                _seen: {
                    let view = window.current_view();
                    window.observe_window_visibility(move |shown, _, cx| {
                        if shown.is_visible() {
                            cx.notify(view);
                        }
                    })
                },
                wake: None,
            }
        });

        let (drawing, t, moving, next) = state.update(cx, |face, _| {
            let t = now.saturating_duration_since(face.epoch).as_secs_f64();
            if face.life.size() != size {
                face.life = Life::new(face.seed, expression, head, rgb, size);
                face.life.set_mouth(mouth, t, true);
                face.life.wake(t);
                face.drawn = None;
            }
            // What it missed out of sight is not played at once when it is seen again.
            if t > face.due + AWAY {
                face.life.wake(t);
            }
            if (face.since.0, face.since.1) != (expression, since) {
                let age = since.map_or(0.0, |since| {
                    flottille_core::store::now_ms().saturating_sub(since) as f64 / 1000.0
                });
                face.since = (expression, since, t - age);
            }
            // With reduced motion, what changes jumps: the new expression, head or colour is a
            // still at once.
            face.life.settle(t, reduce);
            face.life.say(expression, face.since.2, t, reduce);
            if let Some(Reaction { kind, nth }) = reaction
                && face.reacted.replace(nth) != Some(nth)
            {
                face.life.react(kind, t, reduce);
            }
            face.life.set_head(head, t, reduce);
            face.life.set_colour(rgb, t, reduce);
            face.life.set_mouth(mouth, t, reduce);

            // Every face of a list is drawn again whenever its view is (one face's blink, a
            // row's hover): its outlines are built again only when what they are built from
            // moved.
            let sketch = face.life.sketch(t, reduce);
            let drawing = match &face.drawn {
                Some((drawn, drawing)) if *drawn == sketch => drawing.clone(),
                _ => {
                    let drawing = Arc::new(face.life.build(&sketch));
                    face.builds += 1;
                    face.drawn = Some((sketch, drawing.clone()));
                    drawing
                }
            };
            #[cfg(feature = "test-support")]
            seen::note_face(
                &self.id,
                &seen::Notes {
                    progress: if reduce { 1.0 } else { face.life.progress(t) },
                    blink: drawing.blink,
                    tilt: drawing.tilt(),
                    mouth: drawing.mouth_alpha,
                    head: if reduce {
                        1.0
                    } else {
                        face.life.head_progress(t)
                    },
                    colour: hsla_of(drawing.rgb, drawing.alpha * f64::from(self.colour.a)),
                    builds: face.builds,
                    shape: Head::ALL.iter().position(|h| *h == head).unwrap_or(0),
                    shows: Expression::ALL
                        .iter()
                        .position(|e| *e == face.life.shows())
                        .unwrap_or(0),
                },
            );
            let moving = !reduce && face.life.moving(t);
            let next = (!moving).then(|| face.life.next_event(t, reduce)).flatten();
            face.due = if moving {
                t
            } else {
                next.unwrap_or(f64::INFINITY)
            };
            (drawing, t, moving, next)
        });

        let alpha = f64::from(self.colour.a);
        div()
            .id(self.id)
            .noted(expression.label())
            .flex_none()
            .size(px(size.side()))
            .child(
                canvas(
                    // One out of sight asks for nothing: what brings it back draws it again.
                    move |bounds, window, cx| {
                        let seen =
                            window.is_visible() && window.content_mask().bounds.intersects(&bounds);
                        if moving && seen {
                            window.request_animation_frame();
                        }
                        wake_for_event(&state, next.filter(|_| seen), t, window, cx);
                    },
                    move |bounds, (), window, _| {
                        paint(bounds, &drawing, alpha, window);
                    },
                )
                .size_full(),
            )
            .test_support()
    }
}

/// How long after it was due a face is seen again to have been out of sight.
const AWAY: f64 = 1.0;

/// A face at rest draws no frame: a timer redraws it when its next event (a blink, an act) is
/// due. A timer that has fired is forgotten, so a face it woke before its event (a rounding early) sets another, and nothing depends on the timer being exact.
fn wake_for_event(
    state: &gpui_kit::Entity<FaceState>,
    next: Option<f64>,
    t: f64,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(at) = next else {
        state.update(cx, |face, _| face.wake = None);
        return;
    };
    if state
        .read(cx)
        .wake
        .as_ref()
        .is_some_and(|(due, _)| *due == at)
    {
        return;
    }
    let view = window.current_view();
    let face = state.downgrade();
    // Whole nanoseconds, rounded up: never a timer of nothing that would wake the face at once.
    let delay = Duration::from_nanos(((at - t) * 1e9).ceil().max(1.0) as u64);
    let task = window.spawn(cx, async move |cx| {
        cx.background_executor().timer(delay).await;
        cx.update(|_, cx| {
            // This very task: detached, not dropped, which would cancel it as it runs.
            face.update(cx, |face, _| {
                if let Some((_, task)) = face.wake.take() {
                    task.detach();
                }
            })
            .ok();
            cx.notify(view);
        })
        .ok();
    });
    state.update(cx, |face, _| face.wake = Some((at, task)));
}

fn paint(bounds: Bounds<Pixels>, drawing: &Drawing, opacity: f64, window: &mut Window) {
    let alpha = drawing.alpha * opacity;
    if alpha <= 0.0 {
        return;
    }
    let side = f64::from(f32::from(bounds.size.width.min(bounds.size.height)));
    let [left, top, view] = model::VIEW;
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
    let fill = |outlines: &[&[model::P]], colour: Hsla, window: &mut Window| {
        let mut path = PathBuilder::fill();
        for points in outlines {
            path.add_polygon(&points.iter().map(|&p| at(p)).collect::<Vec<_>>(), true);
        }
        if let Ok(path) = path.build() {
            window.paint_path(path, colour);
        }
    };
    let white = [255.0; 3];
    fill(&drawing.ground(), hsla_of(drawing.rgb, alpha), window);
    for eye in &drawing.eyes {
        fill(&[eye], hsla_of(EYE_INK, alpha), window);
    }
    for (glint, share, _) in &drawing.glints {
        fill(&[glint], hsla_of(white, share * alpha), window);
    }
    if !drawing.mouth.is_empty() {
        let (ink, share) = drawing.mouth_ink();
        fill(&[&drawing.mouth], hsla_of(ink, share * alpha), window);
    }
}

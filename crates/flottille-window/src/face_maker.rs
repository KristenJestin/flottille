//! The maker of a bot's face (`docs/bots.md`, "New bot"): one grid of options a family, each
//! option the bot's own face with that option on it, a padlock a family, and "Surprise me", which
//! changes what is not locked. New bot and a bot's settings hold one under the look's preview.
//!
//! A family is a view of its own, so that a hover draws its grid again and nothing around it, and
//! its options are pictures kept until the face under them changes ([`Picture`]). Only the preview lives, and the temper under
//! the pointer, which shows its habits.
//!
//! What moves: the ring and the fill of the option chosen (`PANEL`), a hover (`HOVER`), the ring of
//! the keyboard (`HOVER`), the hat a role suggests, which slides to the first place while the others
//! make room, and its word (`PANEL`), the name beside a family's title, a padlock's shackle and
//! ground (`PANEL`), and a temper that wakes under the pointer (`HOVER`).

use std::hash::{BuildHasher as _, Hasher as _};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_design_system::TextStep;
use gpui_design_system::color::{hex, mix};
use gpui_design_system::motion::{HOVER, Motion, PANEL};
use gpui_design_system::{
    Button, Field, Swatches, Type as _, changing, fade, palette, presence, selectable, space,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Bounds, Context, ElementId, Entity, FocusHandle, Hsla,
    InteractiveElement, IntoElement, KeyDownEvent, ParentElement, PathBuilder, Pixels, Render,
    Role, ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled, Subscription, Task,
    TestSupportExt as _, Toggled, Window, canvas, div, point, px,
};

use crate::a11y::Told as _;
use crate::design::{self, Scale as _, radius};
use crate::face::{Expression, Face, Kept, Look, Part, Picture, Shuffle, Style, Top};
use crate::face_words::{self, piece, title};

/// The side of an option, that of its face, and that of an option in a narrow window.
const TILE: f32 = 60.;
const FACE: f32 = 48.;
const NARROW_TILE: f32 = 54.;
/// A window this narrow has the smaller options, and the preview over what is beside it.
const NARROW: f32 = 520.;
/// What the kit's wide dialog is, at most, what the window keeps around it, and what the dialog
/// puts around its body.
const DIALOG: f32 = 640.;
const MARGIN: f32 = 48.;
const AROUND: f32 = design::DIALOG_AROUND;
/// How long a colour being picked has not moved once it rests.
pub(crate) const RESTED: Duration = Duration::from_millis(80);
/// The side of a padlock, and of its drawing.
const LOCK: f32 = 28.;
const LOCK_GLYPH: f32 = 16.;
/// The line of a field's label, as the kit draws it.
const LINE: f32 = design::line_of(TextStep::Detail);
/// How far the shackle of an open one is lifted.
const LIFTED: f32 = 2.4;

/// Whether the window is narrow for the form.
pub(crate) fn narrow(window: &Window) -> bool {
    window.viewport_size().width < px(NARROW)
}

/// What a form keeps for its maker, beside the look being chosen.
pub struct Maker {
    pub surprise: Shuffle,
    /// The last surprise had nothing new to give.
    pub nothing_left: bool,
    /// The hat its role suggests, as it is written.
    pub hat: Option<Top>,
    /// The colour the options are drawn in while another is being picked, and what ends it.
    pub rests: Option<u32>,
    pub rested: Option<Task<()>>,
    /// What the dialog's body scrolls by, and where it goes.
    pub scroll: ScrollHandle,
    glide: Option<Glide>,
    /// The form is open, or still closing: nothing of it is built otherwise.
    pub drawn: bool,
}

impl Maker {
    pub fn new() -> Self {
        let chance = std::hash::RandomState::new().build_hasher().finish();
        Self {
            surprise: Shuffle::new(chance as u32),
            nothing_left: false,
            hat: None,
            rests: None,
            rested: None,
            scroll: ScrollHandle::new(),
            glide: None,
            drawn: false,
        }
    }

    /// Has the dialog's body go to `option` when it is not whole in sight. Whether it does.
    pub fn show(&mut self, option: Bounds<Pixels>, now: Instant, reduce: bool) -> bool {
        let (view, here) = (self.scroll.bounds(), self.scroll.offset().y);
        let first = view.top() - option.top() + space::LG;
        let last = view.bottom() - option.bottom() - space::LG;
        let by = px(0.).min(last).max(first);
        let to = (here + by).clamp(-self.scroll.max_offset().y.max(px(0.)), px(0.));
        if to == here {
            return false;
        }
        let mut motion = Motion::settled(0.0);
        motion.play(0.0, 1.0, Duration::ZERO, PANEL, now, reduce);
        self.glide = Some(Glide {
            motion,
            from: here,
            at: here,
            to,
        });
        true
    }

    /// Moves the body on to where it goes, as the form is drawn. A scroll of the user's stops it.
    pub(crate) fn glide(&mut self, window: &Window, cx: &App) {
        let Some(glide) = &mut self.glide else {
            return;
        };
        let here = self.scroll.offset();
        if (here.y - glide.at).abs() > px(1.) {
            self.glide = None;
            return;
        }
        let now = cx.background_executor().now();
        glide.at = glide.from + (glide.to - glide.from) * glide.motion.value(now);
        self.scroll.set_offset(point(here.x, glide.at));
        if glide.motion.is_running(now) {
            window.request_animation_frame();
        } else {
            self.glide = None;
        }
    }
}

/// The dialog's body on its way to an option.
struct Glide {
    motion: Motion,
    from: Pixels,
    /// Where it last put the body: anywhere else, the user scrolled.
    at: Pixels,
    to: Pixels,
}

impl Default for Maker {
    fn default() -> Self {
        Self::new()
    }
}

/// What the user does in the grids.
#[derive(Clone, Copy, Debug)]
pub enum Act {
    Choose(Part, usize),
    /// The option the keys chose is there: it is brought in sight.
    Show(Bounds<Pixels>),
    /// The free colour it holds, chosen again.
    Free,
    /// A free colour picked.
    Picked(Hsla),
    /// Its padlock pressed.
    Turn(Part),
}

type OnAct = Rc<dyn Fn(Act, &mut App)>;

/// A free colour, as the form holds it: the one picked, and whether it is the one chosen.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Free {
    pub colour: Option<Hsla>,
    pub chosen: bool,
}

/// What a family is drawn from: it is drawn again only when some of it changes.
#[derive(Clone, PartialEq)]
struct Props {
    scope: SharedString,
    part: Part,
    ground: Look,
    chosen: Option<usize>,
    hat: Option<Top>,
    locked: bool,
    free: Free,
    columns: usize,
    tile: f32,
}

/// The face being made, as a form holds it.
pub(crate) struct Being {
    pub look: Look,
    /// The colour its options stay in while another is being picked.
    pub rests: Option<u32>,
    pub locked: Kept,
    pub free: Free,
    /// The hat its role suggests.
    pub hat: Option<Top>,
}

/// The families of the face `being` of the form `scope`, one a line.
pub(crate) fn families(
    scope: &str,
    being: Being,
    on_act: impl Fn(Act, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) -> Vec<AnyElement> {
    let on_act: OnAct = Rc::new(on_act);
    let Being {
        look,
        rests,
        locked,
        free,
        hat,
    } = being;
    let tile = if narrow(window) { NARROW_TILE } else { TILE };
    let width = f32::from(window.viewport_size().width);
    let body = (width - MARGIN).min(DIALOG) - AROUND;
    let gap = f32::from(space::XS);
    let columns = ((body + gap) / (tile + gap)).floor().max(1.) as usize;
    let mut drawn = Vec::new();
    for family in Part::ALL {
        let props = Props {
            scope: scope.to_owned().into(),
            part: family,
            ground: family.ground(Look {
                colour: rests.unwrap_or(look.colour),
                ..look
            }),
            chosen: family
                .chosen(&look)
                .filter(|_| family != Part::Colour || !free.chosen),
            hat: hat.filter(|_| family == Part::Top),
            locked: locked.has(family),
            free: match family {
                Part::Colour => free,
                _ => Free::default(),
            },
            columns,
            tile,
        };
        drawn.push(FamilyView::entity(props, &on_act, window, cx).into_any_element());
    }
    drawn
}

/// The hat that is the piece `at` of `part`, when it is one.
fn hat_at(part: Part, at: usize) -> Option<Top> {
    let mut style = Style::default();
    if part == Part::Top {
        style.wear(part.key(), part.pieces()[at]);
    }
    Some(style.top).filter(|top| top.is_new_hat())
}

/// A family: its title, the name of the option chosen or pointed at, its padlock and its grid.
struct FamilyView {
    props: Props,
    on_act: OnAct,
    focus: FocusHandle,
    /// The option under the pointer.
    pointed: Option<usize>,
    /// The keys just chose: where it is drawn is told once.
    follows: bool,
    order: Vec<usize>,
    /// Where each option was before the order changed, and how far it is from there.
    before: Vec<usize>,
    slide: Motion,
    _focused: [Subscription; 2],
}

impl FamilyView {
    /// The view of a part, kept while it is drawn, as a face's is ([`Face::entity`]).
    fn entity(props: Props, on_act: &OnAct, window: &mut Window, cx: &mut App) -> Entity<Self> {
        let key = format!("{}-face-{}-view", props.scope, props.part.key());
        window.with_global_id(ElementId::Name(key.into()), |id, window| {
            window.with_element_state(id, |kept: Option<Entity<Self>>, window| {
                let view = match kept {
                    Some(view) => {
                        if view.read(cx).props != props {
                            view.update(cx, |view, cx| view.set(props, cx));
                        }
                        view
                    }
                    None => {
                        let on_act = on_act.clone();
                        cx.new(|cx| {
                            // One stop of the Tab key: the arrows go through it.
                            let focus = cx.focus_handle().tab_stop(true);
                            let order = props.part.order(props.hat);
                            Self {
                                _focused: [
                                    cx.on_focus(&focus, window, |_, _, cx| cx.notify()),
                                    cx.on_blur(&focus, window, |_, _, cx| cx.notify()),
                                ],
                                before: Vec::new(),
                                slide: Motion::settled(1.0),
                                pointed: None,
                                follows: false,
                                props,
                                on_act,
                                focus,
                                order,
                            }
                        })
                    }
                };
                (view.clone(), view)
            })
        })
    }

    fn set(&mut self, props: Props, cx: &mut Context<Self>) {
        let order = props.part.order(props.hat);
        if order != self.order {
            self.before = vec![0; order.len()];
            for (place, at) in self.order.iter().enumerate() {
                self.before[*at] = place;
            }
            self.order = order;
            let now = cx.background_executor().now();
            let reduce = cx.reduce_motion();
            self.slide
                .play(0.0, 1.0, Duration::ZERO, PANEL, now, reduce);
        }
        self.props = props;
        cx.notify();
    }

    /// The arrows go through the options and choose, as in a group of radio buttons.
    fn key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        if event.keystroke.modifiers.modified() {
            return;
        }
        let (last, columns) = (self.order.len() - 1, self.props.columns);
        let at = self
            .props
            .chosen
            .and_then(|chosen| self.order.iter().position(|at| *at == chosen));
        let to = match (event.keystroke.key.as_str(), at) {
            ("home", _) | ("right" | "down" | "up", None) => 0,
            ("end", _) | ("left", None) => last,
            ("right", Some(at)) => (at + 1) % (last + 1),
            ("left", Some(at)) => at.checked_sub(1).unwrap_or(last),
            ("down", Some(at)) if at + columns <= last => at + columns,
            ("up", Some(at)) if at >= columns => at - columns,
            ("down" | "up", Some(at)) => at,
            _ => return,
        };
        cx.stop_propagation();
        if Some(to) != at {
            self.follows = true;
            (self.on_act)(Act::Choose(self.props.part, self.order[to]), cx);
        }
    }

    /// The face of an option: a picture, or the temper itself while it is looked at.
    fn face(
        &self,
        id: &str,
        at: usize,
        looked_at: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let Props { part, ground, .. } = self.props;
        let look = part.given(ground, at);
        let picture = Picture::entity(
            ElementId::Name(format!("{id}-face").into()),
            look,
            FACE,
            window,
            cx,
        );
        if part != Part::Temper {
            return picture.into_any_element();
        }
        let lives = fade(
            SharedString::from(format!("{id}-lives")),
            looked_at,
            HOVER,
            window,
            cx,
        );
        let alive = (lives > 0.0).then(|| {
            let face = Face::new(
                SharedString::from(format!("{id}-live")),
                look.head,
                hex(look.colour),
                Expression::Awake,
            );
            face.side(FACE)
                .mouth(look.mouth)
                .style(look.style)
                .eager()
                .view(window, cx)
        });
        div()
            .relative()
            .child(div().opacity(1.0 - lives).child(picture))
            .children(alive.map(|face| div().absolute().inset_0().opacity(lives).child(face)))
            .into_any_element()
    }

    /// The padlock: the kit's icon button, its glyph drawn over it so that its shackle lifts.
    fn padlock(&self, id: SharedString, window: &mut Window, cx: &mut App) -> AnyElement {
        let Props { part, locked, .. } = self.props;
        let p = palette(cx);
        let shut = fade(
            SharedString::from(format!("{id}-shut")),
            locked,
            PANEL,
            window,
            cx,
        );
        // Its accessible name too, which says whose it is.
        let tip = match locked {
            true => "locked: “Surprise me” keeps it",
            false => "open: “Surprise me” may change it",
        };
        let tip = format!("{}, {tip}", title(part));
        let on_act = self.on_act.clone();
        let ink = mix(p.mute, p.text, shut);
        let shackle = canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                let at =
                    |x: f32, y: f32| bounds.origin + point(px(x), px(y - LIFTED * (1.0 - shut)));
                let mut path = PathBuilder::stroke(px(1.5));
                path.move_to(at(5., 10.));
                path.line_to(at(5., 5.));
                path.arc_to(point(px(3.), px(3.)), px(0.), false, true, at(11., 5.));
                path.line_to(at(11., 7.2));
                if let Ok(path) = path.build() {
                    window.paint_path(path, ink);
                }
            },
        );
        let glyph = div()
            .absolute()
            .top(px((LOCK - LOCK_GLYPH) / 2.))
            .left(px((LOCK - LOCK_GLYPH) / 2.))
            .size(px(LOCK_GLYPH))
            .child(shackle.absolute().size_full())
            .child(
                div()
                    .absolute()
                    .left(px(2.25))
                    .top(px(6.5))
                    .w(px(11.5))
                    .h(px(8.3))
                    .rounded(px(2.5))
                    .border(px(1.5))
                    .border_color(ink)
                    .bg(mix(p.card, ink, shut)),
            );
        div()
            .relative()
            .flex_none()
            .size(px(LOCK))
            .rounded(radius::CONTROL)
            .border_1()
            .border_color(mix(Hsla::transparent_black(), p.line2, shut))
            .bg(mix(Hsla::transparent_black(), p.sel, shut))
            .child(
                div().absolute().top(px(-1.)).left(px(-1.)).child(
                    Button::icon(id, crate::glyphs::BLANK, tip)
                        .on_click(move |_, _, cx| on_act(Act::Turn(part), cx)),
                ),
            )
            .child(glyph)
            .into_any_element()
    }

    /// An option of the grid.
    fn option(
        &mut self,
        at: usize,
        (name, label): (&'static str, &'static str),
        lit: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        let Props {
            part,
            chosen,
            hat,
            tile,
            ..
        } = self.props;
        let on = chosen == Some(at);
        // Where the keyboard is: the option chosen, the first while none is.
        let holds = on || (chosen.is_none() && self.order[0] == at);
        let id = format!("{}-face-{}-{name}", self.props.scope, part.key());
        let looked_at = self.pointed == Some(at) || (on && lit > 0.0);
        let face = self.face(&id, at, looked_at, window, cx);
        let is_hat = hat_at(part, at).is_some();
        let hint = is_hat.then(|| {
            let suggested = hat == hat_at(part, at);
            let hint = SharedString::from(format!("{id}-hint"));
            (
                suggested,
                fade(hint.clone(), suggested, PANEL, window, cx),
                hint,
            )
        });
        let suggested = hint.as_ref().is_some_and(|(suggested, ..)| *suggested);
        let mut option = div()
            .id(SharedString::from(id.clone()))
            .relative()
            .size(px(tile))
            .flex()
            .items_center()
            .justify_center()
            .rounded(radius::CARD)
            .border_2()
            .child(face);
        if !on {
            let on_act = self.on_act.clone();
            option = option
                .cursor_pointer()
                .presses(move |_, _, cx| on_act(Act::Choose(part, at), cx));
        }
        let option = option
            .role(Role::RadioButton)
            .aria_label(label)
            .aria_selected(on)
            .aria_toggled(if on { Toggled::True } else { Toggled::False })
            .when(suggested, |d| d.aria_description("Suggested"))
            // The first, for a reader, while none is chosen. Only in the group the keyboard is in:
            // a window has one, and the focus may be on the dialog around every group.
            .when(holds && self.focus.is_focused(window), |d| {
                d.aria_active_descendant()
            });
        let option = selectable(option, on, move |option, hover, on| {
            option
                .bg(mix(mix(p.bg, p.hover, hover), p.sel, on))
                .border_color(mix(Hsla::transparent_black(), p.acc, on))
        });
        let ring = (holds && lit > 0.0).then(|| {
            div()
                .absolute()
                .inset(px(-3.))
                .rounded(radius::CARD + px(3.))
                .border(px(1.5))
                .border_color(p.text.opacity(lit))
        });
        let hint = hint
            .filter(|(_, shown, _)| *shown > 0.0)
            .map(|(_, shown, id)| {
                div()
                    .absolute()
                    .left(px(-10.))
                    .right(px(-10.))
                    .bottom(px(-8. - 3. * (1.0 - shown)))
                    .opacity(shown)
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .id(id)
                            .noted("Suggested")
                            .px(space::XS)
                            .rounded(radius::CONTROL)
                            .bg(p.acc)
                            .text_color(p.on_acc)
                            .text_small()
                            .semibold()
                            .whitespace_nowrap()
                            .flex_none()
                            .child("Suggested")
                            .test_support(),
                    )
            });
        // The keys leave the focus on the grid: the dialog is told where the option is.
        let shown = (on && std::mem::take(&mut self.follows)).then(|| {
            let on_act = self.on_act.clone();
            canvas(
                move |bounds, _, cx| cx.defer(move |cx| on_act(Act::Show(bounds), cx)),
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0()
        });
        let (dx, dy) = self.away(at, cx);
        div()
            .id(SharedString::from(format!("{id}-at")))
            .relative()
            .flex_none()
            .left(px(dx))
            .top(px(dy))
            .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                let pointed = match over {
                    true => Some(at),
                    // The next one is entered before or after this one is left.
                    false => this.pointed.filter(|pointed| *pointed != at),
                };
                if this.pointed != pointed {
                    this.pointed = pointed;
                    cx.notify();
                }
            }))
            .child(option)
            .children(shown)
            .children(ring)
            .children(hint)
            .into_any_element()
    }

    /// How far the option `at` is drawn from its place, while the order changes.
    fn away(&self, at: usize, cx: &App) -> (f32, f32) {
        let left = 1.0 - self.slide.value(cx.background_executor().now());
        let (Some(was), Some(is)) = (
            self.before.get(at),
            self.order.iter().position(|option| *option == at),
        ) else {
            return (0., 0.);
        };
        let Props { columns, tile, .. } = self.props;
        let by = |was: usize, is: usize, gap| (was as f32 - is as f32) * (tile + f32::from(gap));
        (
            by(was % columns, is % columns, space::XS) * left,
            by(was / columns, is / columns, space::SM) * left,
        )
    }
}

impl Render for FamilyView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(feature = "test-support")]
        crate::face::seen::note_family();
        let p = palette(cx);
        let Props {
            scope,
            part,
            chosen,
            free,
            columns,
            tile,
            ..
        } = self.props.clone();
        let key = part.key();
        let id = |of: &str| SharedString::from(format!("{scope}-face-{key}-{of}"));
        if self.slide.is_running(cx.background_executor().now()) {
            window.request_animation_frame();
        }
        let lit = self.focus.is_focused(window) && window.last_input_was_keyboard();
        let lit = fade(id("lit"), lit, HOVER, window, cx);
        let options: Vec<_> = (part.pieces().into_iter())
            .map(|name| (name, piece(part, name)))
            .collect();
        // The name of what is pointed at, else of what is chosen.
        let said: SharedString = match self.pointed.or(chosen) {
            Some(at) => options[at].1.into(),
            None if free.chosen => "Custom".into(),
            None => "".into(),
        };
        let said_id = id("said");
        let said = changing(id("saying"), said, move |said| {
            div()
                .id(said_id)
                .noted(said.clone())
                .text_detail()
                .text_color(p.mute)
                .child(said)
                .test_support()
                .into_any_element()
        });
        let padlock = self.padlock(id("lock"), window, cx);
        let tiles: Vec<AnyElement> = self
            .order
            .clone()
            .into_iter()
            .map(|at| self.option(at, options[at], lit, window, cx))
            .collect();
        let width = columns as f32 * (tile + f32::from(space::XS)) - f32::from(space::XS);
        let grid = div()
            .id(id("grid"))
            .role(Role::RadioGroup)
            .aria_label(title(part))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| this.key(event, cx)))
            .max_w(px(width))
            .flex()
            .flex_wrap()
            .gap_x(space::XS)
            // Room for a hat's word, which hangs under it, and the same in every grid.
            .gap_y(space::SM)
            .children(tiles)
            .test_support()
            // After `test_support`, which tells a test only of a focus given from there on.
            .track_focus(&self.focus);
        // Any colour, after the palette's.
        let custom = (part == Part::Colour).then(|| {
            let (chooses, picks) = (self.on_act.clone(), self.on_act.clone());
            div()
                .id(id("any"))
                .noted("Custom")
                .flex()
                .items_center()
                .gap(space::XS)
                .text_detail()
                .text_color(p.mute)
                .child("Custom")
                .child(
                    Swatches::new(
                        SharedString::from(format!("{scope}-face-colour")),
                        "Any other colour",
                    )
                    .chosen(usize::from(!free.chosen))
                    .on_choose(move |_, _, cx| chooses(Act::Free, cx))
                    .custom(free.colour, move |colour, _, cx| {
                        picks(Act::Picked(colour), cx)
                    }),
                )
        });
        let control = div()
            .pt(space::XS)
            .flex()
            .flex_wrap()
            .items_center()
            .gap(space::XS)
            .child(grid)
            .children(custom);
        // The name comes after the title, which the field draws: the same one, unseen, keeps its room.
        let name = div()
            .absolute()
            // The padlock's line is taller than the title's, which is in its middle.
            .top(px((LOCK - LINE) / 2.))
            .left_0()
            .flex()
            .gap(space::SM)
            .text_detail()
            .child(div().medium().opacity(0.).child(title(part)))
            .child(said);
        // The kit's field brings the grid in sight as the Tab key comes to it.
        div()
            .relative()
            .child(
                Field::new(id("family"), title(part), control).trailing(
                    // On a line of the title's, as the field sets what trails its label.
                    div()
                        .flex()
                        .items_center()
                        .text_detail()
                        .child("\u{200b}")
                        .child(padlock),
                ),
            )
            .child(name)
    }
}

/// "Surprise me", what it keeps, and that nothing new is left when it is so.
pub(crate) fn surprise(
    scope: &str,
    locked: Kept,
    nothing_left: bool,
    on_press: impl Fn(&mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let p = palette(cx);
    let line = move |id: SharedString, text: SharedString, ink: Hsla| {
        div()
            .id(id)
            .reads(text.clone())
            .text_detail()
            .text_color(ink)
            .child(text)
            .test_support()
    };
    let keeps = SharedString::from(format!("{scope}-face-keeps"));
    let said = changing(
        SharedString::from(format!("{scope}-face-keeping")),
        face_words::keeps(locked),
        move |said| line(keeps, said, p.mute).into_any_element(),
    );
    div()
        .id(SharedString::from(format!("{scope}-face")))
        .reads("The bot's face")
        .flex()
        .flex_col()
        .child(
            div().flex().child(
                Button::secondary(format!("{scope}-face-surprise"), "Surprise me")
                    .on_click(move |_, _, cx| on_press(cx)),
            ),
        )
        .child(div().pt(space::SM).child(said))
        .child(
            presence(
                SharedString::from(format!("{scope}-face-nothing-left-block")),
                nothing_left,
                line(
                    format!("{scope}-face-nothing-left").into(),
                    face_words::nothing_left().into(),
                    p.wait_ink(),
                ),
            )
            .space(space::XS),
        )
        .test_support()
        .into_any_element()
}

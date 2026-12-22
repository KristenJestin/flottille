//! How the page's column shares its height with the card of an ask (#2235). GPUI lays a column out
//! in one pass, where a card that takes "what the conversation can give" would have to know its
//! own height first. These elements lay the card out before what is above it, **in the same
//! frame**, with the room the page has: no height is kept from one frame to the next, so nothing
//! can correct itself for ever.
//!
//! - [`Stage`] is the column between the page's header and its composer: the card at its bottom,
//!   the conversation in what is left. What it lays out so is drawn again by the view that holds
//!   it: that view is a small one (`ask_dock.rs`, `Talk`), not the page;
//! - [`Dock`] is the card with the steps above it, going down into the composer as it leaves;
//! - [`Sheet`] is the inside of the card: its header, its questions, which scroll once the room is
//!   short, and its footer. The one easing of the card's height is here.

use std::cell::Cell;
use std::rc::Rc;

use gpui_design_system::motion::{Motion, PANEL};
use gpui_kit::base::input::TextareaState;
use gpui_kit::{
    AnyElement, App, AvailableSpace, Bounds, ContentMask, Element, ElementId, Entity,
    GlobalElementId, InspectorElementId, IntoElement, LayoutId, Pixels, ScrollHandle, Size, Style,
    Window, point, px, relative, size,
};

use crate::ask_dock::AskDock;

/// What the conversation keeps while an ask waits: past it, the questions of the card scroll.
pub const CONVERSATION: Pixels = px(160.);
/// The least height the questions keep when the conversation has no more to give: about one option.
const LEAST: Pixels = px(72.);
/// What stays in sight around what has the focus, as tall as the fade of the scroll's edge.
const AROUND: Pixels = px(16.);

/// What a card may take of the page.
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Room {
    pub width: Pixels,
    /// The height that leaves the conversation its own.
    pub height: Pixels,
    /// All there is, the conversation's included.
    pub whole: Pixels,
}

impl Room {
    /// The room left under what is `height` tall.
    pub fn less(self, height: Pixels) -> Self {
        Self {
            height: (self.height - height).max(px(0.)),
            whole: (self.whole - height).max(px(0.)),
            ..self
        }
    }
}

/// An element made for the room it is given.
pub type Fitted = Box<dyn FnOnce(Room) -> AnyElement>;

/// An element made for the most height it may take.
pub type Capped = Box<dyn FnOnce(Pixels) -> AnyElement>;

/// Lays `element`, which fills its width, out at `width`, as tall as it is.
fn natural(element: &mut AnyElement, width: Pixels, window: &mut Window, cx: &mut App) -> Pixels {
    let space = size(AvailableSpace::Definite(width), AvailableSpace::MinContent);
    element.layout_as_root(space, window, cx).height
}

/// The style of an element as wide as its parent and `height` tall.
fn tall(height: Pixels) -> Style {
    let mut style = Style {
        flex_shrink: 0.,
        ..Style::default()
    };
    style.size.width = relative(1.).into();
    style.size.height = height.into();
    style
}

/// `bounds` from `top` to `bottom`, as a clip.
fn clip(bounds: Bounds<Pixels>, top: Pixels, bottom: Pixels) -> Option<ContentMask<Pixels>> {
    Some(ContentMask {
        bounds: Bounds::new(
            point(bounds.left(), top),
            size(bounds.size.width, (bottom - top).max(px(0.))),
        ),
    })
}

/// The column between the page's header and its composer: `conversation` in the height the dock
/// and `lines` (what stands between the two) leave.
pub struct Stage {
    conversation: AnyElement,
    lines: AnyElement,
    dock: Entity<AskDock>,
    /// The widest the dock gets, in the middle of the column.
    widest: Pixels,
}

impl Stage {
    pub fn new(
        conversation: impl IntoElement,
        lines: impl IntoElement,
        dock: Entity<AskDock>,
        widest: Pixels,
    ) -> Self {
        Self {
            conversation: conversation.into_any_element(),
            lines: lines.into_any_element(),
            dock,
            widest,
        }
    }
}

impl IntoElement for Stage {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for Stage {
    type RequestLayoutState = ();
    type PrepaintState = AnyElement;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = tall(px(0.));
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let Size { width, height } = bounds.size;
        let whole = (height - natural(&mut self.lines, width, window, cx)).max(px(0.));
        let room = Room {
            width: width.min(self.widest),
            height: (whole - CONVERSATION).max(px(0.)),
            whole,
        };
        // Written only when it changes: a dock that has the room it had is not drawn again.
        if self.dock.read(cx).room() != room {
            self.dock.update(cx, |dock, _| dock.set_room(room));
        }
        let mut dock = self.dock.clone().into_any_element();
        let docked = natural(&mut dock, room.width, window, cx);
        let left = (whole - docked).max(px(0.));
        let space = size(width, left).map(AvailableSpace::Definite);
        self.conversation.layout_as_root(space, window, cx);
        let mask = clip(bounds, bounds.top(), bounds.bottom());
        window.with_content_mask(mask, |window| {
            self.conversation.prepaint_at(bounds.origin, window, cx);
            let lines = point(bounds.left(), bounds.top() + left);
            self.lines.prepaint_at(lines, window, cx);
            let at = point(
                bounds.left() + (width - room.width) / 2.,
                bounds.bottom() - docked,
            );
            dock.prepaint_at(at, window, cx);
        });
        dock
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        dock: &mut AnyElement,
        window: &mut Window,
        cx: &mut App,
    ) {
        let mask = clip(bounds, bounds.top(), bounds.bottom());
        window.with_content_mask(mask, |window| {
            self.conversation.paint(window, cx);
            self.lines.paint(window, cx);
            dock.paint(window, cx);
        });
    }
}

/// The card with what stays in sight above it (how many asks wait, the steps), `apart` from the
/// composer. Leaving, it goes down into the composer, `open` from 1 to 0.
pub struct Dock {
    pub above: AnyElement,
    /// The steps, how far they are unfolded, and how much of their height the card leaves them:
    /// all of it while the card has steps. None when none show.
    pub steps: Option<(AnyElement, f32, f32)>,
    pub card: Option<Fitted>,
    pub room: Room,
    pub open: f32,
    pub apart: Pixels,
}

/// A [`Dock`] laid out: its card, where the steps and it begin and how much of it is in sight.
pub struct Docked {
    card: AnyElement,
    steps: Pixels,
    top: Pixels,
    seen: Pixels,
}

impl IntoElement for Dock {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for Dock {
    type RequestLayoutState = Option<Docked>;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Option<Docked>) {
        let width = self.room.width;
        let above = natural(&mut self.above, width, window, cx);
        // As the card folds or unfolds, it has the room its steps leave once unfolded: were it
        // theirs as they unfold, the header would go up and down by two movements.
        let (steps, shown) = match &mut self.steps {
            Some((steps, open, left)) => {
                let height = natural(steps, width, window, cx);
                (height * *left, window.pixel_snap(height * *open))
            }
            None => (px(0.), px(0.)),
        };
        let top = above + shown;
        let docked = self.card.take().map(|card| {
            let mut card = card(self.room.less(above + steps + self.apart));
            let height = natural(&mut card, width, window, cx) + self.apart;
            Docked {
                card,
                steps: above,
                top,
                seen: window.pixel_snap(height * self.open),
            }
        });
        let height = top + docked.as_ref().map_or(px(0.), |docked| docked.seen);
        (window.request_layout(tall(height), [], cx), docked)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        docked: &mut Option<Docked>,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.above.prepaint_at(bounds.origin, window, cx);
        if let Some(docked) = docked {
            let at = point(bounds.left(), bounds.top() + docked.top);
            if let Some((steps, ..)) = &mut self.steps {
                let from = point(bounds.left(), bounds.top() + docked.steps);
                window.with_content_mask(clip(bounds, from.y, at.y), |window| {
                    steps.prepaint_at(from, window, cx);
                });
            }
            let mask = clip(bounds, at.y, bounds.bottom() - self.apart);
            window.with_content_mask(mask, |window| {
                docked.card.prepaint_at(at, window, cx);
            });
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        docked: &mut Option<Docked>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.above.paint(window, cx);
        if let Some(docked) = docked {
            let top = bounds.top() + docked.top;
            if let Some((steps, ..)) = &mut self.steps {
                let mask = clip(bounds, bounds.top() + docked.steps, top);
                window.with_content_mask(mask, |window| steps.paint(window, cx));
            }
            let mask = clip(bounds, top, bounds.bottom() - self.apart);
            window.with_content_mask(mask, |window| docked.card.paint(window, cx));
        }
    }
}

/// The height of a card's body (its questions and its footer), as it goes from one content to
/// another: the next question, the card of the next ask.
#[derive(Clone)]
pub struct Growth {
    from: Pixels,
    motion: Motion,
    /// The body as the last frame drew it, unfolded and as it was: what the next change starts
    /// from, and nothing else.
    unfolded: Rc<Cell<Option<Pixels>>>,
    drawn: Rc<Cell<Option<Pixels>>>,
}

impl Default for Growth {
    fn default() -> Self {
        Self {
            from: px(0.),
            motion: Motion::settled(1.),
            unfolded: Rc::default(),
            drawn: Rc::default(),
        }
    }
}

impl Growth {
    /// The body as it is drawn, nothing for a folded card; none before it is.
    pub fn drawn(&self) -> Option<Pixels> {
        self.drawn.get()
    }

    /// The content changes now: the body goes to its new height from the one it has.
    pub fn change(&mut self, cx: &App) {
        if let Some(from) = self.unfolded.get() {
            self.change_from(from, cx);
        }
    }

    /// The content comes in the place of another, `from` tall.
    pub fn change_from(&mut self, from: Pixels, cx: &App) {
        self.from = from;
        let now = cx.background_executor().now();
        let reduce = cx.reduce_motion();
        self.motion
            .play(0., 1., Default::default(), PANEL, now, reduce);
    }

    fn at(&self, height: Pixels, window: &mut Window, cx: &App) -> Pixels {
        let now = cx.background_executor().now();
        if self.motion.is_running(now) {
            window.request_animation_frame();
        }
        self.from + (height - self.from) * self.motion.value(now)
    }
}

/// Where the questions are scrolled, and what brings what has the focus into sight.
#[derive(Clone, Default)]
pub struct Sight {
    pub scroll: ScrollHandle,
    /// What has the focus, as it was drawn.
    focused: Rc<Cell<Option<Focused>>>,
    /// Where it was in the content, how tall the scroll was and how far it could go: the scroll
    /// follows once one of them changes, and leaves the user's own scroll alone.
    followed: Rc<Cell<Option<[Pixels; 6]>>>,
    glide: Rc<Cell<Option<Motion>>>,
    /// Where the content is: as the last frame drew it, then as each turn of the wheel moves it.
    at: Rc<Cell<Pixels>>,
}

impl Sight {
    /// Another content: from its top.
    pub fn reset(&self) {
        self.scroll.set_offset(point(px(0.), px(0.)));
        self.at.set(px(0.));
        self.followed.set(None);
        self.glide.take();
    }

    /// `element`, brought into sight whole when it, or what is in it, has the focus.
    pub fn keep(&self, element: impl IntoElement) -> Kept {
        Kept {
            element: element.into_any_element(),
            field: None,
            focused: self.focused.clone(),
        }
    }

    /// [`keep`](Self::keep) for an element that holds `field`: one too tall for the scroll is
    /// followed by its caret.
    pub fn keep_field(&self, element: impl IntoElement, field: &Entity<TextareaState>) -> Kept {
        Kept {
            field: Some(field.clone()),
            ..self.keep(element)
        }
    }

    /// The user writes: what has the focus comes back into sight, wherever they scrolled.
    pub fn seek(&self) {
        self.followed.set(None);
    }

    /// The user turns the wheel by `by` over the card, the scroll itself under the pointer or not
    /// (`inside`). Whether the content could go that way: when it could not, the wheel is for what
    /// is behind.
    pub fn wheel(&self, by: Pixels, inside: bool) -> bool {
        self.glide.take();
        let (at, last) = (self.at.get(), -self.scroll.max_offset().y);
        let goes = if by < px(0.) {
            at > last + px(0.5)
        } else {
            at < px(-0.5)
        };
        let to = if goes { at + by } else { at };
        let to = to.clamp(last.min(px(0.)), px(0.));
        // Turned again before the next frame, it goes on from there.
        self.at.set(to);
        // The scroll under the pointer has moved by itself.
        if !goes || !inside {
            self.scroll.set_offset(point(px(0.), to));
        }
        goes
    }

    /// The step of the glide under way, before the content is laid out.
    fn step(&self, window: &mut Window, cx: &App) {
        let Some(motion) = self.glide.get() else {
            return;
        };
        let now = cx.background_executor().now();
        self.scroll.set_offset(point(px(0.), px(motion.value(now))));
        if motion.is_running(now) {
            window.request_animation_frame();
        } else {
            self.glide.take();
        }
    }

    /// Once the content is drawn: what has the focus is whole in sight, or the scroll goes there.
    fn follow(&self, window: &mut Window, cx: &App) {
        let at = self.scroll.offset().y;
        self.at.set(at);
        let Some(focused) = self.focused.get() else {
            self.followed.set(None);
            return;
        };
        let area = self.scroll.bounds();
        let inside = |(top, bottom)| (top - area.top() - at, bottom - area.top() - at);
        let (whole, caret) = (inside(focused.whole), inside(focused.caret));
        let (height, last) = (area.size.height, self.scroll.max_offset().y);
        let now_at = [whole.0, whole.1, caret.0, caret.1, height, last];
        if self.followed.get().is_some_and(|before| {
            before
                .iter()
                .zip(now_at)
                .all(|(before, now)| (*before - now).abs() < px(0.5))
        }) {
            return;
        }
        self.followed.set(Some(now_at));
        // All of it, or the line of the caret when the scroll cannot hold it.
        let (top, bottom) = match whole.1 - whole.0 + AROUND * 2. <= height {
            true => whole,
            false => caret,
        };
        let to = at
            .max(AROUND - top)
            .min(height - AROUND - bottom)
            .clamp(-last.max(px(0.)), px(0.));
        let going = self
            .glide
            .get()
            .map_or(f32::from(at), |motion| motion.target());
        if (f32::from(to) - going).abs() >= 0.5 {
            let mut motion = Motion::settled(at.into());
            let now = cx.background_executor().now();
            motion.animate(to.into(), PANEL, now, cx.reduce_motion());
            self.glide.set(Some(motion));
            window.request_animation_frame();
        }
    }
}

/// An element the scroll keeps in sight: see [`Sight::keep`].
pub struct Kept {
    element: AnyElement,
    field: Option<Entity<TextareaState>>,
    focused: Rc<Cell<Option<Focused>>>,
}

/// The top and the bottom of an element that has the focus, and of the line of its caret.
#[derive(Clone, Copy)]
struct Focused {
    whole: (Pixels, Pixels),
    caret: (Pixels, Pixels),
}

impl IntoElement for Kept {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for Kept {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.element.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if self.element.prepaint(window, cx).is_some() {
            let whole = (bounds.top(), bounds.bottom());
            let caret = self
                .field
                .as_ref()
                .and_then(|field| field.read(cx).prepaint_caret_geometry())
                .map_or(whole, |caret| {
                    // A field past its own most lines scrolls inside itself.
                    let (at, scrolled) = (caret.cursor_bounds(), caret.scroll_offset().y);
                    (at.top() + scrolled, at.bottom() + scrolled)
                });
            self.focused.set(Some(Focused { whole, caret }));
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.element.paint(window, cx);
    }
}

/// The inside of a card: its header, its questions and its footer. Folding, `open` from 1 to 0, it
/// goes down as one sheet: the header stays on it, the rest is covered from below, but for a
/// footer that stays (`keeps_footer`).
pub struct Sheet {
    pub header: AnyElement,
    /// The questions, at most as tall as they are told; none once the card is folded.
    pub questions: Option<Capped>,
    pub footer: AnyElement,
    pub room: Room,
    pub open: f32,
    pub keeps_footer: bool,
    pub growth: Growth,
    pub sight: Sight,
}

/// A [`Sheet`] laid out: where its parts begin, from its top.
pub struct Laid {
    header: Pixels,
    questions: Option<AnyElement>,
    /// Nothing of the footer is in sight otherwise.
    footer: Option<Pixels>,
}

impl IntoElement for Sheet {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for Sheet {
    type RequestLayoutState = Laid;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Laid) {
        let width = self.room.width;
        let header = natural(&mut self.header, width, window, cx);
        let mut laid = Laid {
            header,
            questions: None,
            footer: None,
        };
        let mut body = px(0.);
        if self.questions.is_some() || self.keeps_footer {
            let footer = natural(&mut self.footer, width, window, cx);
            body = footer;
            let room = self.room.less(header + footer);
            if let Some(questions) = self.questions.take() {
                self.sight.step(window, cx);
                let most = room.height.max(LEAST.min(room.whole));
                let mut questions = questions(most);
                let whole = natural(&mut questions, width, window, cx) + footer;
                // The room is never eased: what the page takes back, it has in the same frame.
                let unfolded = self.growth.at(whole, window, cx).min(most + footer);
                self.growth.unfolded.set(Some(unfolded));
                body = match self.keeps_footer {
                    true => footer + (unfolded - footer).max(px(0.)) * self.open,
                    false => unfolded * self.open,
                };
                laid.questions = Some(questions);
                body = window.pixel_snap(body);
                laid.footer = Some(match self.keeps_footer {
                    true => body - footer,
                    false => window.pixel_snap(unfolded) - footer,
                });
            } else {
                laid.footer = Some(px(0.));
            }
        }
        self.growth.drawn.set(Some(body));
        (window.request_layout(tall(header + body), [], cx), laid)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        laid: &mut Laid,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.header.prepaint_at(bounds.origin, window, cx);
        let top = bounds.top() + laid.header;
        let footer = laid.footer.map(|footer| top + footer);
        if let Some(questions) = &mut laid.questions {
            self.sight.focused.set(None);
            let bottom = footer.unwrap_or(top).min(bounds.bottom());
            window.with_content_mask(clip(bounds, top, bottom), |window| {
                questions.prepaint_at(point(bounds.left(), top), window, cx);
            });
            self.sight.follow(window, cx);
        }
        if let Some(footer) = footer {
            window.with_content_mask(clip(bounds, top, bounds.bottom()), |window| {
                self.footer
                    .prepaint_at(point(bounds.left(), footer), window, cx);
            });
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        laid: &mut Laid,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.header.paint(window, cx);
        let top = bounds.top() + laid.header;
        let footer = laid.footer.map(|footer| top + footer);
        if let Some(questions) = &mut laid.questions {
            let bottom = footer.unwrap_or(top).min(bounds.bottom());
            window.with_content_mask(clip(bounds, top, bottom), |window| {
                questions.paint(window, cx);
            });
        }
        if footer.is_some() {
            window.with_content_mask(clip(bounds, top, bounds.bottom()), |window| {
                self.footer.paint(window, cx);
            });
        }
    }
}

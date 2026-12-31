//! A picture of the conversation (or of the composer) looked at large: in a dialog that wraps it,
//! at its own size, scaled down to fit the window and never up, until it is zoomed. When the
//! message holds several pictures the arrows (the keys and two buttons) go through them, and the
//! header says which; the dialog then resizes to the next one while the pictures cross-fade.
//!
//! It opens fitted, and the header says its scale. The buttons of the header and the keys `+` and
//! `-` step the zoom through fit, 100 %, 200 % and 400 % (the ones above fit); Ctrl and the wheel
//! step it too and a pinch zooms freely, both around the pointer; Fit, the key `0` and a double
//! click come back to fit, never below it. The scale eases over `PANEL`. A picture larger than the
//! dialog is dragged to pan, scrolled with the wheel, or moved with the arrow keys, which glide over
//! `PANEL`; the dialog never grows past the window. A diagram, an SVG, is sized by its view box.
//!
//! One viewer is held by each place that draws thumbnails (the session's page for the bubbles, a
//! composer's strip for what is attached) and drawn once, at the end of it: the modal takes no room
//! where it is drawn. A thumbnail's click calls [`PictureViewer::show`].

use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::a11y::Told as _;
use crate::design::Scale as _;
use crate::sentences::say;
use gpui_design_system::motion::{Motion, PANEL};
use gpui_design_system::{Button, Icon, fade, space};
use gpui_kit::{
    AnyElement, App, Context, ElementId, FocusHandle, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, ParentElement, Pixels, Point, Render, ScrollDelta, ScrollHandle,
    SharedString, StatefulInteractiveElement, Styled, StyledImage as _, TestSupportExt as _,
    Window, div, point, px,
};

/// What the dialog's header, its margin and its body's padding take of the window's height, which
/// the picture must leave: a little more than they do, so that it never touches the dialog's edge.
const AROUND_HEIGHT: f32 = 80. + 16. + 24.;
/// The same in width: the body's padding on each side.
const AROUND_WIDTH: f32 = crate::design::DIALOG_AROUND;
/// The zoom steps above fit, as parts of the picture's own size; the last is the most.
const STEPS: [f32; 3] = [1., 2., 4.];
/// How far an arrow key pans a zoomed picture, in points.
const PAN_STEP: f32 = 96.;
/// The width the zoom's words are given in the header, so that saying them moves nothing.
const ZOOM_WORDS: f32 = 52.;

/// What the viewer drew last, to know what moved since.
#[derive(Clone, Copy, PartialEq)]
struct Drawn {
    /// Which opening and which picture.
    picture: (usize, usize),
    /// The scale and the size of the body.
    scale: f32,
    stage: (f32, f32),
    content: (f32, f32),
}

pub struct PictureViewer {
    pictures: Vec<Arc<gpui_kit::Image>>,
    at: usize,
    open: bool,
    /// What had the focus when it opened, given it back when the person closes it.
    back: Option<FocusHandle>,
    /// Whether it was open when last drawn.
    was_open: bool,
    /// How many times it was opened: the pictures of an earlier opening do not fade out in the
    /// place of this one's.
    opening: usize,
    /// The scale the picture is zoomed to, as a part of its own size; `None` is fit.
    zoom: Option<f32>,
    /// Where the zoom is kept still, from the middle of the body (the pointer's place), and the
    /// part of the picture that was there when it began, on each axis.
    anchor: ((f32, f32), (f32, f32)),
    /// The scale the picture is drawn at, as a part of its own size: it eases to the step's.
    scale: Motion,
    /// From the body's size when another picture was gone to, to the new one's.
    resize: Motion,
    resize_from: (f32, f32),
    drawn: Option<Drawn>,
    scroll: ScrollHandle,
    /// An arrow key's pan, from where the picture was to where it goes, while it glides.
    glide: Motion,
    glide_way: Option<(Point<Pixels>, Point<Pixels>)>,
    /// Where the pointer went down and where the picture was, while it is dragged.
    pan: Option<(Point<Pixels>, Point<Pixels>)>,
}

impl PictureViewer {
    pub fn new() -> Self {
        Self {
            pictures: Vec::new(),
            at: 0,
            open: false,
            back: None,
            was_open: false,
            opening: 0,
            zoom: None,
            anchor: ((0., 0.), (0.5, 0.5)),
            scale: Motion::settled(1.0),
            resize: Motion::settled(1.0),
            resize_from: (0., 0.),
            drawn: None,
            scroll: ScrollHandle::new(),
            glide: Motion::settled(1.0),
            glide_way: None,
            pan: None,
        }
    }

    /// Opens `pictures`, at the `at`th. The ones it showed last stay in it while it fades out.
    pub fn show(&mut self, pictures: Vec<Arc<gpui_kit::Image>>, at: usize, cx: &mut Context<Self>) {
        if pictures.is_empty() {
            return;
        }
        self.at = at.min(pictures.len() - 1);
        self.pictures = pictures;
        self.zoom = None;
        self.open = true;
        self.opening += 1;
        cx.notify();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.open = false;
        self.pan = None;
        cx.notify();
    }

    /// Whether it is open.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// What it shows, or showed last.
    pub fn pictures(&self) -> &[Arc<gpui_kit::Image>] {
        &self.pictures
    }

    /// The previous (`-1`) or the next (`1`) picture; the first has none before it, nor the last
    /// one after it.
    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let to = self
            .at
            .checked_add_signed(by)
            .filter(|to| *to < self.pictures.len());
        if let Some(to) = to {
            self.at = to;
            // Another picture opens at fit.
            self.zoom = None;
            cx.notify();
        }
    }

    /// The scale the picture is zoomed to, or fit's.
    fn target(&self, window: &Window) -> f32 {
        match self.zoom {
            Some(scale) => scale,
            None if self.pictures.is_empty() => 1.,
            None => self.fit_of(self.at, window),
        }
    }

    /// Whether it can be zoomed in further.
    fn can_zoom_in(&self, window: &Window) -> bool {
        self.target(window) < STEPS[STEPS.len() - 1] - 1e-3
    }

    /// One step up (`1`) or down (`-1`) the zoom, keeping `anchor` (from the middle of the body)
    /// still: up to the next step, down to the one before, or to fit when none is left above it.
    fn zoom_by(&mut self, by: isize, anchor: (f32, f32), window: &Window, cx: &mut Context<Self>) {
        if self.pictures.is_empty() {
            return;
        }
        let fit = self.fit_of(self.at, window);
        let now = self.target(window);
        let to = if by > 0 {
            match STEPS.iter().find(|step| **step > now + 1e-3) {
                Some(step) => Some(*step),
                None => return,
            }
        } else {
            if self.zoom.is_none() {
                return;
            }
            STEPS
                .iter()
                .rev()
                .find(|step| **step < now - 1e-3 && **step > fit + 1e-3)
                .copied()
        };
        self.zoom_to(to, anchor, cx);
    }

    /// A pinch of `delta` (a half is a half larger), kept between fit and the most.
    fn pinch(&mut self, delta: f32, anchor: (f32, f32), window: &Window, cx: &mut Context<Self>) {
        if self.pictures.is_empty() {
            return;
        }
        let fit = self.fit_of(self.at, window);
        let to = (self.target(window) * (1. + delta)).min(STEPS[STEPS.len() - 1]);
        self.zoom_to((to > fit + 1e-3).then_some(to), anchor, cx);
    }

    fn zoom_to(&mut self, to: Option<f32>, anchor: (f32, f32), cx: &mut Context<Self>) {
        if to != self.zoom {
            self.zoom = to;
            // What is under the anchor now, taken once: the body grows around its middle while
            // the picture fits it, which moves the picture under a pointer kept still.
            let offset = self.scroll.offset();
            let under = |offset: Pixels, content: f32, stage: f32, a: f32| {
                let left = if content > stage {
                    f32::from(offset)
                } else {
                    (stage - content) / 2.
                };
                ((stage / 2. + a - left) / content).clamp(0., 1.)
            };
            let part = self.drawn.map_or((0.5, 0.5), |d| {
                (
                    under(offset.x, d.content.0, d.stage.0, anchor.0),
                    under(offset.y, d.content.1, d.stage.1, anchor.1),
                )
            });
            self.anchor = (anchor, part);
            self.glide_way = None;
            cx.notify();
        }
    }

    /// Fit, or 200 % when it is at fit: a double click.
    fn toggle_zoom(&mut self, cx: &mut Context<Self>) {
        let to = if self.zoom.is_none() { Some(2.) } else { None };
        self.zoom_to(to, (0., 0.), cx);
    }

    fn reset_zoom(&mut self, cx: &mut Context<Self>) {
        self.zoom_to(None, (0., 0.), cx);
    }

    /// The pointer at `position`, from the middle of the body.
    fn off_middle(&self, position: Point<Pixels>) -> (f32, f32) {
        let middle = self.scroll.bounds().center();
        (
            f32::from(position.x - middle.x),
            f32::from(position.y - middle.y),
        )
    }

    /// Whether the picture is larger than the body, so that it can be panned.
    fn overflows(&self) -> bool {
        self.drawn
            .is_some_and(|d| d.content.0 > d.stage.0 + 0.5 || d.content.1 > d.stage.1 + 0.5)
    }

    /// An arrow key's pan by `by` points, gliding over `PANEL`, within the picture.
    fn pan_by(&mut self, by: (f32, f32), now: Instant, reduce: bool, cx: &mut Context<Self>) {
        let Some(drawn) = self.drawn else {
            return;
        };
        let from = self.scroll.offset();
        let within = |offset: Pixels, by: f32, content: f32, stage: f32| {
            px((f32::from(offset) - by).clamp(-(content - stage).max(0.), 0.))
        };
        let to = point(
            within(from.x, by.0, drawn.content.0, drawn.stage.0),
            within(from.y, by.1, drawn.content.1, drawn.stage.1),
        );
        self.glide_way = Some((from, to));
        self.glide.play(0., 1., Duration::ZERO, PANEL, now, reduce);
        cx.notify();
    }

    /// What the window leaves a picture of the dialog's body.
    fn room(window: &Window) -> (f32, f32) {
        let viewport = window.viewport_size();
        (
            (f32::from(viewport.width - space::XL * 2.) - AROUND_WIDTH).max(1.),
            (f32::from(viewport.height - space::XL * 2.) - AROUND_HEIGHT).max(1.),
        )
    }

    /// A picture's own size in points: its pixels are fewer points on a screen that scales. Its
    /// size cannot always be read: it then fills the room, kept in proportion by `Contain`.
    fn own(picture: &gpui_kit::Image, window: &Window) -> (f32, f32) {
        // A diagram is an SVG drawn larger than its size for sharpness: its view box is its size.
        if picture.format == gpui_kit::ImageFormat::Svg
            && let Some(size) = std::str::from_utf8(&picture.bytes)
                .ok()
                .and_then(crate::diagram::size)
        {
            return size;
        }
        let mime = picture.format.mime_type();
        match flottille_core::images::dimensions(mime, &picture.bytes) {
            Some((w, h)) if w > 0 && h > 0 => {
                let scale = window.scale_factor();
                (w as f32 / scale, h as f32 / scale)
            }
            _ => Self::room(window),
        }
    }

    /// The part of its own size the `n`th picture is drawn at to fit what the window leaves: all of
    /// it, unless it is larger.
    fn fit_of(&self, n: usize, window: &Window) -> f32 {
        let (w, h) = Self::own(&self.pictures[n], window);
        let (room_w, room_h) = Self::room(window);
        (room_w / w).min(room_h / h).min(1.0)
    }
}

impl Default for PictureViewer {
    fn default() -> Self {
        Self::new()
    }
}

impl PictureViewer {
    /// Moves what is animated to `now` and says how the picture is drawn: the size of the dialog's
    /// body, the size of the picture and the scale it is at.
    fn advance(
        &mut self,
        now: Instant,
        reduce: bool,
        window: &mut Window,
    ) -> ((f32, f32), (f32, f32)) {
        let (room_w, room_h) = Self::room(window);
        let own = Self::own(&self.pictures[self.at], window);
        let target = self.target(window);
        let picture = (self.opening, self.at);
        let before = self.drawn;
        if before.map(|d| d.picture) != Some(picture) {
            // A picture opens at fit, and the dialog goes from the size it had to the new one's.
            self.scale = Motion::settled(target);
            self.scroll.set_offset(point(px(0.), px(0.)));
            self.pan = None;
            self.glide_way = None;
            match before {
                Some(d) if d.picture.0 == self.opening => {
                    self.resize_from = d.stage;
                    self.resize.play(0., 1., Duration::ZERO, PANEL, now, reduce);
                }
                _ => self.resize = Motion::settled(1.),
            }
        } else if (self.scale.target() - target).abs() > 1e-4 {
            self.scale.animate(target, PANEL, now, reduce);
        }
        let scale = self.scale.value(now);
        let content = (own.0 * scale, own.1 * scale);
        let wanted = (content.0.min(room_w), content.1.min(room_h));
        let t = self.resize.value(now);
        let stage = (
            self.resize_from.0 + (wanted.0 - self.resize_from.0) * t,
            self.resize_from.1 + (wanted.1 - self.resize_from.1) * t,
        );
        if let Some((from, to)) = self.glide_way {
            self.scroll
                .set_offset(from + (to - from) * self.glide.value(now));
            if !self.glide.is_running(now) {
                self.glide_way = None;
            }
        }
        // A zoom keeps what is under its anchor (the pointer, or the middle) under it: the body
        // stays centred in the window as it grows.
        if let Some(d) = before
            && d.picture == picture
            && (d.scale - scale).abs() > 1e-6
        {
            let ((anchor_x, anchor_y), (part_x, part_y)) = self.anchor;
            let keep = |is: f32, is_stage: f32, a: f32, part: f32| {
                if is <= is_stage {
                    return 0.;
                }
                (is_stage / 2. + a - part * is).clamp(-(is - is_stage), 0.)
            };
            self.scroll.set_offset(point(
                px(keep(content.0, stage.0, anchor_x, part_x)),
                px(keep(content.1, stage.1, anchor_y, part_y)),
            ));
        }
        self.drawn = Some(Drawn {
            picture,
            scale,
            stage,
            content,
        });
        if self.scale.is_running(now) || self.resize.is_running(now) || self.glide.is_running(now) {
            window.request_animation_frame();
        } else {
            self.scale.settle(now);
            self.resize.settle(now);
            self.glide.settle(now);
        }
        (stage, content)
    }

    /// The picture dragged by `to`, from where it was when the pointer went down.
    fn pan_to(&mut self, to: Point<Pixels>, cx: &mut Context<Self>) {
        let (Some((from, offset)), Some(drawn)) = (self.pan, self.drawn) else {
            return;
        };
        self.glide_way = None;
        let moved = |offset: Pixels, from: Pixels, to: Pixels, content: f32, stage: f32| {
            px((f32::from(offset + to - from)).clamp(-(content - stage).max(0.), 0.))
        };
        self.scroll.set_offset(point(
            moved(offset.x, from.x, to.x, drawn.content.0, drawn.stage.0),
            moved(offset.y, from.y, to.y, drawn.content.1, drawn.stage.1),
        ));
        cx.notify();
    }
}

impl Render for PictureViewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewer = cx.entity().downgrade();
        // Read before the modal, drawn below, takes the focus.
        if self.open && !self.was_open {
            self.back = window.focused(cx);
        }
        self.was_open = self.open;
        let count = self.pictures.len();
        let now = cx.background_executor().now();
        let ((stage_w, stage_h), (content_w, content_h)) = if count > 0 {
            self.advance(now, cx.reduce_motion(), window)
        } else {
            ((0., 0.), (0., 0.))
        };
        let mut modal = crate::dialogs::modal("picture-modal", "Picture", self.open, cx)
            .fitting()
            .takes_focus()
            .on_close({
                let viewer = viewer.clone();
                move |window, cx| {
                    let back = viewer.update(cx, |viewer, cx| {
                        viewer.close(cx);
                        viewer.back.take()
                    });
                    if let Ok(Some(back)) = back {
                        window.focus(&back, cx);
                    }
                }
            });
        if count > 1 {
            modal = modal.sentence(format!("{} of {count}", self.at + 1));
        }

        // The header says the scale the picture goes to, fitted too.
        let said: SharedString = format!("{} %", (self.target(window) * 100.).round()).into();
        let zoom = |by: isize| {
            let viewer = viewer.clone();
            move |_: &gpui_kit::ClickEvent, window: &mut Window, cx: &mut App| {
                viewer
                    .update(cx, |viewer, cx| viewer.zoom_by(by, (0., 0.), window, cx))
                    .ok();
            }
        };
        let palette = gpui_design_system::theme::palette(cx);
        modal = modal
            .action(
                Button::quiet("picture-zoom-out", say!("picture.smaller"))
                    .tooltip("Zoom out (\u{2212})")
                    .disabled(self.zoom.is_none())
                    .on_click(zoom(-1)),
            )
            .action(
                div()
                    .id("picture-zoom-level")
                    .reads(said.clone())
                    .flex_none()
                    .w(px(ZOOM_WORDS))
                    .h(px(32.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_interface()
                    .text_color(palette.mute)
                    .child(said)
                    .test_support(),
            )
            .action(
                Button::quiet("picture-zoom-in", say!("picture.larger"))
                    .tooltip("Zoom in (+)")
                    .disabled(!self.can_zoom_in(window))
                    .on_click(zoom(1)),
            )
            .action(
                Button::quiet("picture-fit", "Fit")
                    .tooltip("Fit the window (0)")
                    .disabled(self.zoom.is_none())
                    .on_click({
                        let viewer = viewer.clone();
                        move |_, _, cx| {
                            viewer.update(cx, |viewer, cx| viewer.reset_zoom(cx)).ok();
                        }
                    }),
            );
        if count > 1 {
            let step = |by: isize| {
                let viewer = viewer.clone();
                move |_: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut App| {
                    viewer.update(cx, |viewer, cx| viewer.step(by, cx)).ok();
                }
            };
            modal = modal
                .action(
                    Button::icon(
                        "picture-previous",
                        Icon::Previous,
                        "Previous picture (Left)",
                    )
                    .disabled(self.at == 0)
                    .on_click(step(-1)),
                )
                .action(
                    Button::icon("picture-next", Icon::Next, "Next picture (Right)")
                        .disabled(self.at + 1 == count)
                        .on_click(step(1)),
                );
        }
        modal = modal.on_key({
            let viewer = viewer.clone();
            move |event: &KeyDownEvent, window, cx| {
                let keystroke = &event.keystroke;
                if keystroke.modifiers.control
                    || keystroke.modifiers.alt
                    || keystroke.modifiers.platform
                {
                    return;
                }
                // `+` is shift and `=` on some layouts, and `0` is shift and `à` on others: the
                // character typed says it, the key is the fallback.
                let typed = keystroke.key_char.as_deref().unwrap_or(&keystroke.key);
                let typed = if typed.is_empty() {
                    &keystroke.key
                } else {
                    typed
                };
                let now = cx.background_executor().now();
                let reduce = cx.reduce_motion();
                // Zoomed into a picture larger than the body, the arrows pan it; otherwise ← and →
                // go through the pictures.
                let pans = viewer
                    .read_with(cx, |viewer, _| viewer.zoom.is_some() && viewer.overflows())
                    .unwrap_or(false);
                let pan = match keystroke.key.as_str() {
                    "left" => Some((-PAN_STEP, 0.)),
                    "right" => Some((PAN_STEP, 0.)),
                    "up" => Some((0., -PAN_STEP)),
                    "down" => Some((0., PAN_STEP)),
                    _ => None,
                };
                match (keystroke.key.as_str(), typed) {
                    _ if pans && pan.is_some() => {
                        cx.stop_propagation();
                        let by = pan.unwrap_or_default();
                        viewer
                            .update(cx, |viewer, cx| viewer.pan_by(by, now, reduce, cx))
                            .ok();
                    }
                    ("left", _) | ("right", _) => {
                        let by = if keystroke.key == "left" { -1 } else { 1 };
                        cx.stop_propagation();
                        viewer.update(cx, |viewer, cx| viewer.step(by, cx)).ok();
                    }
                    (_, "+" | "=") | ("+" | "=" | "add", _) => {
                        cx.stop_propagation();
                        viewer
                            .update(cx, |viewer, cx| viewer.zoom_by(1, (0., 0.), window, cx))
                            .ok();
                    }
                    (_, "-") | ("-" | "minus" | "subtract", _) => {
                        cx.stop_propagation();
                        viewer
                            .update(cx, |viewer, cx| viewer.zoom_by(-1, (0., 0.), window, cx))
                            .ok();
                    }
                    (_, "0") | ("0", _) => {
                        cx.stop_propagation();
                        viewer.update(cx, |viewer, cx| viewer.reset_zoom(cx)).ok();
                    }
                    _ => {}
                }
            }
        });

        // Each picture is a layer of the same stage, fading in as it becomes the one shown and
        // out as another does: going to another cross-fades. The one shown is panned and zoomed;
        // the one that leaves keeps the size it had.
        let layers: Vec<AnyElement> = (0..count)
            .filter_map(|n| {
                let shown = fade(
                    ElementId::Name(format!("picture-shown-{}-{n}", self.opening).into()),
                    n == self.at,
                    PANEL,
                    window,
                    cx,
                );
                if shown == 0.0 && n != self.at {
                    return None;
                }
                let picture = self.pictures[n].clone();
                let (w, h) = if n == self.at {
                    (content_w, content_h)
                } else {
                    let own = Self::own(&picture, window);
                    let fit = self.fit_of(n, window);
                    (own.0 * fit, own.1 * fit)
                };
                let drawn = div()
                    .id(ElementId::Name(format!("picture-large-{n}").into()))
                    .flex_none()
                    .w(px(w))
                    .h(px(h))
                    .opacity(shown)
                    .child(
                        gpui_kit::img(picture)
                            .size_full()
                            .object_fit(gpui_kit::ObjectFit::Contain),
                    )
                    .test_support();
                // Centred while it is smaller than the dialog, and scrolled once it is larger.
                let held = div()
                    .w(px(w.max(stage_w)))
                    .h(px(h.max(stage_h)))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(drawn);
                if n != self.at {
                    return Some(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(held)
                            .into_any_element(),
                    );
                }
                let on = |viewer: &gpui_kit::WeakEntity<Self>| viewer.clone();
                Some(
                    div()
                        .id("picture-pan")
                        .absolute()
                        .inset_0()
                        .overflow_scroll()
                        .cursor_pointer()
                        .track_scroll(&self.scroll)
                        .on_mouse_down(MouseButton::Left, {
                            let viewer = on(&viewer);
                            move |event, _, cx| {
                                viewer
                                    .update(cx, |viewer, _| {
                                        viewer.pan = Some((event.position, viewer.scroll.offset()));
                                    })
                                    .ok();
                            }
                        })
                        .on_mouse_move({
                            let viewer = on(&viewer);
                            move |event: &gpui_kit::MouseMoveEvent, _, cx| {
                                viewer
                                    .update(cx, |viewer, cx| {
                                        if event.pressed_button == Some(MouseButton::Left) {
                                            viewer.pan_to(event.position, cx);
                                        } else {
                                            viewer.pan = None;
                                        }
                                    })
                                    .ok();
                            }
                        })
                        .on_mouse_up(MouseButton::Left, {
                            let viewer = on(&viewer);
                            move |_, _, cx| {
                                viewer.update(cx, |viewer, _| viewer.pan = None).ok();
                            }
                        })
                        .on_mouse_up_out(MouseButton::Left, {
                            let viewer = on(&viewer);
                            move |_, _, cx| {
                                viewer.update(cx, |viewer, _| viewer.pan = None).ok();
                            }
                        })
                        .on_click({
                            let viewer = on(&viewer);
                            move |event, _, cx| {
                                if event.click_count() == 2 {
                                    viewer.update(cx, |viewer, cx| viewer.toggle_zoom(cx)).ok();
                                }
                            }
                        })
                        .on_scroll({
                            let viewer = on(&viewer);
                            move |_: &gpui_kit::ScrollEvent, _, cx| {
                                // The wheel scrolls it: an arrow's glide gives way. Ctrl
                                // and the wheel zoom, caught before this (`zoom_wheel`).
                                viewer.update(cx, |viewer, _| viewer.glide_way = None).ok();
                            }
                        })
                        .on_pinch({
                            let viewer = on(&viewer);
                            move |event: &gpui_kit::PinchEvent, window, cx| {
                                cx.stop_propagation();
                                viewer
                                    .update(cx, |viewer, cx| {
                                        let anchor = viewer.off_middle(event.position);
                                        viewer.pinch(event.delta, anchor, window, cx)
                                    })
                                    .ok();
                            }
                        })
                        .child(held)
                        .into_any_element(),
                )
            })
            .collect();
        if count > 0 {
            modal = modal.child(
                div()
                    .id("picture-stage")
                    .flex_none()
                    .relative()
                    .overflow_hidden()
                    .w(px(stage_w))
                    .h(px(stage_h))
                    .children(layers)
                    .child(zoom_wheel(viewer.clone()))
                    .test_support(),
            );
        }
        modal
    }
}

/// Ctrl and the wheel over the picture zoom it around the pointer. Caught on the way down, before
/// the picture's own scrolling would move it by the same wheel and shift what the zoom keeps still.
fn zoom_wheel(viewer: gpui_kit::WeakEntity<PictureViewer>) -> impl IntoElement {
    gpui_kit::canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let viewer = viewer.clone();
            window.on_mouse_event(move |event: &gpui_kit::ScrollEvent, phase, window, cx| {
                if phase != gpui_kit::DispatchPhase::Capture
                    || !event.modifiers.control
                    || !bounds.contains(&event.position)
                {
                    return;
                }
                cx.stop_propagation();
                let up = match event.delta {
                    ScrollDelta::Pixels(delta) => delta.y,
                    ScrollDelta::Lines(delta) | ScrollDelta::Pages(delta) => px(delta.y),
                };
                let by = if up > px(0.) {
                    1
                } else if up < px(0.) {
                    -1
                } else {
                    return;
                };
                viewer
                    .update(cx, |viewer, cx| {
                        let anchor = viewer.off_middle(event.position);
                        viewer.zoom_by(by, anchor, window, cx)
                    })
                    .ok();
            });
        },
    )
    .absolute()
    .inset_0()
}

//! The sea and the boat of the logo on it, where there is no bot yet (`no_bot.rs`, #2692).
//!
//! The water is a string of points that pull on each other, over a swell; the boat floats on it and
//! pushes it, and its sails are cloth: the numbers are the validated drawing's. It moves while
//! something just happened ([`Sea::wake`]: it is first shown, its place changes size, its colours
//! change, the pointer passes over the page, New bot is pressed), falls back over a few seconds,
//! then lies flat, and nothing is drawn any more.
//!
//! It is a view of its own, drawn on the window's clock (`clock.rs`): the page around it is not
//! built again while it moves. What moves it is in a cell, not in the entity: a pointer that passes
//! asks for the next tick, and no more. With reduced motion, and on a machine that draws with no
//! graphics card, it is the flat sea and the still boat, always.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_design_system::motion::{ENTER, Motion};
use gpui_design_system::{color::mix, palette};
use gpui_kit::{
    App, Bounds, Context, Entity, GpuSpecs, Hsla, IntoElement, LineCap, LineJoin, PathBuilder,
    PathStyle, Pixels, Point, Render, StrokeOptions, Styled, Subscription, Window, canvas, point,
    px,
};

use crate::clock;
use crate::design::sea as look;

/// Between two points of the water, in px. The shortest wave is 230 px long: what is drawn between
/// two points is a curve, and more of them would not be seen (`what_a_frame_costs`).
const CELL: f32 = 9.;
/// The water and the boat are worked out in steps of this many seconds, whatever the screen does.
const STEP: f32 = 1. / 240.;
/// The most a frame catches up with, in seconds: out of sight, the sea waits.
const MOST: f32 = 0.1;
/// How long after it was woken the swell starts to fall, and how long it takes to.
const SWELLS: f32 = 3.5;
const FALLS: f32 = 2.5;
/// How long after it was woken nothing moves any more.
const RESTS: f32 = 8.5;
/// How high the swell is, in px: as it is, and once the boat sails.
const SWELL: f32 = 7.;
const SWELL_SAILING: f32 = 9.;
/// The wind in the sails once the boat sails: at 1, they are as the logo draws them.
const WIND: f32 = 0.96;
/// How round they hang with no wind, on the same scale.
const HANGS: f32 = 0.3;

/// The logo's boat, on its square of 64: where it floats, and its two sails by the foot of the mast,
/// the top, the far corner, and how the wind rounds the edge between those two.
const FLOATS: [f32; 2] = [32., 54.];
const SIDE: f32 = 64.;
const FOOT: f32 = 35.;
const EDGE: f32 = 4.;
const MAIN: Sail = Sail {
    mast: 31.,
    top: 5.,
    corner: 47.5,
    round: [[3.5, -2.5], [4., -2.]],
    phase: 0.,
};
const SMALL: Sail = Sail {
    mast: 21.,
    top: 19.,
    corner: 12.,
    round: [[-1.5, -1.3], [-1.5, -1.2]],
    phase: 2.,
};

struct Sail {
    mast: f32,
    top: f32,
    corner: f32,
    round: [[f32; 2]; 2],
    phase: f32,
}

impl Sail {
    /// Its outline: the top, the two controls of its edge, its corner, the control of its foot, the
    /// foot of the mast. `luffs` is how much it shakes, with no wind in it, at `time`.
    fn outline(&self, wind: f32, luffs: f32, time: f32) -> [[f32; 2]; 6] {
        let away = (self.corner - self.mast).signum();
        let edge = |i: usize| {
            let along = (i + 1) as f32 / 3.;
            let [x, y] = self.round[i];
            let shakes = 1.6 * luffs * (time * 23. + self.phase + i as f32 * 1.9).sin();
            [
                self.mast + (self.corner - self.mast) * along + x * wind + away * shakes,
                self.top + (FOOT - self.top) * along + y * wind,
            ]
        };
        let corner = self.corner + away * 0.8 * luffs * (time * 19. + self.phase).sin();
        [
            [self.mast, self.top],
            edge(0),
            edge(1),
            [corner, FOOT],
            [(self.mast + corner) / 2., FOOT + (wind - 1.) * 1.5],
            [self.mast, FOOT],
        ]
    }
}

/// What is pulled towards a place and gets there by itself.
#[derive(Clone, Copy, Default)]
struct Spring {
    at: f32,
    speed: f32,
}

impl Spring {
    fn still(at: f32) -> Self {
        Self { at, speed: 0. }
    }

    fn pull(&mut self, to: f32, stiff: f32, holds: f32) {
        self.speed += ((to - self.at) * stiff - self.speed * holds) * STEP;
        self.at += self.speed * STEP;
    }
}

#[derive(Clone, Copy, Default)]
struct Boat {
    size: f32,
    x: Spring,
    y: Spring,
    tilt: Spring,
    /// How full its sails are, which follow the wind.
    cloth: Spring,
    wind: f32,
    /// The water under it at the last step.
    water: Option<f32>,
}

/// The water, the boat and what they did last.
#[derive(Default)]
struct Waters {
    bounds: Bounds<Pixels>,
    width: f32,
    height: f32,
    /// How far each point is from where the swell has it, and how fast it goes.
    offs: Vec<f32>,
    speeds: Vec<f32>,
    swell: f32,
    boat: Boat,
    /// Seconds, which pass only while it moves; and when it was last woken.
    time: f32,
    woken: f32,
    moves: bool,
    /// When it was last drawn, and what that frame left of a step.
    drawn: Option<Instant>,
    left: f32,
    /// Where the pointer was last.
    pointer: Option<Pixels>,
}

impl Waters {
    /// The line of the water at rest.
    fn level(&self) -> f32 {
        self.height * look::LEVEL
    }

    fn wake(&mut self) {
        self.woken = self.time;
        if !self.moves {
            self.moves = true;
            self.drawn = None;
        }
    }

    /// Takes its place, and wakes when that is another size.
    fn fit(&mut self, bounds: Bounds<Pixels>) {
        self.bounds = bounds;
        let (width, height) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        if (width, height) == (self.width, self.height) {
            return;
        }
        (self.width, self.height) = (width, height);
        let points = (width / CELL).ceil() as usize + 2;
        self.offs = vec![0.; points];
        self.speeds = vec![0.; points];
        self.boat = Boat {
            size: look::BOAT.min(width * look::BOAT_SHARE),
            x: Spring::still(width / 2.),
            y: Spring::still(self.level()),
            tilt: self.boat.tilt,
            cloth: self.boat.cloth,
            wind: self.boat.wind,
            water: None,
        };
        self.wake();
    }

    /// Flat, and the boat still.
    fn settle(&mut self) {
        self.offs.fill(0.);
        self.speeds.fill(0.);
        self.swell = 0.;
        self.moves = false;
        self.left = 0.;
        let wind = self.boat.wind;
        self.boat = Boat {
            x: Spring::still(self.width / 2.),
            y: Spring::still(self.level()),
            tilt: Spring::still(wind * 0.11),
            cloth: Spring::still(wind),
            water: None,
            ..self.boat
        };
    }

    /// How much of the swell is left: all of it as it wakes, then none.
    fn life(&self) -> f32 {
        match self.moves {
            true => 1. - ((self.time - self.woken - SWELLS) / FALLS).clamp(0., 1.),
            false => 0.,
        }
    }

    /// Catches up with `now`.
    fn advance(&mut self, now: Instant) {
        let before = self.drawn.replace(now).unwrap_or(now);
        if !self.moves {
            return;
        }
        self.left += now
            .saturating_duration_since(before)
            .as_secs_f32()
            .min(MOST);
        while self.left >= STEP {
            self.left -= STEP;
            self.step();
        }
        if self.time - self.woken > RESTS {
            self.settle();
        }
    }

    fn step(&mut self) {
        self.time += STEP;
        let life = self.life();
        let swell = match self.boat.wind > 0. {
            true => SWELL_SAILING,
            false => SWELL,
        };
        self.swell += (swell * life - self.swell) * STEP * 2.;
        // Each point is pulled by its two neighbours, and a little by the level.
        let last = self.offs.len() - 1;
        let tight = (420. / CELL).powi(2);
        for i in 0..=last {
            let (off, before) = (self.offs[i], self.offs[i.saturating_sub(1)]);
            let after = self.offs[(i + 1).min(last)];
            self.speeds[i] +=
                ((before + after - 2. * off) * tight - off * 16. - self.speeds[i] * 2.3) * STEP;
        }
        for (off, speed) in self.offs.iter_mut().zip(&self.speeds) {
            *off = (*off + speed * STEP).clamp(-90., 90.);
        }
        self.float(life);
    }

    /// The boat follows the water, a little late, and gives back what it takes.
    fn float(&mut self, life: f32) {
        let mut boat = self.boat;
        boat.x.pull(self.width / 2., 5., 5_f32.sqrt() * 1.85);
        let gust = match boat.wind > 0. {
            true => (self.time * 1.1 + boat.size).sin() * 0.1 * boat.wind * life,
            false => 0.,
        };
        let wind = boat.wind + gust;
        boat.cloth.pull(wind, 230., 11.);
        let half = boat.size * 0.36;
        let [behind, under, ahead] = [-half, 0., half].map(|by| self.surface(boat.x.at + by));
        let water = (behind + under * 2. + ahead) / 4.;
        let rises = boat
            .water
            .replace(water)
            .map_or(0., |before| ((water - before) / STEP).clamp(-2600., 2600.));
        let (deep, falls) = (boat.y.at - water, boat.y.speed - rises);
        let pushed = match deep > -boat.size * 0.16 {
            true => {
                self.push(boat.x.at, half, falls.clamp(-500., 500.) * STEP * 7.);
                -deep * 260. - falls * 17.
            }
            false => 2600. - falls * 2.,
        };
        boat.y.speed += pushed * STEP;
        boat.y.at += boat.y.speed * STEP;
        let slope = (ahead - behind).atan2(half * 2.);
        let leans = slope * 0.8 + wind * 0.11 + boat.x.speed * 0.000_22;
        boat.tilt.pull(leans, 120., 9.);
        boat.tilt.at = boat.tilt.at.clamp(-0.7, 0.7);
        let speed = boat.x.speed;
        if speed.abs() > 40. {
            let bow = boat.x.at + speed.signum() * boat.size * 0.36;
            self.push(bow, boat.size * 0.16, -speed.abs().min(300.) * STEP * 3.);
        }
        self.boat = boat;
    }

    /// The line of the water at `x`.
    fn surface(&self, x: f32) -> f32 {
        let along = (x / CELL).clamp(0., self.offs.len() as f32 - 1.001);
        let i = along as usize;
        let off = self.offs[i] + (self.offs[i + 1] - self.offs[i]) * (along - i as f32);
        let long = (x * 0.0125 - self.time * 3.1).sin() * 0.62;
        let short = (x * 0.027 + self.time * 2.2 + 1.).sin() * 0.38;
        self.level() + off + self.swell * (long + short)
    }

    /// Pushes the water at `x`, `wide` on each side.
    fn push(&mut self, x: f32, wide: f32, by: f32) {
        for (i, speed) in self.speeds.iter_mut().enumerate() {
            let away = (i as f32 * CELL - x).abs();
            *speed += by * (1. - away / (wide + CELL)).max(0.);
        }
    }

    /// The pointer passes: a wave under it, and the boat goes a little with it, more so near the
    /// water, and never far. Whether it moved enough for that.
    fn pass(&mut self, at: Point<Pixels>) -> bool {
        let before = self.pointer.replace(at.x).unwrap_or(at.x);
        let moved = f32::from(at.x - before);
        if moved.abs() < 1. || self.offs.is_empty() {
            return false;
        }
        let x = f32::from(at.x - self.bounds.left());
        let above = (f32::from(at.y - self.bounds.top()) - self.level()).abs();
        let near = 1. - (above / (self.height * 0.75)).min(1.);
        let strong = moved.abs().min(40.);
        self.push(x, 20., -strong * (4. + 7. * near));
        let way = moved.signum();
        let far = (self.boat.x.at - self.width / 2.) * way / (self.width * 0.2).min(180.);
        if far < 1. {
            let by = way * strong * (0.5 + 2.2 * near) * (1. - far.max(0.));
            self.boat.x.speed = (self.boat.x.speed + by).clamp(-380., 380.);
        }
        self.wake();
        true
    }

    /// What is filled, back to front: the boat, then the water over the foot of its hull.
    fn paths(&self, inks: &look::Inks) -> Vec<(PathBuilder, Hsla)> {
        let origin = self.bounds.origin;
        let boat = &self.boat;
        let scale = boat.size / SIDE;
        let (sin, cos) = boat.tilt.at.sin_cos();
        let at = |[x, y]: [f32; 2]| {
            let (x, y) = ((x - FLOATS[0]) * scale, (y - FLOATS[1]) * scale);
            origin
                + point(
                    px(boat.x.at + x * cos - y * sin),
                    px(boat.y.at + x * sin + y * cos),
                )
        };
        let mut out = Vec::with_capacity(6);
        let luffs = (1. - boat.cloth.at).clamp(0., 1.) * self.life();
        let round = boat.cloth.at.max(HANGS);
        for (sail, ink) in [(SMALL, inks.small), (MAIN, inks.boat)] {
            let [top, one, two, corner, foot, mast] = sail.outline(round, luffs, self.time).map(at);
            // Its edge is as wide as the logo's, its corners round.
            let edge = PathStyle::Stroke(StrokeOptions {
                line_width: EDGE * scale,
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..StrokeOptions::default()
            });
            for mut path in [PathBuilder::fill(), PathBuilder::fill().with_style(edge)] {
                path.move_to(top);
                path.cubic_bezier_to(corner, one, two);
                path.curve_to(mast, foot);
                path.close();
                out.push((path, ink));
            }
        }
        let mut hull = PathBuilder::fill();
        hull.move_to(at([4., 43.5]));
        hull.line_to(at([60., 43.5]));
        hull.cubic_bezier_to(at([62.5, 47.5]), at([62.5, 43.5]), at([63.6, 45.3]));
        hull.cubic_bezier_to(at([45., 59.5]), at([58.5, 55.5]), at([53., 59.5]));
        hull.line_to(at([19., 59.5]));
        hull.cubic_bezier_to(at([1.5, 47.5]), at([11., 59.5]), at([5.5, 55.5]));
        hull.cubic_bezier_to(at([4., 43.5]), at([0.4, 45.3]), at([1.5, 43.5]));
        hull.close();
        out.push((hull, inks.boat));

        let on = |x: f32, y: f32| origin + point(px(x), px(y));
        let mut water = PathBuilder::fill();
        water.move_to(on(0., self.height));
        water.line_to(on(0., self.surface(0.)));
        if self.moves {
            // Through the middle of each two points, which the curve is drawn towards.
            let mut x = CELL;
            while x < self.width {
                let next = (x + CELL).min(self.width);
                let (y, y_next) = (self.surface(x), self.surface(next));
                let middle = on((x + next) / 2., (y + y_next) / 2.);
                water.curve_to(middle, on(x, y));
                x = next;
            }
        }
        water.line_to(on(self.width, self.surface(self.width)));
        water.line_to(on(self.width, self.height));
        water.close();
        out.push((water, inks.water));
        out
    }
}

/// Whether the sea never moves on this machine: its graphics are worked out by the processor, which
/// each frame would take. Windows and Linux say it; macOS says nothing of its graphics, and every
/// machine it runs on has them.
fn no_graphics_card(said: Option<GpuSpecs>) -> bool {
    said.is_some_and(|gpu| gpu.is_software_emulated)
}

pub struct Sea {
    waters: Rc<RefCell<Waters>>,
    no_graphics_card: bool,
    /// It comes out of the ground as it is first drawn.
    comes: Motion,
    inks: Option<look::Inks>,
    /// Draws it again when its window is seen again: it asks for nothing meanwhile.
    _seen: Subscription,
}

impl Sea {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut comes = Motion::settled(0.);
        let now = cx.background_executor().now();
        comes.play(0., 1., Duration::ZERO, ENTER, now, cx.reduce_motion());
        Self {
            waters: Rc::default(),
            no_graphics_card: no_graphics_card(window.gpu_specs()),
            comes,
            inks: None,
            _seen: cx.observe_window_visibility(window, |_, shown, _, cx| {
                if shown.is_visible() {
                    cx.notify();
                }
            }),
        }
    }

    /// Whether it lies flat whatever happens.
    fn still(&self, cx: &App) -> bool {
        self.no_graphics_card || cx.reduce_motion()
    }

    /// Something happened: `f` says what it does to the water, and whether it wakes.
    fn wake(
        sea: &Entity<Self>,
        window: &mut Window,
        cx: &mut App,
        f: impl FnOnce(&mut Waters) -> bool,
    ) {
        let this = sea.read(cx);
        if !this.still(cx) && f(&mut this.waters.borrow_mut()) {
            Self::draw_next(sea, window, cx);
        }
    }

    fn draw_next(sea: &Entity<Self>, window: &mut Window, cx: &mut App) {
        let now = cx.background_executor().now();
        let by = sea.downgrade();
        clock::draw_at("sea", by, sea.entity_id(), now, clock::EACH, window, cx);
    }

    /// The pointer is at `at`, in the window.
    pub(crate) fn pointer(
        sea: &Entity<Self>,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        Self::wake(sea, window, cx, |waters| waters.pass(at));
    }

    /// The pointer left the page: where it comes back is no move.
    pub(crate) fn pointer_left(sea: &Entity<Self>, cx: &App) {
        sea.read(cx).waters.borrow_mut().pointer = None;
    }

    /// The wind comes in the sails.
    pub(crate) fn sail(sea: &Entity<Self>, window: &mut Window, cx: &mut App) {
        Self::wake(sea, window, cx, |waters| {
            waters.boat.wind = WIND;
            waters.wake();
            true
        });
    }

    /// Whether it moves.
    pub fn moves(&self) -> bool {
        self.waters.borrow().moves
    }

    /// How far the water is from flat, at most, in px.
    pub fn waves(&self) -> f32 {
        let waters = self.waters.borrow();
        (0..waters.offs.len())
            .map(|i| (waters.surface(i as f32 * CELL) - waters.level()).abs())
            .fold(0., f32::max)
    }

    /// Where the boat floats, in the sea, and how much it leans.
    pub fn boat(&self) -> (f32, f32, f32) {
        let boat = self.waters.borrow().boat;
        (boat.x.at, boat.y.at, boat.tilt.at)
    }

    /// How full its sails are: 0 with no wind, 1 as the logo's.
    pub fn sails(&self) -> f32 {
        self.waters.borrow().boat.cloth.at
    }
}

impl Render for Sea {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = cx.background_executor().now();
        let p = palette(cx);
        let inks = look::inks(&p);
        let still = self.still(cx);
        // It is woken by its place first; then by a theme that changes.
        if self.inks.replace(inks).is_some_and(|before| before != inks) {
            self.waters.borrow_mut().wake();
        }
        if self.comes.is_running(now) {
            window.request_animation_frame();
        }
        let come = self.comes.value(now);
        let inks = inks.map(|ink| mix(p.bg, ink, come));
        let (waters, sea) = (self.waters.clone(), cx.entity());
        canvas(
            move |bounds, window, cx| {
                let (paths, moves) = {
                    let mut waters = waters.borrow_mut();
                    waters.fit(bounds);
                    match still {
                        true => waters.settle(),
                        false => waters.advance(now),
                    }
                    (waters.paths(&inks), waters.moves)
                };
                let seen = window.is_visible() && window.content_mask().bounds.intersects(&bounds);
                match moves && seen {
                    true => Self::draw_next(&sea, window, cx),
                    false => clock::forget(sea.entity_id(), window, cx),
                }
                paths
            },
            |_, paths, window, _| {
                for (path, ink) in paths {
                    if let Ok(path) = path.build() {
                        window.paint_path(path, ink);
                    }
                }
            },
        )
        .size_full()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::size;

    fn waters(width: f32) -> Waters {
        let mut waters = Waters::default();
        let place = size(px(width), px(884.));
        waters.fit(Bounds::new(point(px(272.), px(8.)), place));
        waters
    }

    /// Runs it for `seconds` as a screen would, thirty frames each.
    fn run(waters: &mut Waters, seconds: f32) {
        let mut now = waters.drawn.unwrap_or_else(Instant::now);
        for _ in 0..(seconds * 30.).round() as usize {
            waters.advance(now);
            now += Duration::from_nanos(33_333_334);
        }
        waters.advance(now);
    }

    fn highest(waters: &Waters) -> f32 {
        (0..=waters.width as usize)
            .map(|x| (waters.surface(x as f32) - waters.level()).abs())
            .fold(0., f32::max)
    }

    #[test]
    fn the_water_moves_as_it_is_shown_then_lies_flat_with_the_boat_still() {
        let mut waters = waters(1160.);
        run(&mut waters, 2.);
        assert!(highest(&waters) > 3., "{}", highest(&waters));
        assert!(waters.boat.tilt.at != 0.);
        run(&mut waters, 6.);
        // Hardly anything is left of it when it stops: nothing jumps.
        assert!(waters.moves);
        assert!(highest(&waters) < 0.5, "{}", highest(&waters));
        assert!((waters.boat.y.at - waters.level()).abs() < 0.5);
        assert!(waters.boat.tilt.at.abs() < 0.005);
        run(&mut waters, 1.);
        assert!(!waters.moves);
        assert_eq!(highest(&waters), 0.);
        assert_eq!(waters.boat.x.at, 580.);
        assert_eq!(waters.boat.y.at, waters.level());
    }

    #[test]
    fn a_wave_rises_where_the_pointer_passes_and_the_boat_goes_a_little_with_it() {
        let mut waters = waters(1160.);
        run(&mut waters, 9.);
        assert!(!waters.moves);
        let at = |x: f32| point(px(272. + x), px(600.));
        assert!(!waters.pass(at(200.)), "it comes in, which is no move");
        assert!(waters.pass(at(230.)));
        assert!(waters.moves);
        run(&mut waters, 0.1);
        let crest = (100..360)
            .map(|x| waters.surface(x as f32))
            .fold(f32::MAX, f32::min);
        assert!(crest < waters.level() - 1., "a wave: {crest}");
        assert!(waters.boat.x.at > 580.);
        for _ in 0..80 {
            for x in [300., 340., 380.] {
                waters.pointer = Some(at(x - 40.).x);
                waters.pass(at(x));
            }
            run(&mut waters, 0.04);
        }
        assert!(waters.boat.x.at < 580. + 260., "never far");
    }

    #[test]
    fn the_wind_fills_the_sails_and_they_stay_full_at_rest() {
        let mut waters = waters(1160.);
        waters.boat.wind = WIND;
        waters.wake();
        run(&mut waters, 8.4);
        assert!((waters.boat.cloth.at - WIND).abs() < 0.01);
        assert!((waters.boat.tilt.at - WIND * 0.11).abs() < 0.01);
        run(&mut waters, 1.);
        assert_eq!(waters.boat.cloth.at, WIND);
    }

    #[test]
    fn full_sails_are_those_of_the_logo() {
        let mark = include_str!("../../../assets/brand/mark.svg");
        let drawn = |nth: usize| -> Vec<f32> {
            let path = mark.split(" d=\"").nth(nth).unwrap();
            let path = &path[..path.find('"').unwrap()];
            path.split(|c: char| !c.is_ascii_digit() && c != '.')
                .filter(|figure| !figure.is_empty())
                .map(|figure| figure.parse().unwrap())
                .collect()
        };
        let near = |ours: Vec<[f32; 2]>, theirs: Vec<f32>| {
            let ours = ours.concat();
            assert_eq!(ours.len(), theirs.len(), "{ours:?} {theirs:?}");
            for (a, b) in ours.iter().zip(&theirs) {
                assert!((a - b).abs() < 0.05, "{ours:?} {theirs:?}");
            }
        };
        let [top, one, two, corner, _, mast] = MAIN.outline(1., 0., 0.);
        near(vec![top, one, two, corner, mast], drawn(1));
        let [top, one, two, corner, _, mast] = SMALL.outline(1., 0., 0.);
        near(vec![top, mast, corner, two, one, top], drawn(2));
    }

    #[test]
    fn a_machine_that_draws_with_its_processor_has_the_still_sea() {
        let gpu = |is_software_emulated| GpuSpecs {
            is_software_emulated,
            device_name: String::new(),
            driver_name: String::new(),
            driver_info: String::new(),
        };
        assert!(no_graphics_card(Some(gpu(true))));
        assert!(!no_graphics_card(Some(gpu(false))));
        assert!(!no_graphics_card(None), "macOS says nothing");
    }

    /// What a frame of it costs the window's thread, with other distances between two points than
    /// [`CELL`]'s to choose it by. `cargo test --release -p flottille-window --lib sea:: --
    /// --ignored --nocapture`, on the machine that is asked about.
    #[test]
    #[ignore = "a measure, not a check"]
    fn what_a_frame_costs() {
        const FRAMES: u32 = 1500;
        let grey = gpui_kit::black();
        let inks = look::Inks {
            boat: grey,
            small: grey,
            water: grey,
        };
        for width in [764., 1168., 2288.] {
            let mut waters = waters(width);
            let (mut worked, mut built, mut now) = (Duration::ZERO, Duration::ZERO, Instant::now());
            for _ in 0..FRAMES {
                waters.wake();
                now += Duration::from_nanos(33_333_334);
                let start = Instant::now();
                waters.advance(now);
                worked += start.elapsed();
                let start = Instant::now();
                for (path, _) in waters.paths(&inks) {
                    std::hint::black_box(path.build().is_ok());
                }
                built += start.elapsed();
            }
            let us = |time: Duration| time.as_secs_f64() * 1e6 / f64::from(FRAMES);
            println!(
                "{width} px, {} points: {:.0} us worked out, {:.0} us built",
                waters.offs.len(),
                us(worked),
                us(built),
            );
        }
    }
}

//! The bot's face (`flottille_window::face`): round eyes on a chosen head, whose expression
//! follows a state. Each expression draws at each size; a change animates; with reduced motion it
//! jumps to a still; between two of its acts a face asks for no frame, and out of sight for none
//! at all; a reaction plays once; a new head morphs from the old; a list of faces builds a face
//! again only when it moved. On GPUI's test platform, with a desktop of temporary files. The
//! geometry (nothing leaves the head, the glints, the prototype's numbers) is held by the unit
//! tests of `crates/flottille-face`.

use crate::kit_common;

use std::time::Duration;

use flottille_window::face::seen::{colour, seen};
use flottille_window::face::{
    Expression, Face, FaceSize, Glasses, Head, Reaction, Style, Temper, Top,
};
use flottille_window::state::{AgentState, StateIcon, Status};
use gpui_design_system::color::hex;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AppContext as _, Context, Entity, Hsla, InteractiveElement, IntoElement, ParentElement, Render,
    Styled, TestAppContext, VisualTestContext, Window, WindowVisibility, div, px, size,
};
use kit_common::{Desktop, advance, pending_frames};

/// The window initialised on a desktop of temporary files, kept while the test runs.
fn init(cx: &mut TestAppContext) -> Desktop {
    let desktop = Desktop::new(false);
    kit_common::init(cx, desktop.env());
    desktop
}

const SIZES: [(FaceSize, f32); 4] = [
    (FaceSize::Tiny, 16.),
    (FaceSize::Small, 22.),
    (FaceSize::Medium, 40.),
    (FaceSize::Large, 128.),
];

struct Faced {
    head: Head,
    expression: Expression,
    mouth: bool,
    style: Style,
    since: Option<u64>,
    reaction: Option<Reaction>,
}

impl Render for Faced {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let face = Face::new("face", self.head, teal(), self.expression)
            .size(FaceSize::Medium)
            .mouth(self.mouth)
            .style(self.style);
        let face = face.since(self.since).reaction(self.reaction);
        div().p(px(10.)).child(face)
    }
}

fn teal() -> Hsla {
    hex(0x2ec4b6)
}

fn faced(
    expression: Expression,
    reduce: bool,
    cx: &mut TestAppContext,
) -> (Desktop, Entity<Faced>, &mut VisualTestContext) {
    let desktop = init(cx);
    cx.update(|cx| cx.set_reduce_motion(reduce));
    let (view, cx) = cx.add_window_view(move |_, _| Faced {
        head: Head::Squircle,
        expression,
        mouth: false,
        style: Style::default(),
        since: None,
        reaction: None,
    });
    focus(cx);
    cx.update(|window, cx| window.render_frame(cx));
    (desktop, view, cx)
}

fn show(view: &Entity<Faced>, expression: Expression, cx: &mut VisualTestContext) {
    cx.update(|_, cx| {
        view.update(cx, |faced, cx| {
            faced.expression = expression;
            cx.notify();
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
}

fn progress() -> f32 {
    seen("face").expect("the face was drawn")
}

/// Steps of 16 ms over `steps`: whether the window drew a frame in each, and what `read` saw
/// after it.
fn watch<T>(steps: usize, read: impl Fn() -> T, cx: &mut VisualTestContext) -> Vec<(bool, T)> {
    let step = Duration::from_millis(16);
    (0..steps)
        .map(|_| (frames_drawn(step, step, cx) > 0, read()))
        .collect()
}

/// How many of `steps` of 16 ms drew a frame.
fn steps_drawn(steps: usize, cx: &mut VisualTestContext) -> usize {
    let drew = watch(steps, || (), cx);
    drew.iter().filter(|(drew, _)| *drew).count()
}

struct Every;

impl Render for Every {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .children(SIZES.map(|(face_size, side)| {
                div().flex().children(Expression::ALL.map(|expression| {
                    Face::new(
                        format!("face-{side}-{}", expression.name()),
                        Head::Egg,
                        teal(),
                        expression,
                    )
                    .size(face_size)
                }))
            }))
    }
}

#[gpui_kit::test]
fn each_expression_draws_at_each_size(cx: &mut TestAppContext) {
    let _desktop = init(cx);
    let (_, cx) = cx.add_window_view(|_, _| Every);
    cx.simulate_resize(size(px(1600.), px(800.)));
    cx.update(|window, cx| window.render_frame(cx));
    for (_, side) in SIZES {
        for expression in Expression::ALL {
            let id = format!("face-{side}-{}", expression.name());
            let bounds = cx
                .update(|window, _| window.try_find(id.clone()).map(|found| found.bounds()))
                .unwrap_or_else(|| panic!("{id} is drawn"));
            assert_eq!(
                (bounds.size.width, bounds.size.height),
                (px(side), px(side)),
                "{id} is a square of its size"
            );
            assert_eq!(seen(id.clone()), Some(1.0), "{id} is simply there");
            assert!(
                colour(format!("{id}-head")).is_some(),
                "{id} painted its head"
            );
        }
    }
}

#[gpui_kit::test]
fn a_change_animates(cx: &mut TestAppContext) {
    let (_desktop, view, cx) = faced(Expression::Awake, false, cx);
    assert_eq!(progress(), 1.0, "a first expression is simply there");
    assert_eq!(steps_drawn(5, cx), 0, "it did not start from nothing");

    show(&view, Expression::Done, cx);
    advance(cx, Duration::from_millis(200));
    let partway = progress();
    assert!(0.0 < partway && partway < 1.0, "partway: {partway}");
    assert!(steps_drawn(5, cx) > 0, "frames while it changes");

    advance(cx, Duration::from_millis(1500));
    assert_eq!(progress(), 1.0, "there once the change is over");
}

fn mouth() -> f32 {
    seen("face-mouth").expect("the face was drawn")
}

fn give_mouth(view: &Entity<Faced>, mouth: bool, cx: &mut VisualTestContext) {
    cx.update(|_, cx| {
        view.update(cx, |faced, cx| {
            faced.mouth = mouth;
            cx.notify();
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
}

#[gpui_kit::test]
fn a_mouth_turned_on_grows_in_then_rests_and_turned_off_leaves(cx: &mut TestAppContext) {
    // Offline: nothing else moves (asleep breathes now and then).
    let (_desktop, view, cx) = faced(Expression::Offline, false, cx);
    advance(cx, Duration::from_millis(100));
    assert_eq!(mouth(), 0.0, "no mouth by default");

    give_mouth(&view, true, cx);
    advance(cx, Duration::from_millis(200));
    let partway = mouth();
    assert!(0.0 < partway && partway < 0.6, "it fades in: {partway}");
    assert!(steps_drawn(5, cx) > 0, "frames while it grows");
    advance(cx, Duration::from_millis(500));
    assert_eq!(mouth(), 0.6, "there, as dim as offline's line");
    assert_eq!(
        steps_drawn(200, cx),
        0,
        "an offline face with a mouth is at rest"
    );

    give_mouth(&view, false, cx);
    advance(cx, Duration::from_millis(600));
    assert_eq!(mouth(), 0.0, "it leaves");
}

/// How many outlines the face filled.
fn outlines() -> f32 {
    seen("face-outlines").expect("the face was drawn")
}

fn dress(view: &Entity<Faced>, style: Style, cx: &mut VisualTestContext) {
    cx.update(|_, cx| {
        view.update(cx, |faced, cx| {
            faced.style = style;
            cx.notify();
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
}

fn dressed() -> Style {
    Style {
        lashes: true,
        top: Top::Cook,
        glasses: Glasses::Round,
        temper: Some(Temper::Proud),
        ..Style::default()
    }
}

#[gpui_kit::test]
fn what_a_face_wears_grows_in_then_rests_and_leaves(cx: &mut TestAppContext) {
    let (_desktop, view, cx) = faced(Expression::Offline, false, cx);
    advance(cx, Duration::from_millis(100));
    let plain = outlines();

    dress(&view, dressed(), cx);
    assert!(steps_drawn(5, cx) > 0, "frames while it grows");
    advance(cx, Duration::from_millis(1000));
    // Six lashes, four parts of a hat, two panes, their rims, a bridge and two temples.
    assert_eq!(outlines(), plain + 17.0);
    assert_eq!(steps_drawn(200, cx), 0, "at rest once it is there");

    dress(&view, Style::default(), cx);
    assert!(steps_drawn(5, cx) > 0, "frames while it leaves");
    advance(cx, Duration::from_millis(1000));
    assert_eq!(outlines(), plain, "it left");
    assert_eq!(steps_drawn(200, cx), 0);
}

#[gpui_kit::test]
fn what_a_face_wears_with_reduced_motion_is_there_at_once(cx: &mut TestAppContext) {
    let (_desktop, view, cx) = faced(Expression::Awake, true, cx);
    let plain = outlines();
    dress(&view, dressed(), cx);
    assert_eq!(outlines(), plain + 17.0);
    assert_eq!(steps_drawn(5, cx), 0);
}

#[gpui_kit::test]
fn a_mouth_with_reduced_motion_is_there_at_once(cx: &mut TestAppContext) {
    let (_desktop, view, cx) = faced(Expression::Busy, true, cx);
    give_mouth(&view, true, cx);
    assert_eq!(mouth(), 1.0, "at once");
    assert_eq!(steps_drawn(5, cx), 0);
}

#[gpui_kit::test]
fn the_offline_head_is_greyed(cx: &mut TestAppContext) {
    let (_desktop, view, cx) = faced(Expression::Awake, false, cx);
    let lively = colour("face-head").expect("a head");
    show(&view, Expression::Offline, cx);
    advance(cx, Duration::from_millis(2000));
    let offline = colour("face-head").expect("a head");
    assert!(
        offline.s < lively.s * 0.5,
        "offline is grey: {offline:?} from {lively:?}"
    );
    assert!(offline.a < 0.6, "and dim: {offline:?}");
}

#[gpui_kit::test]
fn reduced_motion_jumps_to_a_still(cx: &mut TestAppContext) {
    // The window's rule: with reduced motion, what moves jumps (`docs/reference/gpui.md`).
    let (_desktop, view, cx) = faced(Expression::Awake, true, cx);
    assert_eq!(steps_drawn(5, cx), 0, "no life with reduced motion");

    show(&view, Expression::Error, cx);
    assert_eq!(progress(), 1.0, "the new expression is a still, at once");
    assert_eq!(
        steps_drawn(300, cx),
        0,
        "and no frame after it: no blink, no life"
    );
}

#[gpui_kit::test]
fn an_offline_face_is_at_rest_after_its_change(cx: &mut TestAppContext) {
    let (_desktop, view, cx) = faced(Expression::Busy, false, cx);
    show(&view, Expression::Offline, cx);
    advance(cx, Duration::from_millis(2000));
    assert_eq!(progress(), 1.0);
    assert_eq!(steps_drawn(400, cx), 0, "at rest after its change");
}

#[gpui_kit::test]
fn a_face_at_rest_asks_for_frames_only_while_it_moves(cx: &mut TestAppContext) {
    let (_desktop, _, cx) = faced(Expression::Awake, false, cx);
    // Two minutes: it blinks and lives, and rests most of the time (a third of it in the
    // prototype), its acts drawn at every other tick, its blinks at each.
    let steps = 7500;
    let built = watch(steps, || seen("face-builds").unwrap_or(0.0), cx);
    let drawn = built.iter().filter(|(drew, _)| *drew).count();
    assert!(drawn > steps / 20, "it lives: {drawn} of {steps}");
    assert!(drawn < steps / 8, "and rests: {drawn} of {steps}");
    // A frame drawn is of a move: few build the same drawing again (where a move starts).
    let moved = built_steps(&built).len();
    assert!(
        drawn * 2 <= moved * 3,
        "{drawn} frames for {moved} drawings"
    );
}

#[gpui_kit::test]
fn a_reaction_plays_once_over_its_state(cx: &mut TestAppContext) {
    let (_desktop, view, cx) = faced(Expression::Busy, false, cx);
    let shows = || Expression::ALL[seen("face-shows").expect("the face was drawn") as usize];
    let react = |kind, nth, cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            view.update(cx, |faced, cx| {
                faced.reaction = Some(Reaction { kind, nth });
                cx.notify();
            })
        });
        cx.update(|window, cx| window.render_frame(cx));
    };
    react(Expression::Done, 1, cx);
    assert_eq!(shows(), Expression::Done);
    steps_drawn(125, cx);
    assert_eq!(shows(), Expression::Done, "two seconds in");
    steps_drawn(125, cx);
    assert_eq!(shows(), Expression::Busy, "back to its state");
    // Said again, it is the same one.
    react(Expression::Done, 1, cx);
    assert_eq!(shows(), Expression::Busy, "once");
    react(Expression::Error, 2, cx);
    assert_eq!(shows(), Expression::Error);
    // It asks the user: at once.
    show(&view, Expression::Asking, cx);
    assert_eq!(shows(), Expression::Asking);
    react(Expression::Done, 3, cx);
    assert_eq!(shows(), Expression::Asking, "never over asking");
}

#[gpui_kit::test]
fn a_reaction_with_reduced_motion_is_a_still_that_leaves(cx: &mut TestAppContext) {
    let (_desktop, view, cx) = faced(Expression::Busy, true, cx);
    let shows = || Expression::ALL[seen("face-shows").expect("the face was drawn") as usize];
    cx.update(|_, cx| {
        view.update(cx, |faced, cx| {
            let kind = Expression::Error;
            faced.reaction = Some(Reaction { kind, nth: 1 });
            cx.notify();
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    assert_eq!((shows(), progress()), (Expression::Error, 1.0));
    assert_eq!(steps_drawn(200, cx), 0, "no frame but the one that ends it");
    steps_drawn(60, cx);
    assert_eq!(shows(), Expression::Busy);
}

/// A face under the edge of a box that cuts what leaves it, or in it.
struct Hidden {
    down: f32,
}

impl Render for Hidden {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size(px(100.))
            .overflow_hidden()
            .child(div().pt(px(self.down)).child(Face::new(
                "face",
                Head::Pill,
                teal(),
                Expression::Busy,
            )))
    }
}

#[gpui_kit::test]
fn a_face_out_of_sight_asks_for_no_frame(cx: &mut TestAppContext) {
    let _desktop = init(cx);
    let (view, cx) = cx.add_window_view(|_, _| Hidden { down: 200. });
    focus(cx);
    cx.update(|window, cx| window.render_frame(cx));
    assert_eq!(steps_drawn(300, cx), 0, "under the edge");
    cx.update(|_, cx| {
        view.update(cx, |hidden, cx| {
            hidden.down = 10.;
            cx.notify();
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    assert!(steps_drawn(300, cx) > 70, "back in sight, it lives");
}

/// One frame of a screen at 165 Hz.
const FAST_SCREEN: Duration = Duration::from_nanos(6_060_606);

/// Gives the window the focus, as the user's own has it.
fn focus(cx: &mut VisualTestContext) {
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
}

/// How many frames the window drew over `by`, on a screen that shows one every `step`.
fn frames_drawn(by: Duration, step: Duration, cx: &mut VisualTestContext) -> u64 {
    cx.update(|window, _| window.reset_layout_stats());
    let mut gone = Duration::ZERO;
    while gone < by {
        cx.executor().advance_clock(step);
        cx.run_until_parked();
        pending_frames(cx);
        cx.run_until_parked();
        gone += step;
    }
    cx.update(|window, _| window.layout_stats().frames)
}

/// Eight faces in one expression, each a view of its own, as the sidebar's.
struct Eight(Expression);

impl Render for Eight {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let faces = (0..8).map(|n| {
            let head = Head::REDRAWN[n];
            Face::new(format!("eight-{n}"), head, teal(), self.0)
                .size(FaceSize::Row)
                .mouth(true)
                .view(window, cx)
        });
        div().flex().children(faces.collect::<Vec<_>>())
    }
}

/// How many drawings the eight faces built.
fn eight_built() -> f32 {
    (0..8)
        .filter_map(|n| seen(format!("eight-{n}-builds")))
        .sum()
}

fn eight(
    expression: Expression,
    cx: &mut TestAppContext,
) -> (Desktop, Entity<Eight>, &mut VisualTestContext) {
    let desktop = init(cx);
    let (view, cx) = cx.add_window_view(move |_, _| Eight(expression));
    focus(cx);
    cx.update(|window, cx| window.render_frame(cx));
    (desktop, view, cx)
}

const TEN_SECONDS: Duration = Duration::from_secs(10);

#[gpui_kit::test]
fn the_faces_of_a_window_ask_thirty_frames_a_second_at_most_whatever_the_screen(
    cx: &mut TestAppContext,
) {
    let (_desktop, _, cx) = eight(Expression::Busy, cx);
    for hertz in [60, 165, 240] {
        let screen = Duration::from_secs(1) / hertz;
        let drawn = frames_drawn(TEN_SECONDS, screen, cx);
        assert!(
            (250..=301).contains(&drawn),
            "{drawn} frames in 10 s at {hertz} Hz"
        );
    }
}

#[gpui_kit::test]
fn several_faces_that_move_share_their_frames(cx: &mut TestAppContext) {
    let (_desktop, _, cx) = eight(Expression::Busy, cx);
    let before = eight_built();
    let drawn = frames_drawn(TEN_SECONDS, FAST_SCREEN, cx);
    let built = eight_built() - before;
    assert!(drawn <= 301, "{drawn} frames in 10 s for eight faces");
    // Busy, a face moves most of the time: more than half of the eight are in each frame.
    assert!(
        built > drawn as f32 * 4.0,
        "{built} drawings in {drawn} frames"
    );
}

#[gpui_kit::test]
fn the_faces_of_a_window_without_the_focus_move_at_half_the_pace(cx: &mut TestAppContext) {
    let (_desktop, _, cx) = eight(Expression::Busy, cx);
    cx.deactivate_window();
    let drawn = frames_drawn(TEN_SECONDS, FAST_SCREEN, cx);
    assert!((125..=151).contains(&drawn), "{drawn} frames in 10 s");
    focus(cx);
    let drawn = frames_drawn(TEN_SECONDS, FAST_SCREEN, cx);
    assert!(drawn > 250, "its pace again with the focus: {drawn}");
}

#[gpui_kit::test]
fn a_window_whose_faces_rest_asks_for_no_frame(cx: &mut TestAppContext) {
    let (_desktop, view, cx) = eight(Expression::Offline, cx);
    assert_eq!(frames_drawn(TEN_SECONDS, FAST_SCREEN, cx), 0, "at rest");

    // They move, and nobody sees the window.
    cx.update(|_, cx| {
        view.update(cx, |eight, cx| {
            eight.0 = Expression::Busy;
            cx.notify();
        })
    });
    assert!(
        frames_drawn(TEN_SECONDS, FAST_SCREEN, cx) > 200,
        "they move"
    );
    cx.simulate_visibility_change(WindowVisibility::Hidden);
    // One that paused between two phrases finds out as its next is due.
    frames_drawn(Duration::from_secs(5), FAST_SCREEN, cx);
    assert_eq!(
        frames_drawn(TEN_SECONDS, FAST_SCREEN, cx),
        0,
        "out of sight"
    );
    cx.simulate_visibility_change(WindowVisibility::Visible);
    assert!(
        frames_drawn(TEN_SECONDS, FAST_SCREEN, cx) > 200,
        "seen again, they live"
    );
}

#[gpui_kit::test]
fn a_face_drawn_between_two_ticks_asks_for_nothing_more(cx: &mut TestAppContext) {
    let (_desktop, view, cx) = eight(Expression::Busy, cx);
    cx.update(|window, _| window.reset_layout_stats());
    const STEPS: u64 = 1650;
    for _ in 0..STEPS {
        cx.executor().advance_clock(FAST_SCREEN);
        cx.run_until_parked();
        pending_frames(cx);
        // Drawn again for a reason of the page's own.
        cx.update(|_, cx| view.update(cx, |_, cx| cx.notify()));
        cx.run_until_parked();
    }
    let drawn = cx.update(|window, _| window.layout_stats().frames);
    assert!(
        drawn - STEPS <= 301,
        "{} frames in 10 s beside the page's own",
        drawn - STEPS
    );
}

/// A busy face beside the spinner and the pulsing dot of two sessions.
struct Beside(Vec<Entity<StateIcon>>);

impl Render for Beside {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let face = Face::new("face", Head::Dome, teal(), Expression::Busy).view(window, cx);
        div().flex().child(face).children(self.0.iter().cloned())
    }
}

#[gpui_kit::test]
fn the_marks_that_last_turn_on_the_tick_of_the_faces(cx: &mut TestAppContext) {
    let _desktop = init(cx);
    let (_, cx) = cx.add_window_view(|_, cx| {
        Beside(
            [AgentState::Running, AgentState::NeedsYou]
                .map(|state| {
                    let status = cx.new(|_| Status::new(state));
                    cx.new(|cx| StateIcon::new(status, cx))
                })
                .into(),
        )
    });
    focus(cx);
    let drawn = frames_drawn(TEN_SECONDS, FAST_SCREEN, cx);
    assert!(
        (250..=301).contains(&drawn),
        "{drawn} frames in 10 s for a face, a spinner and a pulse"
    );
}

/// How many frames a second eight faces are drawn in, in `expression`, over a minute.
fn pace_of_eight(expression: Expression, cx: &mut TestAppContext) -> u64 {
    let (_desktop, _, cx) = eight(expression, cx);
    let (before, began) = (eight_built(), std::time::Instant::now());
    let drawn = frames_drawn(Duration::from_secs(60), Duration::from_millis(16), cx);
    let took = began.elapsed();
    let built = eight_built() - before;
    println!(
        "eight faces {}: {drawn} frames a minute, {:.1} faces a frame drawn, {:.0} us a face",
        expression.name(),
        built / drawn.max(1) as f32,
        took.as_micros() as f32 / built.max(1.0),
    );
    drawn / 60
}

#[gpui_kit::test]
fn what_eight_faces_cost_at_rest_and_at_work(cx: &mut TestAppContext) {
    // Printed for the pull request (`--nocapture`). At rest each moves a third of the time, so
    // eight together most of it; off, never.
    assert!(pace_of_eight(Expression::Awake, cx) <= 30);
    assert!(pace_of_eight(Expression::Busy, cx) > 26);
    assert!(pace_of_eight(Expression::Unread, cx) > 26);
    pace_of_eight(Expression::Waiting, cx);
    assert_eq!(pace_of_eight(Expression::Offline, cx), 0);
}

#[gpui_kit::test]
fn a_new_head_morphs_from_the_old(cx: &mut TestAppContext) {
    let (_desktop, view, cx) = faced(Expression::Busy, false, cx);
    assert_eq!(seen("face-head"), Some(1.0));
    cx.update(|_, cx| {
        view.update(cx, |faced, cx| {
            faced.head = Head::Egg;
            cx.notify();
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    advance(cx, Duration::from_millis(200));
    let morphing = seen("face-head").expect("a head");
    assert!(0.0 < morphing && morphing < 1.0, "morphing: {morphing}");
    advance(cx, Duration::from_millis(400));
    assert_eq!(seen("face-head"), Some(1.0));
}

/// Each face of `ids`, in `expression`.
struct Pair {
    ids: [&'static str; 2],
    expression: Expression,
}

impl Render for Pair {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let expression = self.expression;
        div().flex().children(
            self.ids
                .map(|id| Face::new(id, Head::Circle, teal(), expression)),
        )
    }
}

/// When each blink began, in steps: where the lid leaves 0.
fn blink_starts(seen_lids: &[(bool, f32)]) -> Vec<usize> {
    (1..seen_lids.len())
        .filter(|&i| seen_lids[i].1 > 0.0 && seen_lids[i - 1].1 == 0.0)
        .collect()
}

#[gpui_kit::test]
fn blinks_happen_at_irregular_intervals(cx: &mut TestAppContext) {
    let (_desktop, _, cx) = faced(Expression::Awake, false, cx);
    // A minute of a still face.
    let lids = watch(3750, || seen("face-blink").unwrap_or(0.0), cx);
    let starts = blink_starts(&lids);
    assert!(starts.len() >= 8, "it blinks: {starts:?}");
    let gaps: Vec<usize> = starts.windows(2).map(|w| w[1] - w[0]).collect();
    let (shortest, longest) = (gaps.iter().min().unwrap(), gaps.iter().max().unwrap());
    assert!(
        longest - shortest > 60,
        "never on a beat: gaps of {gaps:?} steps"
    );
}

/// The steps where the head moves: its tilt differs from the step before.
fn turning(tilts: &[(bool, f32)]) -> Vec<usize> {
    (1..tilts.len())
        .filter(|&i| (tilts[i].1 - tilts[i - 1].1).abs() > 1e-4)
        .collect()
}

#[gpui_kit::test]
fn two_faces_at_rest_are_not_in_step(cx: &mut TestAppContext) {
    let _desktop = init(cx);
    let (_, cx) = cx.add_window_view(|_, _| Pair {
        ids: ["one", "two"],
        expression: Expression::Awake,
    });
    cx.update(|window, cx| window.render_frame(cx));
    let read = |id: &'static str| seen(id).unwrap_or(0.0);
    let seen_all = watch(
        1250,
        || {
            (
                read("one-blink"),
                read("two-blink"),
                read("one-tilt"),
                read("two-tilt"),
            )
        },
        cx,
    );
    let pick = |f: fn(&(f32, f32, f32, f32)) -> f32| -> Vec<(bool, f32)> {
        seen_all.iter().map(|(a, v)| (*a, f(v))).collect()
    };
    let (blinks_one, blinks_two) = (blink_starts(&pick(|v| v.0)), blink_starts(&pick(|v| v.1)));
    let (moves_one, moves_two) = (
        runs(&turning(&pick(|v| v.2))),
        runs(&turning(&pick(|v| v.3))),
    );
    assert!(
        !blinks_one.is_empty() && !blinks_two.is_empty(),
        "both blink"
    );
    assert_ne!(blinks_one, blinks_two, "never blinking together");
    assert!(
        !moves_one.is_empty() && !moves_two.is_empty(),
        "both glance"
    );
    assert_ne!(
        moves_one.iter().map(|m| m.0).collect::<Vec<_>>(),
        moves_two.iter().map(|m| m.0).collect::<Vec<_>>(),
        "nor glancing together"
    );
}

/// The steps where a face's drawing was built again: its pose moved.
fn built_steps(builds: &[(bool, f32)]) -> Vec<usize> {
    (1..builds.len())
        .filter(|&i| builds[i].1 > builds[i - 1].1)
        .collect()
}

/// A row of a list, named `row`, whose face has the same local id as every other row's.
struct Row {
    row: &'static str,
}

impl Render for Row {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .id(self.row)
            .child(Face::new("face", Head::Circle, teal(), Expression::Awake))
    }
}

#[gpui_kit::test]
fn faces_with_the_same_local_id_in_different_rows_are_not_in_step(cx: &mut TestAppContext) {
    let _desktop = init(cx);
    // `seen` knows a face by its local id: one row at a time, each over the same 20 s from its
    // first frame.
    let mut starts = Vec::new();
    for row in ["row-one", "row-two"] {
        let (_, cx) = cx.add_window_view(move |_, _| Row { row });
        cx.update(|window, cx| window.render_frame(cx));
        let lids = watch(1250, || seen("face-blink").unwrap_or(0.0), cx);
        starts.push(blink_starts(&lids));
    }
    assert!(!starts[0].is_empty(), "the first blinks: {starts:?}");
    assert_ne!(starts[0], starts[1], "the rows blink at their own times");
}

#[gpui_kit::test]
fn a_still_face_woken_before_its_blink_is_woken_again(cx: &mut TestAppContext) {
    let _desktop = init(cx);
    // A timer may wake a face a rounding before its blink is due: it must be set again, for
    // every seed, and not leave the face still for good.
    for row in ["a", "b", "c", "d", "e", "f"] {
        let (_, cx) = cx.add_window_view(move |_, _| Row { row });
        cx.update(|window, cx| window.render_frame(cx));
        let lids = watch(1250, || seen("face-blink").unwrap_or(0.0), cx);
        let starts = blink_starts(&lids);
        assert!(starts.len() >= 3, "row {row} keeps blinking: {starts:?}");
    }
}

/// Twenty rows of still faces in one view, as the sidebar's bots: the view is drawn again
/// whenever one of them blinks or moves.
struct List;

impl Render for List {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().flex().flex_col().children((0..20).map(|row| {
            Face::new(
                format!("bot-{row}"),
                Head::REDRAWN[row % Head::REDRAWN.len()],
                teal(),
                Expression::Awake,
            )
        }))
    }
}

fn builds() -> f32 {
    (0..20)
        .map(|row| seen(format!("bot-{row}-builds")).unwrap_or(0.0))
        .sum()
}

#[gpui_kit::test]
fn a_list_of_faces_rebuilds_a_face_only_when_its_pose_changed(cx: &mut TestAppContext) {
    let _desktop = init(cx);
    let (view, cx) = cx.add_window_view(|_, _| List);
    focus(cx);
    cx.simulate_resize(size(px(200.), px(800.)));
    cx.update(|window, cx| window.render_frame(cx));
    let first = builds();
    assert!(first >= 20.0, "each face built once: {first}");

    // The view drawn again with nothing moved: no face is built again.
    for _ in 0..10 {
        cx.update(|_, cx| view.update(cx, |_, cx| cx.notify()));
        cx.update(|window, cx| window.render_frame(cx));
    }
    assert_eq!(builds(), first, "nothing moved, nothing built");

    // Ten seconds of a list at rest but for blinks and glances: the view is drawn for each, a
    // face built only for its own.
    let (mut drawn, mut built) = (0usize, 0.0f32);
    for _ in 0..625 {
        let before = builds();
        drawn += steps_drawn(1, cx);
        built += builds() - before;
    }
    assert!(drawn > 0, "the faces moved");
    assert!(
        (built as usize) < drawn * 20 / 2,
        "a face is built only when it moved: {built} for {drawn} frames of 20 faces"
    );
}

/// The runs of steps in `steps`, as (first, last): steps less than 160 ms apart are one move
/// (the head eases in after the eyes, by less than the threshold of `turning` at first).
fn runs(steps: &[usize]) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    for &s in steps {
        match out.last_mut() {
            Some(run) if s <= run.1 + 10 => run.1 = s,
            _ => out.push((s, s)),
        }
    }
    out
}

/// Seven hundred faces of their own ids, at 14 px: more than the notes keep.
struct Crowd;

impl Render for Crowd {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().flex().flex_wrap().children((0..700).map(|n| {
            Face::new(format!("crowd-{n}"), Head::Pill, teal(), Expression::Asleep)
                .size(FaceSize::Mini)
        }))
    }
}

#[gpui_kit::test]
fn the_notes_of_many_faces_never_grow_without_bound(cx: &mut TestAppContext) {
    let _desktop = init(cx);
    let (_, cx) = cx.add_window_view(|_, _| Crowd);
    cx.simulate_resize(size(px(1600.), px(1200.)));
    cx.update(|window, cx| window.render_frame(cx));
    let noted = flottille_window::face::seen::noted();
    assert!(noted > 0, "the faces noted what they drew");
    assert!(noted <= 4096, "bounded: {noted}");
}

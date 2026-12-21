//! The bot's face (`flottille_window::face`): round eyes on a chosen head, whose expression
//! follows a state. Each expression draws at each size; a change animates; with reduced motion it
//! jumps to a still; a still face is at rest once its change is over, but for its
//! blinks and a small movement of its head now and then; an alive one keeps its idle life; a new
//! head morphs from the old; a list of faces builds a face again only when it moved. On GPUI's test platform, with a desktop of temporary files. The
//! geometry (nothing leaves the head, the glints, the prototype's numbers) is held by the unit
//! tests of `crates/flottille-window/src/face`.

use crate::kit_common;

use std::time::Duration;

use flottille_window::face::seen::{colour, seen};
use flottille_window::face::{Expression, Face, FaceSize, Head};
use gpui_design_system::color::hex;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    Context, Entity, Hsla, InteractiveElement, IntoElement, ParentElement, Render, Styled,
    TestAppContext, VisualTestContext, Window, div, px, size,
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
    alive: bool,
    mouth: bool,
}

impl Render for Faced {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let face = Face::new("face", self.head, teal(), self.expression)
            .size(FaceSize::Medium)
            .mouth(self.mouth);
        div()
            .p(px(10.))
            .child(if self.alive { face.alive() } else { face })
    }
}

fn teal() -> Hsla {
    hex(0x2ec4b6)
}

fn faced(
    expression: Expression,
    alive: bool,
    reduce: bool,
    cx: &mut TestAppContext,
) -> (Desktop, Entity<Faced>, &mut VisualTestContext) {
    let desktop = init(cx);
    cx.update(|cx| cx.set_reduce_motion(reduce));
    let (view, cx) = cx.add_window_view(move |_, _| Faced {
        head: Head::Squircle,
        expression,
        alive,
        mouth: false,
    });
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

/// How many of `steps` frames of 16 ms asked for another frame.
fn frames_asked(steps: usize, cx: &mut VisualTestContext) -> usize {
    let mut asked = 0;
    for _ in 0..steps {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.run_until_parked();
        if pending_frames(cx) > 0 {
            asked += 1;
        }
    }
    asked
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
    let (_desktop, view, cx) = faced(Expression::Thinking, false, false, cx);
    assert_eq!(progress(), 1.0, "a first expression is simply there");
    assert_eq!(pending_frames(cx), 0, "it did not start from nothing");

    show(&view, Expression::Done, cx);
    advance(cx, Duration::from_millis(200));
    let partway = progress();
    assert!(0.0 < partway && partway < 1.0, "partway: {partway}");
    assert!(pending_frames(cx) > 0, "frames while it changes");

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
    let (_desktop, view, cx) = faced(Expression::Offline, false, false, cx);
    advance(cx, Duration::from_millis(100));
    assert_eq!(mouth(), 0.0, "no mouth by default");

    give_mouth(&view, true, cx);
    advance(cx, Duration::from_millis(200));
    let partway = mouth();
    assert!(0.0 < partway && partway < 0.6, "it fades in: {partway}");
    assert!(pending_frames(cx) > 0, "frames while it grows");
    advance(cx, Duration::from_millis(500));
    assert_eq!(mouth(), 0.6, "there, as dim as offline's line");
    assert_eq!(
        frames_asked(200, cx),
        0,
        "an offline face with a mouth is at rest"
    );

    give_mouth(&view, false, cx);
    advance(cx, Duration::from_millis(600));
    assert_eq!(mouth(), 0.0, "it leaves");
}

#[gpui_kit::test]
fn a_mouth_with_reduced_motion_is_there_at_once(cx: &mut TestAppContext) {
    let (_desktop, view, cx) = faced(Expression::Busy, false, true, cx);
    give_mouth(&view, true, cx);
    assert_eq!(mouth(), 1.0, "at once");
    assert_eq!(pending_frames(cx), 0);
}

#[gpui_kit::test]
fn the_offline_head_is_greyed(cx: &mut TestAppContext) {
    let (_desktop, view, cx) = faced(Expression::Thinking, false, false, cx);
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
    let (_desktop, view, cx) = faced(Expression::Thinking, true, true, cx);
    assert_eq!(pending_frames(cx), 0, "no idle life with reduced motion");

    show(&view, Expression::Error, cx);
    assert_eq!(progress(), 1.0, "the new expression is a still, at once");
    assert_eq!(pending_frames(cx), 0, "and no frame after it");
    assert_eq!(frames_asked(300, cx), 0, "no blink, no life after");
}

#[gpui_kit::test]
fn a_still_face_is_at_rest_after_its_change(cx: &mut TestAppContext) {
    // Offline never blinks nor breathes: once offline, a still face asks for no frame at all.
    let (_desktop, view, cx) = faced(Expression::Thinking, false, false, cx);
    show(&view, Expression::Offline, cx);
    advance(cx, Duration::from_millis(1700));
    assert_eq!(progress(), 1.0);
    assert_eq!(pending_frames(cx), 0, "at rest after its change");
    assert_eq!(frames_asked(400, cx), 0, "and stays at rest");

    // Thinking blinks and glances: frames only for them, and the blinks still come.
    show(&view, Expression::Thinking, cx);
    advance(cx, Duration::from_millis(1000));
    let mut blinked = 0.0f32;
    let mut asked = 0;
    let steps = 600;
    for _ in 0..steps {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.run_until_parked();
        if pending_frames(cx) > 0 {
            asked += 1;
        }
        blinked = blinked.max(seen("face-blink").unwrap_or(0.0));
    }
    assert!(blinked > 0.9, "a still face still blinks: {blinked}");
    assert!(
        asked < steps / 3,
        "frames only while it blinks or glances: {asked} of {steps}"
    );
}

#[gpui_kit::test]
fn an_alive_face_keeps_its_idle_life(cx: &mut TestAppContext) {
    let (_desktop, _, cx) = faced(Expression::Asleep, true, false, cx);
    assert_eq!(frames_asked(120, cx), 120, "it breathes on every frame");
}

#[gpui_kit::test]
fn a_still_face_loading_keeps_its_wave(cx: &mut TestAppContext) {
    let (_desktop, _, cx) = faced(Expression::Loading, false, false, cx);
    assert_eq!(frames_asked(120, cx), 120, "loading is the indicator");
}

#[gpui_kit::test]
fn a_new_head_morphs_from_the_old(cx: &mut TestAppContext) {
    let (_desktop, view, cx) = faced(Expression::Busy, false, false, cx);
    assert_eq!(seen("face-head"), Some(1.0));
    cx.update(|_, cx| {
        view.update(cx, |faced, cx| {
            faced.head = Head::Cloud;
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

/// Each face of `ids`, still or alive, in `expression`.
struct Pair {
    ids: [&'static str; 2],
    alive: bool,
    expression: Expression,
}

impl Render for Pair {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (alive, expression) = (self.alive, self.expression);
        div().flex().children(self.ids.map(|id| {
            let face = Face::new(id, Head::Circle, teal(), expression);
            if alive { face.alive() } else { face }
        }))
    }
}

/// Steps of 16 ms over `steps`: whether each asked for a frame, and what `read` saw after it.
fn watch<T>(steps: usize, read: impl Fn() -> T, cx: &mut VisualTestContext) -> Vec<(bool, T)> {
    (0..steps)
        .map(|_| {
            cx.executor().advance_clock(Duration::from_millis(16));
            cx.run_until_parked();
            let asked = pending_frames(cx) > 0;
            (asked, read())
        })
        .collect()
}

/// When each blink began, in steps: where the lid leaves 0.
fn blink_starts(seen_lids: &[(bool, f32)]) -> Vec<usize> {
    (1..seen_lids.len())
        .filter(|&i| seen_lids[i].1 > 0.0 && seen_lids[i - 1].1 == 0.0)
        .collect()
}

#[gpui_kit::test]
fn blinks_happen_at_irregular_intervals(cx: &mut TestAppContext) {
    let (_desktop, _, cx) = faced(Expression::Thinking, false, false, cx);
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

/// A minute of a still face in `expression`: no frame asked out of a blink or a move of its
/// head, and the blinks and moves it made.
fn no_frame_between_events(
    expression: Expression,
    cx: &mut TestAppContext,
) -> (Vec<usize>, Vec<(usize, usize)>) {
    let (_desktop, _, cx) = faced(expression, false, false, cx);
    let read = || {
        (
            seen("face-blink").unwrap_or(0.0),
            seen("face-tilt").unwrap_or(0.0),
        )
    };
    let seen_both = watch(3750, read, cx);
    let lids: Vec<(bool, f32)> = seen_both.iter().map(|&(a, (lid, _))| (a, lid)).collect();
    let tilts: Vec<(bool, f32)> = seen_both.iter().map(|&(a, (_, tilt))| (a, tilt)).collect();
    let moves = turning(&tilts);
    for (i, (asked, _)) in lids.iter().enumerate() {
        // A blink asks for the frame that starts it and the one that ends it, and a double
        // blink for the 120 ms (8 frames) between its two; a glance for each frame the head
        // moves, the one after, and those of the eyes leading it by 80 ms and more (the head
        // eases in slowly).
        let blinking = lids[i.saturating_sub(8)..(i + 3).min(lids.len())]
            .iter()
            .any(|(_, lid)| *lid > 0.0);
        let moving = moves.iter().any(|&m| m + 2 >= i && m <= i + 10);
        assert!(
            !asked || blinking || moving,
            "{expression:?}: a frame asked at step {i}, out of a blink or a move"
        );
    }
    (blink_starts(&lids), runs(&moves))
}

#[gpui_kit::test]
fn a_still_face_draws_no_frame_between_blinks(cx: &mut TestAppContext) {
    let (blinks, _) = no_frame_between_events(Expression::Thinking, cx);
    assert!(!blinks.is_empty(), "it blinks");
}

#[gpui_kit::test]
fn a_still_awake_face_draws_no_frame_between_its_events(cx: &mut TestAppContext) {
    let (blinks, moves) = no_frame_between_events(Expression::Awake, cx);
    assert!(!blinks.is_empty(), "it blinks: {blinks:?}");
    assert!(!moves.is_empty(), "it glances: {moves:?}");
}

#[gpui_kit::test]
fn a_still_awake_face_blinks_and_glances_within_a_bounded_time(cx: &mut TestAppContext) {
    let (_desktop, _, cx) = faced(Expression::Awake, false, false, cx);
    // Its eyes are open: the lids at rest leave them whole.
    assert_eq!(seen("face-blink"), Some(0.0));
    // Twenty seconds of a still awake face, sampled every 16 ms.
    let read = || {
        (
            seen("face-blink").unwrap_or(0.0),
            seen("face-tilt").unwrap_or(0.0),
        )
    };
    let seen_both = watch(1250, read, cx);
    let lids: Vec<(bool, f32)> = seen_both.iter().map(|&(a, (lid, _))| (a, lid)).collect();
    let tilts: Vec<(bool, f32)> = seen_both.iter().map(|&(a, (_, tilt))| (a, tilt)).collect();
    let blinks = blink_starts(&lids);
    let glances = runs(&turning(&tilts));
    // A first blink within 2.5 s, then one every 7 s at most; a glance every 8 s at most.
    assert!(
        blinks.first().is_some_and(|&b| b <= 160),
        "a first blink soon: {blinks:?}"
    );
    assert!(
        blinks.windows(2).all(|w| w[1] - w[0] <= 440),
        "blinks a few seconds apart: {blinks:?}"
    );
    assert!(blinks.len() >= 3, "it keeps blinking: {blinks:?}");
    assert!(
        glances.first().is_some_and(|g| g.0 <= 510),
        "a first glance within 8 s: {glances:?}"
    );
    assert!(
        glances.windows(2).all(|w| w[1].0 - w[0].0 <= 520),
        "glances a few seconds apart: {glances:?}"
    );
    assert!(glances.len() >= 2, "it keeps glancing: {glances:?}");
}

#[gpui_kit::test]
fn two_still_awake_faces_are_not_in_step(cx: &mut TestAppContext) {
    let _desktop = init(cx);
    let (_, cx) = cx.add_window_view(|_, _| Pair {
        ids: ["one", "two"],
        alive: false,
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

#[gpui_kit::test]
fn a_still_asleep_face_breathes_now_and_then(cx: &mut TestAppContext) {
    let (_desktop, _, cx) = faced(Expression::Asleep, false, false, cx);
    // Forty seconds of a still asleep face.
    let builds = watch(2500, || seen("face-builds").unwrap_or(0.0), cx);
    let built = built_steps(&builds);
    let breaths = runs(&built);
    assert!(breaths.len() >= 3, "it breathes now and then: {breaths:?}");
    for (first, last) in &breaths {
        // One slow breath, about 4.3 s.
        assert!(
            (150..=290).contains(&(last - first)),
            "a slow breath: {breaths:?}"
        );
    }
    let rests: Vec<usize> = breaths.windows(2).map(|w| w[1].0 - w[0].1).collect();
    assert!(
        rests.iter().all(|&rest| rest >= 120),
        "still between breaths: {breaths:?}"
    );
    // No frame between them.
    for (i, (asked, _)) in builds.iter().enumerate() {
        let breathing = breaths
            .iter()
            .any(|&(first, last)| first <= i + 1 && i <= last + 1);
        assert!(
            !asked || breathing,
            "a frame asked at step {i}, out of a breath: {breaths:?}"
        );
    }
}

#[gpui_kit::test]
fn two_faces_seeded_differently_are_not_in_step(cx: &mut TestAppContext) {
    let _desktop = init(cx);
    let (_, cx) = cx.add_window_view(|_, _| Pair {
        ids: ["one", "two"],
        alive: true,
        expression: Expression::Thinking,
    });
    cx.update(|window, cx| window.render_frame(cx));
    let both = || {
        let read = |id: &'static str| seen(id).unwrap_or(f32::NAN);
        (
            read("one-tilt"),
            read("two-tilt"),
            read("one-blink"),
            read("two-blink"),
        )
    };
    let mut tilts = Vec::new();
    let mut blinks = (Vec::new(), Vec::new());
    for i in 0..1250 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.run_until_parked();
        cx.update(|window, cx| window.simulate_next_frame(cx));
        let (one, two, blink_one, blink_two) = both();
        if i % 25 == 0 {
            tilts.push((one, two));
        }
        blinks.0.push((false, blink_one));
        blinks.1.push((false, blink_two));
    }
    assert!(
        tilts
            .iter()
            .all(|(one, two)| one.is_finite() && two.is_finite()),
        "each notes its tilt"
    );
    let apart = tilts
        .iter()
        .filter(|(one, two)| (one - two).abs() > 0.05)
        .count();
    assert!(
        apart > tilts.len() * 3 / 4,
        "the heads move apart: {tilts:?}"
    );
    let one_tilts: Vec<f32> = tilts.iter().map(|t| t.0).collect();
    let swing = one_tilts.iter().fold(f32::MIN, |a, &b| a.max(b))
        - one_tilts.iter().fold(f32::MAX, |a, &b| a.min(b));
    assert!(swing > 0.5, "a head moves: {swing}");
    assert_ne!(
        blink_starts(&blinks.0),
        blink_starts(&blinks.1),
        "nor blink together"
    );
}

/// A row of a list, named `row`, whose face has the same local id as every other row's.
struct Row {
    row: &'static str,
}

impl Render for Row {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().id(self.row).child(Face::new(
            "face",
            Head::Circle,
            teal(),
            Expression::Thinking,
        ))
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
                Head::ALL[row % Head::ALL.len()],
                teal(),
                Expression::Thinking,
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
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.run_until_parked();
        if pending_frames(cx) > 0 {
            drawn += 1;
        }
        built += builds() - before;
    }
    assert!(drawn > 0, "the faces moved");
    assert!(
        (built as usize) < drawn * 20 / 4,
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

#[gpui_kit::test]
fn a_still_face_moves_its_head_now_and_then(cx: &mut TestAppContext) {
    for expression in [Expression::Thinking, Expression::Done] {
        let (_desktop, _, cx) = faced(expression, false, false, cx);
        // Half a minute of a still face.
        let tilts = watch(1875, || seen("face-tilt").unwrap_or(0.0), cx);
        let moves = runs(&turning(&tilts));
        assert!(
            moves.len() >= 3,
            "{expression:?}: the head moves now and then: {moves:?}"
        );
        for (first, last) in &moves {
            assert!(
                last - first <= 60,
                "{expression:?}: a move lasts about 0.8 s: {moves:?}"
            );
        }
        let rests: Vec<usize> = moves.windows(2).map(|w| w[1].0 - w[0].1).collect();
        assert!(
            rests.iter().all(|&rest| rest >= 120),
            "{expression:?}: a few seconds apart: {moves:?}"
        );
        // A glance moves for about a second every 3 to 8 s, and a blink: a quarter to a third of
        // the frames, as the seed has it; `a_still_face_draws_no_frame_between_blinks` holds
        // that none falls between them.
        let asked = tilts.iter().filter(|(asked, _)| *asked).count();
        assert!(
            asked < tilts.len() / 3,
            "{expression:?}: frames only while it moves or blinks: {asked}"
        );
    }
}

#[gpui_kit::test]
fn a_still_blocked_face_fumes_again(cx: &mut TestAppContext) {
    let (_desktop, _, cx) = faced(Expression::Blocked, false, false, cx);
    // Twenty seconds of a still face, blocked from the start.
    let tilts = watch(1250, || seen("face-tilt").unwrap_or(0.0), cx);
    let fumes = runs(&turning(&tilts));
    assert!(fumes.len() >= 3, "it fumes again and again: {fumes:?}");
    // The fume every 2.6 to 5 s: 162 to 313 steps from the start of one to the next.
    for w in fumes.windows(2) {
        let every = w[1].0 - w[0].0;
        assert!((155..=320).contains(&every), "every 2.6 to 5 s: {fumes:?}");
    }
    let asked = tilts.iter().filter(|(asked, _)| *asked).count();
    assert!(
        asked < tilts.len() / 4,
        "frames only while it fumes: {asked}"
    );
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

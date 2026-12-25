//! The state vocabulary, on GPUI's test platform: "each state renders its icon and pill", "a
//! state change on a shared model updates every component reading it", "with nothing running or
//! waiting, no frame is requested after the animations end".

use crate::kit_common;

use std::time::Duration;

use kit_common::{Desktop, advance, count_redraws, init, pending_frames};

use flottille_window::state::{AgentState, Pill, StateIcon, Status, icon_id, pill_id};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AppContext as _, Context, Entity, IntoElement, ParentElement, Render, Styled, TestAppContext,
    VisualTestContext, Window, div, point, prelude::*, px, size,
};

/// A board of components all reading the same models.
struct Board {
    icons: Vec<Entity<StateIcon>>,
    pills: Vec<Entity<Pill>>,
}

impl Render for Board {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .children(self.icons.iter().cloned())
            .children(self.pills.iter().cloned())
    }
}

fn board<'a>(
    statuses: &[Entity<Status>],
    copies: usize,
    cx: &'a mut TestAppContext,
) -> (Entity<Board>, &'a mut VisualTestContext) {
    let statuses = statuses.to_vec();
    cx.add_window_view(move |_, cx| {
        let mut icons = Vec::new();
        let mut pills = Vec::new();
        for status in &statuses {
            for _ in 0..copies {
                icons.push(cx.new(|cx| StateIcon::new(status.clone(), cx)));
                pills.push(cx.new(|cx| Pill::new(status.clone(), cx)));
            }
        }
        Board { icons, pills }
    })
}

#[gpui_kit::test]
fn each_state_renders_its_icon_and_pill(cx: &mut TestAppContext) {
    init(cx, Desktop::new(false).env());
    let statuses: Vec<_> = AgentState::ALL
        .iter()
        .map(|&state| cx.new(|_| Status::new(state)))
        .collect();
    let (_board, cx) = board(&statuses, 1, cx);
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    for state in AgentState::ALL {
        let label = state.label().to_lowercase();
        let icon = cx.update(|window, _| window.find(icon_id(state)));
        assert_eq!(icon.label(), Some(label.as_str()), "{state:?} icon");
        let pill = cx.update(|window, _| window.find(pill_id(state)));
        assert_eq!(pill.label(), Some(label.as_str()), "{state:?} pill");
    }
}

#[gpui_kit::test]
fn a_state_change_on_a_shared_model_updates_every_component(cx: &mut TestAppContext) {
    init(cx, Desktop::new(false).env());
    let status = cx.new(|_| Status::new(AgentState::Running));
    let (_board, cx) = board(std::slice::from_ref(&status), 3, cx);
    cx.update(|window, cx| window.render_frame(cx));
    assert_eq!(
        cx.update(|w, _| w.find_all(icon_id(AgentState::Running)).len()),
        3
    );
    assert_eq!(
        cx.update(|w, _| w.find_all(pill_id(AgentState::Running)).len()),
        3
    );

    cx.update(|_, cx| status.update(cx, |s, cx| s.set(AgentState::NeedsYou, cx)));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    assert_eq!(
        cx.update(|w, _| w.find_all(icon_id(AgentState::NeedsYou)).len()),
        3
    );
    assert_eq!(
        cx.update(|w, _| w.find_all(pill_id(AgentState::NeedsYou)).len()),
        3
    );
    assert!(
        cx.update(|w, _| w.try_find(icon_id(AgentState::Running)))
            .is_none()
    );
    assert!(
        cx.update(|w, _| w.try_find(pill_id(AgentState::Running)))
            .is_none()
    );
}

#[gpui_kit::test]
fn with_nothing_running_or_waiting_no_frame_is_requested_after_the_animations_end(
    cx: &mut TestAppContext,
) {
    init(cx, Desktop::new(false).env());
    let status = cx.new(|_| Status::new(AgentState::Running));
    let (board, cx) = board(std::slice::from_ref(&status), 1, cx);
    let (icon, pill) = board.read_with(cx, |b, _| (b.icons[0].clone(), b.pills[0].clone()));
    let icon_redraws = count_redraws(&icon, cx);

    // Running: the spinner turns with nothing drawn again, or once a second.
    advance(cx, Duration::from_secs(1));
    let turning = icon_redraws.get();
    assert!(
        turning <= 2,
        "a running spinner is not drawn again to turn: {turning} times in 1 s"
    );

    // Completed: the new icon and pill swap in, then everything stops.
    cx.update(|_, cx| status.update(cx, |s, cx| s.set(AgentState::Completed, cx)));
    advance(cx, Duration::from_millis(400));
    let pill_redraws = count_redraws(&pill, cx);
    let (icons_at_rest, pills_at_rest) = (icon_redraws.get(), pill_redraws.get());
    advance(cx, Duration::from_secs(5));
    assert_eq!(
        icon_redraws.get(),
        icons_at_rest,
        "the icon is redrawn at rest"
    );
    assert_eq!(
        pill_redraws.get(),
        pills_at_rest,
        "the pill is redrawn at rest"
    );
    assert_eq!(pending_frames(cx), 0, "a frame is requested at rest");
}

#[gpui_kit::test]
fn with_reduced_motion_a_state_change_is_there_at_full_size_at_once(cx: &mut TestAppContext) {
    init(cx, Desktop::new(false).env());
    cx.update(|cx| cx.set_reduce_motion(true));
    let status = cx.new(|_| Status::new(AgentState::Running));
    let (board, cx) = board(std::slice::from_ref(&status), 1, cx);
    let pill = board.read_with(cx, |b, _| b.pills[0].clone());

    let pill_redraws = count_redraws(&pill, cx);
    cx.update(|_, cx| status.update(cx, |s, cx| s.set(AgentState::Completed, cx)));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    let full = cx.update(|w, _| w.find(pill_id(AgentState::Completed)).bounds());
    assert!(
        full.size.height >= px(17.),
        "the pill is at full size: {full:?}"
    );
    assert_eq!(pending_frames(cx), 0);
    let after_change = pill_redraws.get();
    advance(cx, Duration::from_secs(1));
    assert_eq!(pill_redraws.get(), after_change);
}

#[gpui_kit::test]
fn with_reduced_motion_the_spinner_is_still(cx: &mut TestAppContext) {
    init(cx, Desktop::new(false).env());
    let status = cx.new(|_| Status::new(AgentState::Running));
    let (board, cx) = board(std::slice::from_ref(&status), 1, cx);
    let icon = board.read_with(cx, |b, _| b.icons[0].clone());
    cx.update(|window, cx| window.render_frame(cx));
    assert!(cx.update(|_, cx| icon.read(cx).turns(cx)), "it turns");

    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.update(|window, cx| window.render_frame(cx));
    advance(cx, Duration::from_secs(2));
    assert!(!cx.update(|_, cx| icon.read(cx).turns(cx)), "it is still");
    let redraws = count_redraws(&icon, cx);
    advance(cx, Duration::from_secs(5));
    assert_eq!(redraws.get(), 0, "and never drawn again");
}

/// A long page that scrolls, a state's icon at its top.
struct Scrolled(Entity<StateIcon>);

impl Render for Scrolled {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let lines = (0..60).map(|n| div().h(px(30.)).child(format!("line {n}")));
        // On one opaque colour, as a page is.
        div().size_full().bg(gpui_kit::black()).child(
            div()
                .id("page")
                .size_full()
                .overflow_y_scroll()
                .child(self.0.clone())
                .children(lines),
        )
    }
}

/// How many frames of a page scrolled up and down are its cached picture moved, `state`'s icon in
/// it.
fn pictures_of_a_scroll(state: AgentState, cx: &mut TestAppContext) -> u64 {
    let status = cx.new(|_| Status::new(state));
    let (_, cx) =
        cx.add_window_view(move |_, cx| Scrolled(cx.new(|cx| StateIcon::new(status.clone(), cx))));
    cx.simulate_resize(size(px(300.), px(400.)));
    cx.update(|window, cx| window.render_frame(cx));
    advance(cx, Duration::from_secs(1));
    cx.update(|window, _| window.reset_layout_stats());
    for step in 0..40 {
        let by = if step % 20 < 10 { -20. } else { 20. };
        cx.simulate_event(gpui_kit::ScrollEvent {
            position: point(px(100.), px(200.)),
            delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(by))),
            ..Default::default()
        });
        cx.run_until_parked();
        pending_frames(cx);
        cx.run_until_parked();
    }
    cx.update(|window, _| window.layout_stats().layer_frames_composited)
}

#[gpui_kit::test]
fn a_spinner_in_a_page_that_scrolls_is_never_held_in_its_picture(cx: &mut TestAppContext) {
    init(cx, Desktop::new(false).env());
    assert!(
        pictures_of_a_scroll(AgentState::Completed, cx) > 0,
        "a page where nothing turns is moved as a picture"
    );
    // The first frame of a scroll may try one.
    let held = pictures_of_a_scroll(AgentState::Running, cx);
    assert!(held <= 1, "the spinner stood still in {held} frames");
}

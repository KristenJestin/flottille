//! What has a picture is never named without it in a choice (#2772): a bot's face, a project's
//! picture, a machine's icon in its colour, a brand's logo, each the same on the closed choice and
//! in its list, from the one place that says them (`flottille_window::choice_picture`). On GPUI's
//! test platform, with a desktop of temporary files: no window opens on a screen.

use crate::kit_common::{self, Desktop, advance, pending_frames, pictured};

use flottille_window::choice_picture;
use flottille_window::model::Bot;
use gpui_design_system::appearance::{self, Appearance, Source};
use gpui_design_system::motion::{ENTER, PANEL};
use gpui_design_system::theme::Shade;
use gpui_design_system::{PICTURE, Select, SelectOption};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    Bounds, Context, Entity, IntoElement, ParentElement, Pixels, Render, SharedString, Styled,
    TestAppContext, VisualTestContext, Window, div, px, size,
};
use serde_json::{Value, json};

/// A choice of `options`, the one at `chosen` being chosen.
struct Choice {
    options: Box<dyn Fn() -> Vec<SelectOption>>,
    chosen: usize,
}

impl Render for Choice {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(px(420.))
            .p(px(16.))
            .child(Select::new("who", (self.options)(), self.chosen))
    }
}

fn window(
    options: impl Fn() -> Vec<SelectOption> + 'static,
    cx: &mut TestAppContext,
) -> (Desktop, Entity<Choice>, &mut VisualTestContext) {
    let desktop = Desktop::new(false);
    kit_common::init(cx, desktop.env());
    let (view, cx) = cx.add_window_view(move |_, _| Choice {
        options: Box::new(options),
        chosen: 0,
    });
    cx.simulate_resize(size(px(900.), px(900.)));
    settle(cx);
    (desktop, view, cx)
}

fn settle(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.render_frame(cx));
    advance(cx, PANEL * 2 + ENTER * 2);
}

fn open(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.click("who", cx));
    settle(cx);
}

fn bounds(id: &str, cx: &mut VisualTestContext) -> Bounds<Pixels> {
    let id = id.to_owned();
    cx.update(|window, _| window.find(id).bounds())
}

fn bot(id: &str, look: Value) -> Bot {
    Bot::of(&json!({"id": id, "name": id, "state": "working", "look": look})).unwrap()
}

fn face(id: &str) -> Bot {
    bot(
        id,
        json!({"face": {"head": "squircle", "colour": "teal", "mouth": true}}),
    )
}

/// One of each kind, and one that has no picture.
fn each() -> Vec<SelectOption> {
    vec![
        SelectOption::new("bot", "Scout").picture(choice_picture::bot(&face("scout"), None)),
        SelectOption::new("project", "atlas").picture(choice_picture::project("atlas")),
        SelectOption::new("machine", "server").picture(choice_picture::machine("server", "teal")),
        SelectOption::new("brand", "GitHub").picture(choice_picture::brand("github").unwrap()),
        SelectOption::new("none", "Nobody"),
    ]
}

const OF: [(&str, &str); 4] = [
    ("bot", "bot:scout"),
    ("project", "project:atlas"),
    ("machine", "machine:server-teal"),
    ("brand", "brand:github"),
];

#[gpui_kit::test]
fn a_bot_a_project_a_machine_and_a_brand_have_theirs_closed_and_in_the_list_in_both_shades(
    cx: &mut TestAppContext,
) {
    let (_desktop, view, cx) = window(each, cx);
    for shade in [Shade::Dark, Shade::Light] {
        let source = Source::Theme("flottille".into());
        cx.update(|_, cx| appearance::appear(Appearance { source, shade }, cx));
        for (at, (key, of)) in OF.into_iter().enumerate() {
            view.update(cx, |choice, cx| {
                choice.chosen = at;
                cx.notify();
            });
            settle(cx);
            assert_eq!(
                pictured(cx, "who-leading").as_deref(),
                Some(of),
                "{shade:?}"
            );
            assert_eq!(bounds("who-leading", cx).size, size(PICTURE, PICTURE));
            open(cx);
            let seat = format!("who-{key}-leading");
            assert_eq!(pictured(cx, &seat).as_deref(), Some(of), "{shade:?}");
            assert_eq!(bounds(&seat, cx).size, size(PICTURE, PICTURE));
            cx.simulate_keystrokes("escape");
            settle(cx);
        }
    }
}

#[gpui_kit::test]
fn a_list_where_one_has_none_keeps_every_name_at_the_same_place(cx: &mut TestAppContext) {
    let (_desktop, _, cx) = window(each, cx);
    open(cx);
    let lefts = ["bot", "project", "machine", "brand", "none"]
        .map(|key| bounds(&format!("who-{key}-title"), cx).left());
    assert!(lefts.iter().all(|left| *left == lefts[0]), "{lefts:?}");
    assert_eq!(pictured(cx, "who-none-leading"), None);
}

#[gpui_kit::test]
fn a_picture_that_cannot_be_read_leaves_its_place_to_the_name(cx: &mut TestAppContext) {
    let (_desktop, _, cx) = window(
        || {
            let lost = bot("lost", json!({"picture": {}}));
            vec![
                SelectOption::new("lost", "Lost").picture(choice_picture::bot(&lost, None)),
                SelectOption::new("scout", "Scout")
                    .picture(choice_picture::bot(&face("scout"), None)),
            ]
        },
        cx,
    );
    assert_eq!(bounds("who-leading", cx).size, size(PICTURE, PICTURE));
    open(cx);
    assert_eq!(
        bounds("who-lost-title", cx).left(),
        bounds("who-scout-title", cx).left()
    );
}

#[gpui_kit::test]
fn a_list_of_fifty_faces_moves_none_and_draws_nothing_at_rest(cx: &mut TestAppContext) {
    let names: Vec<SharedString> = (0..50).map(|n| format!("bot{n}").into()).collect();
    let (_desktop, _, cx) = window(
        move || {
            names
                .iter()
                .map(|name| {
                    SelectOption::new(name.clone(), name.clone())
                        .picture(choice_picture::bot(&face(name), None))
                })
                .collect()
        },
        cx,
    );
    open(cx);
    let builds = || flottille_window::face::seen::seen("bot-choice-face-bot1-builds");
    let drawn = builds();
    assert!(drawn.is_some(), "the face is drawn");
    // Long enough for a face that lives to blink and to act.
    for _ in 0..40 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(500));
        cx.run_until_parked();
        assert_eq!(pending_frames(cx), 0);
    }
    assert_eq!(builds(), drawn, "the same drawing");
}

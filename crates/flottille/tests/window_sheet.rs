//! The page is a sheet beside the list (#2831): a gap, round corners and a thin line, on the ground
//! the list has too; the window's frame draws it, whatever the page. On GPUI's test platform in front
//! of a real daemon with its own temporary HOME and XDG folders, the fake agent and a throwaway
//! repository. No window opens on a screen.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use flottille_window::shell::Selection;
use flottille_window::tree::session_id;
use gpui_design_system::palette;
use gpui_kit::{Bounds, Edges, Pixels, TestAppContext, VisualTestContext, point, px, size};
use serde_json::json;

use crate::common::User;
use crate::window_list::{bounds, click, present, project, settle, started, until, user, window};

/// At each corner of `page`, what is drawn last is a band in the ground of the list, round at 18 px
/// inside, then the line round the sheet, both in the colours of now and cut to the sheet.
fn sheet_is_drawn(cx: &mut VisualTestContext, page: Bounds<Pixels>) {
    cx.update(|window, cx| {
        let (p, scale) = (palette(cx), window.scale_factor());
        let around = |by: f32| page.extend(Edges::all(px(by))).scale(scale);
        let of = |bounds, radius: f32, width: f32, colour| {
            let (radius, width) = (px(radius).scale(scale), px(width).scale(scale));
            (bounds, radius, width, colour)
        };
        let drawn = [
            of(around(8.), 26., 8., p.side),
            of(around(1.), 19., 1., p.line),
        ];
        let quads = window.painted_quads();
        let (near, far) = (page.origin, page.bottom_right());
        for corner in [
            point(near.x + px(1.), near.y + px(1.)),
            point(far.x - px(1.), near.y + px(1.)),
            point(near.x + px(1.), far.y - px(1.)),
            point(far.x - px(1.), far.y - px(1.)),
        ] {
            let at = corner.scale(scale);
            let mut over = quads
                .iter()
                .filter(|quad| quad.bounds.contains(&at) && quad.content_mask.bounds.contains(&at))
                .collect::<Vec<_>>();
            over.sort_by_key(|quad| quad.order);
            let last = over[over.len().saturating_sub(2)..]
                .iter()
                .map(|quad| {
                    assert!(quad.content_mask.bounds.left() >= around(1.).left());
                    let (radius, width) = (quad.corner_radii.top_left, quad.border_widths.top);
                    (quad.bounds, radius, width, quad.border_color)
                })
                .collect::<Vec<_>>();
            assert_eq!(last, drawn, "at {corner:?}");
        }
    });
}

fn shade(user: &User, shade: &str) {
    user.call(
        "appearance.set",
        json!({"theme": "flottille", "shade": shade}),
    )
    .unwrap();
}

#[gpui_kit::test]
fn the_page_s_sheet_has_its_gap_its_corners_and_its_line(cx: &mut TestAppContext) {
    let user = user();
    let id = started(&user, "app", "hello");
    shade(&user, "dark");
    let (shell, cx) = window(&user, cx, (1440., 900.));
    until(&shell, cx, "its row", |cx| present(cx, session_id(&id)));
    click(&shell, cx, session_id(&id));

    for (wide, list) in [(1440., 272.), (1000., 236.), (740., 76.)] {
        cx.simulate_resize(size(px(wide), px(900.)));
        settle(&shell, cx);
        for name in ["light", "dark"] {
            shade(&user, name);
            until(&shell, cx, "the shade", |cx| {
                let light = cx.update(|_, cx| palette(cx).bg.l > 0.5);
                light == (name == "light")
            });
            settle(&shell, cx);
            assert_eq!(bounds(cx, "sidebar").right(), px(list), "no line after it");
            let page = bounds(cx, "session-page");
            let room = Bounds::new(
                point(px(list), px(8.)),
                size(px(wide - list - 8.), px(900. - 16.)),
            );
            assert_eq!(page, room, "at {wide}");
            sheet_is_drawn(cx, page);
        }
    }
}

#[gpui_kit::test]
fn every_page_is_on_the_one_sheet(cx: &mut TestAppContext) {
    let user = user();
    project(&user, "shop");
    let id = started(&user, "app", "hello");
    let (shell, cx) = window(&user, cx, (1440., 900.));
    until(&shell, cx, "its row", |cx| present(cx, session_id(&id)));
    let sheet = bounds(cx, "sheet");
    let page = Bounds::new(
        sheet.origin + point(px(1.), px(1.)),
        size(sheet.size.width - px(2.), sheet.size.height - px(2.)),
    );
    for place in [
        Selection::Session(id),
        Selection::Project("shop".into()),
        Selection::Services,
    ] {
        shell.update_in(cx, |shell, window, cx| {
            shell.open(place.clone(), window, cx)
        });
        settle(&shell, cx);
        assert_eq!(bounds(cx, "sheet"), sheet, "{place:?}");
        sheet_is_drawn(cx, page);
    }
}

#[gpui_kit::test]
fn at_rest_no_frame_is_drawn_and_none_more_while_the_list_closes(cx: &mut TestAppContext) {
    let user = user();
    let id = started(&user, "app", "hello");
    let (shell, cx) = window(&user, cx, (1440., 900.));
    until(&shell, cx, "its row", |cx| present(cx, session_id(&id)));
    click(&shell, cx, session_id(&id));
    let frames = |cx: &mut VisualTestContext| {
        cx.update(|window, _| window.reset_layout_stats());
        settle(&shell, cx);
        cx.update(|window, _| window.layout_stats().frames)
    };
    // What comes from the daemon as the window opened, a toast among it, goes first.
    let rest = |cx: &mut VisualTestContext| {
        let (deadline, mut still) = (Instant::now() + Duration::from_secs(40), 0);
        while still < 3 {
            assert!(Instant::now() < deadline, "the window is never at rest");
            still = if frames(cx) == 0 { still + 1 } else { 0 };
        }
    };
    rest(cx);

    // What the daemon says in the middle of one draws frames of its own: the least of three is
    // what the list takes.
    let (mut least, mut widths) = ([u64::MAX; 2], HashSet::new());
    for turn in 0..6 {
        cx.simulate_keystrokes("ctrl-b");
        let moved = frames(cx);
        println!("turn {turn}: {moved} frames");
        least[turn % 2] = least[turn % 2].min(moved);
        rest(cx);
        widths.insert(bounds(cx, "sidebar").size.width);
    }
    assert_eq!(widths.len(), 2, "it closed, and opened");
    assert!(least.iter().all(|least| *least <= MOVING), "{least:?}");
}

/// The frames the list takes to close or to open, as before the page was a sheet.
const MOVING: u64 = 21;

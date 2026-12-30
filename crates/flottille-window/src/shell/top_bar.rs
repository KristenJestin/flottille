//! The top bar: the mark, search, the settings, the restart an update waits for.

use crate::a11y::Told as _;
use crate::design::{self, Scale as _, radius};
use std::collections::HashMap;
use std::time::Duration;

use gpui_design_system::color::mix;
use gpui_design_system::{
    Badge, Button, Icon, Type, changing, icon, palette, presence_of, pressable, space,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Bounds, Context, Entity, InteractiveElement, IntoElement, LineCap, LineJoin, ParentElement,
    PathBuilder, PathStyle, Pixels, Render, SharedString, StatefulInteractiveElement,
    StrokeOptions, Styled, TestSupportExt as _, WeakEntity, Window, canvas, div, point, px,
};

use super::{RECONNECTING, Selection, Shell};
use crate::tree::SessionRow;
use crate::update_bar::UpdateBar;

/// The top bar: the mark, the update's button while there is something to say of it, search, the
/// services and the settings; while the sidebar is a drawer, the button that opens it, with the
/// count of what waits for the user, which its rows say.
pub struct TopBar {
    shell: WeakEntity<Shell>,
    /// How many requests, questions and vault entries wait for the user's answer.
    waiting: usize,
    pub(super) online: bool,
    /// While offline: the daemon migrates its store, and the bar says so.
    pub(super) updating: bool,
    /// While offline: the daemon finishes before it goes and a new one starts after it, and the
    /// bar says so.
    pub(super) finishing: bool,
    menu: bool,
    /// The update's button, left of Search, and its panel.
    update: Entity<UpdateBar>,
}

impl TopBar {
    pub(super) fn new(shell: WeakEntity<Shell>, update: Entity<UpdateBar>) -> Self {
        Self {
            shell,
            update,
            waiting: 0,
            online: true,
            updating: false,
            finishing: false,
            menu: false,
        }
    }

    /// How many requests, questions and vault entries wait for the user's answer.
    pub fn waiting(&self) -> usize {
        self.waiting
    }

    pub fn online(&self) -> bool {
        self.online
    }

    /// Whether the bar says the daemon migrates its store.
    pub fn updating(&self) -> bool {
        self.updating
    }

    /// Whether the bar says the daemon finishes before a new one starts.
    pub fn finishing(&self) -> bool {
        self.finishing
    }

    pub(super) fn set_waiting(&mut self, waiting: usize, cx: &mut Context<Self>) {
        if self.waiting != waiting {
            self.waiting = waiting;
            cx.notify();
        }
    }

    pub(super) fn set_online(&mut self, online: bool, cx: &mut Context<Self>) {
        if self.online != online {
            self.online = online;
            cx.notify();
        }
    }

    pub(super) fn set_updating(&mut self, updating: bool, cx: &mut Context<Self>) {
        if self.updating != updating {
            self.updating = updating;
            cx.notify();
        }
    }

    pub(super) fn set_finishing(&mut self, finishing: bool, cx: &mut Context<Self>) {
        if self.finishing != finishing {
            self.finishing = finishing;
            cx.notify();
        }
    }

    pub(super) fn set_menu(&mut self, menu: bool, cx: &mut Context<Self>) {
        if self.menu != menu {
            self.menu = menu;
            cx.notify();
        }
    }
}

/// How often the window looks whether "Restart Flottille" ended.
pub(super) const RESTART_POLL: Duration = Duration::from_millis(100);

/// `flottille daemon stop`, by `program`, the one the window runs in: it ends a Flottille that does
/// not answer.
pub(super) fn restart_flottille(program: std::io::Result<std::path::PathBuf>) {
    let stopped = program.and_then(|program| {
        std::process::Command::new(program)
            .args(["daemon", "stop"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .status()
    });
    if let Err(error) = stopped {
        eprintln!("flottille: Flottille cannot be restarted: {error}");
    }
}

impl Render for TopBar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let search_shell = self.shell.clone();
        let menu_shell = self.shell.clone();
        let settings_shell = self.shell.clone();
        let services_shell = self.shell.clone();
        let tree = match self.waiting {
            0 => Button::icon("open-tree", Icon::Menu, "Projects"),
            waiting => Button::icon(
                "open-tree",
                Icon::Menu,
                match waiting {
                    1 => "Projects · 1 needs you".to_owned(),
                    waiting => format!("Projects · {waiting} need you"),
                },
            )
            .badge(Badge::count(waiting)),
        };
        let (tile, ink) = design::logo(&p);
        div()
            .flex_none()
            .h(px(40.))
            .w_full()
            .px(space::MD)
            .flex()
            .items_center()
            .gap(space::MD)
            .bg(p.rail)
            .border_b_1()
            .border_color(p.line)
            .when(self.menu, |d| {
                d.child(tree.on_click(move |_, _, cx| {
                    menu_shell.update(cx, |shell, cx| shell.open_tree(cx)).ok();
                }))
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(space::SM)
                    .px(space::SM)
                    .child(
                        div()
                            .size(px(20.))
                            .rounded(radius::SMALL)
                            .bg(tile)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(logo(ink).size(px(12.))),
                    )
                    .child(div().mono_code().medium().child("FLOTTILLE")),
            )
            .child(div().flex_1())
            // It fades in and out, and fades again when what it says changes.
            .child(presence_of(
                "offline-block",
                (!self.online).then(|| {
                    SharedString::from(if self.updating {
                        "Updating the store…"
                    } else if self.finishing {
                        "Restarting in a moment…"
                    } else {
                        RECONNECTING
                    })
                }),
                move |said| {
                    changing("offline-change", said, move |said| {
                        div()
                            .id("offline")
                            .reads(said.clone())
                            .mono_small()
                            .text_color(p.faint)
                            .child(said)
                            .test_support()
                            .into_any_element()
                    })
                    .into_any_element()
                },
            ))
            .child(self.update.clone())
            .child(pressable(
                div()
                    .id("top-search")
                    .aria_label("Search")
                    .h(px(26.))
                    .px(space::MD)
                    .rounded(radius::CONTROL)
                    .flex()
                    .items_center()
                    .gap(space::SM)
                    .cursor_pointer()
                    .text_detail()
                    .child(icon(Icon::Search).size(px(13.)))
                    .child("Search")
                    .child(div().mono_small().child("Ctrl K"))
                    .presses(move |_, window, cx| {
                        search_shell
                            .update(cx, |shell, cx| shell.toggle_switcher(window, cx))
                            .ok();
                    }),
                move |d, hover, press| {
                    d.bg(mix(p.hover.opacity(hover), p.sel, press))
                        .text_color(mix(p.faint, p.text, hover))
                },
            ))
            .child(
                Button::icon("services", Icon::Service, "Services").on_click(
                    move |_, window, cx| {
                        services_shell
                            .update(cx, |shell, cx| shell.open(Selection::Services, window, cx))
                            .ok();
                    },
                ),
            )
            .child(
                Button::icon("settings", Icon::Settings, "Settings").on_click(
                    move |_, window, cx| {
                        settings_shell
                            .update(cx, |shell, cx| shell.open(Selection::Settings, window, cx))
                            .ok();
                    },
                ),
            )
    }
}

/// The Flottille mark, drawn as `assets/brand/mark.svg` draws it: its geometry, in that file's
/// 64-unit box. The sails are filled triangles with a round-joined outline; the hull is one
/// curved stroke with round ends.
const MARK_SAILS: [[(f32, f32); 3]; 2] = [
    [(19., 8.), (19., 38.), (37., 38.)],
    [(44., 19.), (44., 38.), (57., 38.)],
];
const MARK_SAIL_OUTLINE: f32 = 4.;
const MARK_HULL: [(f32, f32); 4] = [(7., 46.), (20., 53.5), (44., 53.5), (57., 46.)];
const MARK_HULL_STROKE: f32 = 6.4;

/// The Flottille mark in the box it is given: two filled sails over one curved hull.
fn logo(color: gpui_kit::Hsla) -> gpui_kit::Canvas<()> {
    canvas(
        |_, _, _| {},
        move |bounds: Bounds<Pixels>, _, window, _| {
            let unit = f32::from(bounds.size.width) / 64.0;
            let at = |(x, y): (f32, f32)| {
                point(
                    bounds.origin.x + px(x * unit),
                    bounds.origin.y + px(y * unit),
                )
            };
            let stroke = |width: f32| {
                PathBuilder::fill().with_style(PathStyle::Stroke(StrokeOptions {
                    line_width: width * unit,
                    line_join: LineJoin::Round,
                    line_cap: LineCap::Round,
                    ..Default::default()
                }))
            };
            for sail in MARK_SAILS {
                let mut fill = PathBuilder::fill();
                let mut outline = stroke(MARK_SAIL_OUTLINE);
                for builder in [&mut fill, &mut outline] {
                    builder.move_to(at(sail[0]));
                    builder.line_to(at(sail[1]));
                    builder.line_to(at(sail[2]));
                    builder.close();
                }
                for builder in [fill, outline] {
                    if let Ok(path) = builder.build() {
                        window.paint_path(path, color);
                    }
                }
            }
            let mut hull = stroke(MARK_HULL_STROKE);
            hull.move_to(at(MARK_HULL[0]));
            hull.cubic_bezier_to(at(MARK_HULL[3]), at(MARK_HULL[1]), at(MARK_HULL[2]));
            if let Ok(path) = hull.build() {
                window.paint_path(path, color);
            }
        },
    )
}

/// The rows of a project's live sessions as the tree draws them, in their order: a session an
/// agent launched is a row of its launcher's Agents, never of the sidebar (#1537), so no row sits
/// under another. Each row learns what it runs on, when another project's pilot leads it, and
/// what it says of the sessions it leads.
pub(super) fn described(
    live: &[&crate::model::Session],
    rows: &[Entity<SessionRow>],
    summaries: &HashMap<String, Vec<flottille_core::leads::Part>>,
    cx: &mut Context<Shell>,
) -> Vec<Entity<SessionRow>> {
    for (session, row) in live.iter().zip(rows) {
        // A session led from another project sits among its own project's rows, and says who
        // leads it there, with that project (`model`), before what it runs on.
        let runs = match session.led_by.as_deref() {
            Some(by) if session.led_from_elsewhere => match session.runs.is_empty() {
                true => format!("reports to {by}"),
                false => format!("reports to {by} · {}", session.runs),
            },
            _ => String::new(),
        };
        if row.read(cx).runs() != runs {
            row.update(cx, |row, cx| row.set_runs(&runs, cx));
        }
        // What it says of them, from the tree's lines as every client's (`leads::summaries`):
        // the same sessions its page's Agents list, wherever their rows sit.
        let summary = summaries.get(&session.id).cloned();
        if row.read(cx).summary() != summary.as_deref() {
            row.update(cx, |row, cx| row.set_summary(summary, cx));
        }
    }
    rows.to_vec()
}

#[cfg(test)]
mod mark {
    use super::*;

    /// The numbers of the first attribute `name="…"` of each element that has one.
    fn attributes(svg: &str, name: &str) -> Vec<String> {
        let key = format!(" {name}=\"");
        svg.match_indices(&key)
            .map(|(at, _)| {
                let rest = &svg[at + key.len()..];
                rest[..rest.find('"').unwrap()].to_owned()
            })
            .collect()
    }

    fn numbers(path: &str) -> Vec<f32> {
        path.split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'))
            .filter(|n| !n.is_empty())
            .map(|n| n.parse().unwrap())
            .collect()
    }

    #[test]
    fn the_corner_mark_is_the_brand_mark() {
        let svg = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../assets/brand/mark.svg"
        ))
        .unwrap();
        let paths = attributes(&svg, "d");
        assert_eq!(paths.len(), 3, "two sails and a hull: {paths:?}");
        let flat = |points: &[(f32, f32)]| -> Vec<f32> {
            points.iter().flat_map(|&(x, y)| [x, y]).collect()
        };
        assert_eq!(numbers(&paths[0]), flat(&MARK_SAILS[0]));
        assert_eq!(numbers(&paths[1]), flat(&MARK_SAILS[1]));
        assert_eq!(numbers(&paths[2]), flat(&MARK_HULL));
        // Sails are filled and outlined; the hull is a stroke alone.
        assert_eq!(attributes(&svg, "fill"), ["#ececec", "#ececec", "none"]);
        let widths = attributes(&svg, "stroke-width");
        let outline = MARK_SAIL_OUTLINE.to_string();
        assert_eq!(widths[..2], [outline.clone(), outline]);
        assert_eq!(widths[2], MARK_HULL_STROKE.to_string());
    }
}

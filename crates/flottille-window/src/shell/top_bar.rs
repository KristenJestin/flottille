//! What heads the window: the head of the list at the left (the name, the update, New bot, the
//! search), or a bar over a narrow window, whose list is a drawer; and the restart an update waits
//! for.

use crate::a11y::Told as _;
use crate::design::{self, Scale as _, radius};
use std::collections::HashMap;
use std::time::Duration;

use gpui_design_system::color::mix;
use gpui_design_system::{
    Badge, Button, Icon, Palette, Type as _, changing, icon, palette, presence_of, pressable, space,
};
use gpui_kit::{
    Bounds, Context, Entity, InteractiveElement, IntoElement, LineCap, LineJoin, ParentElement,
    PathBuilder, PathStyle, Pixels, Render, SharedString, StatefulInteractiveElement,
    StrokeOptions, Styled, TestSupportExt as _, WeakEntity, Window, canvas, div, point, px,
};

use super::{RECONNECTING, Selection, Shell};
use crate::sentences::{say, say_count};
use crate::settings::Reveal;
use crate::tree::SessionRow;
use crate::update_bar::UpdateBar;

/// The head of the list: the name, the update's button while there is something to say of it, New bot
/// and the search. While the list is a drawer, a bar over the window: the button that opens it, with
/// the count of what waits for the user, which its rows say, then the same and what the list's foot
/// holds.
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
    /// It is a bar over the window, not the head of the list.
    menu: bool,
    /// The update's button, beside the name, and its panel.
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

/// What is gone to from the list's foot, or from the top bar of a narrow window: Settings, the
/// machines, the services of this one.
pub(crate) fn places(shell: &WeakEntity<Shell>) -> [Button; 3] {
    let opens = |id: &'static str,
                 icon,
                 tip: &'static str,
                 open: fn(&mut Shell, &mut Window, &mut Context<Shell>)| {
        let shell = shell.clone();
        Button::icon(id, icon, tip).on_click(move |_, window, cx| {
            shell.update(cx, |shell, cx| open(shell, window, cx)).ok();
        })
    };
    [
        opens(
            "settings",
            Icon::Settings,
            say!("list.settings"),
            |shell, window, cx| shell.open(Selection::Settings, window, cx),
        ),
        opens(
            "machines",
            crate::glyphs::device("desktop"),
            say!("list.machines"),
            |shell, window, cx| shell.open_settings_at(Reveal::Machines, window, cx),
        ),
        opens(
            "services",
            Icon::Service,
            say!("list.services"),
            |shell, window, cx| shell.open(Selection::Services, window, cx),
        ),
    ]
}

impl TopBar {
    /// New bot, beside the window's name.
    fn new_bot(&self) -> Button {
        let shell = self.shell.clone();
        Button::icon(crate::bots::new_bot_id(), Icon::Plus, say!("list.new_bot")).on_click(
            move |_, window, cx| {
                shell.update(cx, |shell, cx| shell.new_bot(window, cx)).ok();
            },
        )
    }

    /// What it says while the window cannot reach Flottille: it fades in and out, and fades again
    /// when what it says changes.
    fn offline_line(&self, p: Palette) -> impl IntoElement + use<> {
        let said = (!self.online).then(|| {
            SharedString::from(if self.updating {
                say!("list.updating")
            } else if self.finishing {
                say!("list.finishing")
            } else {
                RECONNECTING
            })
        });
        presence_of("offline-block", said, move |said| {
            changing("offline-change", said, move |said| {
                div()
                    .id("offline")
                    .reads(said.clone())
                    .text_small()
                    .text_color(p.faint)
                    .child(said)
                    .test_support()
                    .into_any_element()
            })
            .into_any_element()
        })
    }

    /// The window's search: `Search  Ctrl K`, as a field that opens the quick switcher.
    fn search(&self, p: Palette) -> impl IntoElement + use<> {
        let shell = self.shell.clone();
        pressable(
            div()
                .id("top-search")
                .aria_label(say!("list.search"))
                .h(design::FIELD)
                .px(design::step::SNUG)
                .rounded(radius::CONTROL)
                .flex()
                .items_center()
                .gap(space::SM)
                .cursor_pointer()
                .text_interface()
                .child(icon(Icon::Search).size(px(18.)).text_color(p.faint))
                .child(div().flex_1().child(say!("list.search")))
                .child(div().text_small().child("Ctrl K"))
                .presses(move |_, window, cx| {
                    shell
                        .update(cx, |shell, cx| shell.toggle_switcher(window, cx))
                        .ok();
                }),
            move |d, hover, press| {
                d.bg(mix(mix(p.card, p.card2, hover), p.sel, press))
                    .text_color(mix(p.faint, p.faint_over(1.), hover))
            },
        )
    }

    /// The head of the list: the window's name, the update beside it, New bot, then the search.
    fn head(&self, p: Palette) -> impl IntoElement + use<> {
        div()
            .id("list-head")
            .flex_none()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(design::FIELD)
                    .pl(space::SM)
                    .pr(design::step::HAIR)
                    .flex()
                    .items_center()
                    .gap(space::SM)
                    .child(name(p))
                    .child(self.update.clone())
                    .child(div().flex_1())
                    .child(self.new_bot()),
            )
            .child(
                div()
                    .pt(design::step::TIGHT)
                    .pb(space::MD)
                    .child(self.search(p)),
            )
            .child(div().px(design::step::SNUG).child(self.offline_line(p)))
            .test_support()
    }

    /// The bar over a narrow window, whose list is a drawer: what the list's head and foot hold.
    fn bar(&self, p: Palette) -> impl IntoElement + use<> {
        let menu_shell = self.shell.clone();
        let tree = match self.waiting {
            0 => Button::icon("open-tree", Icon::Menu, say!("list.open")),
            waiting => Button::icon(
                "open-tree",
                Icon::Menu,
                say_count!("list.open_waiting", waiting as u64),
            )
            .badge(Badge::count(waiting)),
        };
        div()
            .flex_none()
            .h(px(40.))
            .w_full()
            .px(space::MD)
            .flex()
            .items_center()
            .gap(space::SM)
            .bg(p.rail)
            .border_b_1()
            .border_color(p.line)
            .child(tree.on_click(move |_, _, cx| {
                menu_shell.update(cx, |shell, cx| shell.open_tree(cx)).ok();
            }))
            .child(name(p))
            .child(div().flex_1())
            .child(self.offline_line(p))
            .child(self.update.clone())
            .child(self.new_bot())
            .child(
                div()
                    .w(px(BAR_SEARCH))
                    .min_w(design::FIELD)
                    .flex_shrink_1()
                    .overflow_hidden()
                    .child(self.search(p)),
            )
            .children(places(&self.shell))
    }
}

/// How wide the search is in the bar of a narrow window.
const BAR_SEARCH: f32 = 150.;

/// The logo and the window's name.
fn name(p: Palette) -> impl IntoElement {
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap(space::SM)
        .child(logo(p.text).size(design::list::LOGO))
        .child(div().text_reading().semibold().child("Flottille"))
}

impl Render for TopBar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        match self.menu {
            true => self.bar(p).into_any_element(),
            false => self.head(p).into_any_element(),
        }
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

/// Tells the rows of live sessions what they say of the others: a session an agent launched is a row
/// of its launcher's Agents, never of the list (#1537), so no row sits under another. Each row
/// learns what it runs on, when another project's pilot leads it, and
/// what it says of the sessions it leads.
pub(super) fn described(
    live: &[&crate::model::Session],
    rows: &[Entity<SessionRow>],
    summaries: &HashMap<String, Vec<flottille_core::leads::Part>>,
    cx: &mut Context<Shell>,
) {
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

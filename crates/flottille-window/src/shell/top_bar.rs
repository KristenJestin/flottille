//! The head of the list at the left (the name, the update, New bot, the search), open or closed to
//! its faces, what its foot opens, and the restart an update waits for.

use crate::a11y::Told as _;
use crate::design::{self, Scale as _, radius};
use crate::glyphs;
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use gpui_design_system::color::mix;
use gpui_design_system::motion::PANEL;
use gpui_design_system::{
    Badge, Button, DotKind, Icon, Palette, Type as _, changing, fade, icon, palette, presence,
    presence_of, pressable, space, tipped,
};
use gpui_kit::{
    Context, Entity, InteractiveElement, IntoElement, ParentElement, Pixels, Render, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt as _, WeakEntity, Window, canvas, div, px,
    svg,
};

use super::{RECONNECTING, Selection, Shell};
use crate::sentences::{say, say_count};
use crate::settings::Reveal;
use crate::slide::{At, Slide};
use crate::tree::SessionRow;
use crate::update_bar::UpdateBar;

/// The head of the list: the name, the update's button while there is something to say of it, New bot
/// and the search. As the list closes, the name and the words of the search fade, and the logo, the
/// update, New bot and the search go one under the other.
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
    /// The update's button, beside the name, and its panel.
    update: Entity<UpdateBar>,
    /// How far the list is closed.
    slide: Entity<Slide>,
    /// How wide the logo and the name are, which the update stands after.
    named: Rc<Cell<Pixels>>,
}

impl TopBar {
    pub(super) fn new(
        shell: WeakEntity<Shell>,
        update: Entity<UpdateBar>,
        slide: Entity<Slide>,
        cx: &mut Context<Self>,
    ) -> Self {
        // The update's button takes a place of its own once the list is closed.
        cx.observe(&update, |_, _, cx| cx.notify()).detach();
        cx.observe(&slide, |_, _, cx| cx.notify()).detach();
        Self {
            shell,
            update,
            slide,
            named: Rc::default(),
            waiting: 0,
            online: true,
            updating: false,
            finishing: false,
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

/// What is gone to from the list's foot: Settings, the machines, of which `older` are to be updated,
/// the services of this one.
pub(crate) fn places(shell: &WeakEntity<Shell>, older: usize) -> [Button; 3] {
    let opens = |id: &'static str,
                 icon,
                 tip: &'static str,
                 open: fn(&mut Shell, &mut Window, &mut Context<Shell>)| {
        let shell = shell.clone();
        Button::icon(id, icon, tip).on_click(move |_, window, cx| {
            shell.update(cx, |shell, cx| open(shell, window, cx)).ok();
        })
    };
    let machines = opens(
        "machines",
        glyphs::MACHINES,
        say!("list.machines"),
        |shell, window, cx| shell.open_settings_at(Reveal::Machines, window, cx),
    );
    let machines = match older {
        0 => machines,
        older => machines
            .tooltip(say_count!("list.machines_to_update", older as u64))
            .badge(Badge::dot(DotKind::Needs)),
    };
    [
        opens(
            "settings",
            Icon::Settings,
            say!("list.settings"),
            |shell, window, cx| shell.open(Selection::Settings, window, cx),
        ),
        machines,
        opens(
            "services",
            glyphs::SERVICE,
            say!("list.services"),
            |shell, window, cx| shell.open_settings_at(Reveal::Line("services", ""), window, cx),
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

    /// What it says while the window cannot reach Flottille.
    fn offline_said(&self) -> Option<SharedString> {
        (!self.online).then(|| {
            SharedString::from(if self.updating {
                say!("list.updating")
            } else if self.finishing {
                say!("list.finishing")
            } else {
                RECONNECTING
            })
        })
    }

    /// The same as a line under the search: it fades in and out, and fades again when what it says
    /// changes.
    fn offline_line(&self, p: Palette, at: At) -> impl IntoElement + use<> {
        let said = self.offline_said().filter(|_| !at.shut);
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

    /// The same in the closed list: a sign, which says it in its tooltip.
    fn offline_mark(
        &self,
        p: Palette,
        at: At,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let said = self.offline_said();
        let shown = said.is_some() && at.shut;
        let said = said.unwrap_or_default();
        let mark = div()
            .id("offline-mark")
            .w(design::list::INSIDE_CLOSED)
            .h(design::BUTTON)
            .flex()
            .items_center()
            .justify_center()
            .opacity(at.marks)
            .reads(said.clone())
            .child(icon(Icon::Warning).size(px(18.)).text_color(p.faint));
        let mark = tipped(mark, said, f32::from(design::BUTTON), window, cx);
        presence("offline-mark-block", shown, mark)
    }

    /// The window's search: `Search  Ctrl K`, as a field that opens the quick switcher; its icon
    /// alone once the list is closed.
    fn search(&self, p: Palette, at: At) -> impl IntoElement + use<> {
        let shell = self.shell.clone();
        let glyph = px(18.);
        let left = at.between(
            design::step::SNUG,
            (design::list::INSIDE_CLOSED - glyph) / 2.,
        );
        // As wide as in the open list: the words fade where they are.
        let held = div()
            .absolute()
            .top_0()
            .left(left)
            .h_full()
            .w(at.inside_open() - design::step::SNUG * 2.)
            .flex()
            .items_center()
            .gap(space::SM)
            .child(
                icon(Icon::Search)
                    .size(glyph)
                    .flex_none()
                    .text_color(p.faint),
            )
            .child(div().flex_1().opacity(at.words).child(say!("list.search")))
            .child(div().text_small().opacity(at.words).child("Ctrl K"));
        pressable(
            div()
                .id("top-search")
                .relative()
                .w_full()
                .overflow_hidden()
                .aria_label(say!("list.search"))
                .h(design::FIELD)
                .rounded(radius::CONTROL)
                .cursor_pointer()
                .text_interface()
                .child(held)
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

    /// The logo and the window's name, whose width it keeps.
    fn name(&self, p: Palette, at: At) -> impl IntoElement + use<> {
        let named = self.named.clone();
        let measure = canvas(
            move |bounds, _, _| named.set(bounds.size.width),
            |_, _, _, _| {},
        );
        div()
            .absolute()
            .top_0()
            .left(at.between(
                space::SM,
                (design::list::INSIDE_CLOSED - design::list::LOGO) / 2.,
            ))
            .h(design::FIELD)
            .flex()
            .items_center()
            .gap(space::SM)
            // The boat, bare, in the ink of the text.
            .child(
                svg()
                    .path(glyphs::BOAT)
                    .size(design::list::LOGO)
                    .flex_none()
                    .text_color(p.text),
            )
            .child(
                div()
                    .text_reading()
                    .semibold()
                    .whitespace_nowrap()
                    .opacity(at.words)
                    .child("Flottille"),
            )
            .child(measure.absolute().size_full())
    }
}

impl Render for TopBar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let at = Slide::at(&self.slide, window, cx);
        // Closed, what is on the first line goes under it, one line each.
        let line = design::BUTTON + design::list::BETWEEN;
        let (hair, under) = (
            design::step::HAIR,
            design::FIELD + design::list::BETWEEN * 2.,
        );
        let updates = self.update.read(cx).is_wanted(cx);
        let updates = line * fade("list-head-update", updates, PANEL, window, cx);
        let first = div()
            .relative()
            .flex_none()
            .w_full()
            .h(at.between(design::FIELD, under + design::BUTTON + hair + updates))
            .child(self.name(p, at))
            .child(
                div()
                    .absolute()
                    .top(at.between(hair, under))
                    .left(at.between(
                        space::SM + self.named.get() + space::SM,
                        (design::list::INSIDE_CLOSED - design::BUTTON) / 2.,
                    ))
                    .child(self.update.clone()),
            )
            .child(
                div()
                    .absolute()
                    .top(at.between(hair, under + updates))
                    .right(at.between(hair, px(0.)))
                    .w(at.between(design::BUTTON, design::list::INSIDE_CLOSED))
                    .child(self.new_bot().full_width()),
            );
        div()
            .id("list-head")
            .flex_none()
            .flex()
            .flex_col()
            .child(first)
            .child(
                div()
                    .pt(design::step::TIGHT)
                    .pb(space::MD)
                    .child(self.search(p, at)),
            )
            .child(
                div()
                    .w(at.inside_open())
                    .px(design::step::SNUG)
                    .opacity(at.words)
                    .child(self.offline_line(p, at)),
            )
            .child(self.offline_mark(p, at, window, cx))
            .test_support()
    }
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

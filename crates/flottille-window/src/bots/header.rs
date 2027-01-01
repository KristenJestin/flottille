//! The top of a bot's page: its name, where it works, its "⋯"; and its face, beside its field.

use std::sync::Arc;

use gpui_design_system::color::mix;
use gpui_design_system::popover::Toggle;
use gpui_design_system::{
    Align, Button, Icon, ListRow, Menu, Palette, Popover, Type as _, changed, enter, icon, palette,
    selectable, space, tipped,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, InteractiveElement, IntoElement,
    ParentElement, Pixels, SharedString, StatefulInteractiveElement as _, Styled,
    TestSupportExt as _, WeakEntity, Window, div, px,
};
use serde_json::Value;

use super::avatar::living;
use super::behind::Part;
use super::{
    BOT_MENU, MARK_DEFAULT, MEMORY_ENTRY, NOTEBOOK_ENTRY, REMOVE_BOT, SETTINGS_ENTRY, SHOW_HERE,
    SHOW_WORK, bot_page_avatar_id, bot_page_machine_id, bot_row_menu_id,
};
use crate::a11y::Told as _;
use crate::design::{self, Scale as _, radius, step};
use crate::model::Bot;
use crate::sentences::say;
use crate::session::{Column, SessionPage, Works, face_place};
use crate::settings::Reveal;
use crate::shell::{Selection, Shell};

/// The menu of a bot: its page's ⋯ (`row` false) or its row's, which a right click opens (`row`
/// true), the same entries from this one code: its sessions and what is coming for it, which open what is
/// behind it, its settings, its notebook (read only), its memory, what was done in its scope, Show its work (`show_work`), Mark as default, and Remove bot… as the danger entry,
/// after a line; no Stop, no Start.
pub fn menu(
    shell: WeakEntity<Shell>,
    bot: &str,
    show_work: bool,
    hidden: bool,
    row: bool,
    cx: &mut App,
) -> Entity<Menu> {
    let prefix = match row {
        true => bot_row_menu_id(bot),
        false => BOT_MENU.to_owned(),
    };
    let entry = |key: &str| ElementId::Name(format!("{prefix}-{key}").into());
    let (work, w) = (shell.clone(), bot.to_owned());
    let (done, d) = (shell.clone(), bot.to_owned());
    let (sessions, s) = (shell.clone(), bot.to_owned());
    let (settings, notebook, owned, memory, default, hide, remove) = (
        shell.clone(),
        shell.clone(),
        shell.clone(),
        shell.clone(),
        shell.clone(),
        shell.clone(),
        shell,
    );
    let id = |_: ()| bot.to_owned();
    let (a, n, r, m, b, h, c) = (id(()), id(()), id(()), id(()), id(()), id(()), id(()));
    cx.new(|cx| {
        let menu = Menu::new(ElementId::Name(prefix.clone().into()), "Bot actions", cx);
        let menu = match row {
            true => menu.context(),
            false => menu,
        };
        menu.entry(
            entry("sessions"),
            say!("behind.sessions"),
            Some(crate::glyphs::SESSION),
            move |window, cx| {
                sessions
                    .update(cx, |shell, cx| {
                        shell.open_bot_behind(&s, Part::Sessions, window, cx)
                    })
                    .ok();
            },
        )
        // The id it has had since it opened the routines alone.
        .entry(
            entry("routines"),
            say!("behind.coming"),
            Some(Icon::Clock),
            move |window, cx| {
                owned
                    .update(cx, |shell, cx| {
                        shell.open_bot_behind(&r, Part::Coming, window, cx)
                    })
                    .ok();
            },
        )
        .entry(
            entry("settings"),
            SETTINGS_ENTRY,
            Some(crate::glyphs::SLIDERS),
            move |window, cx| {
                settings
                    .update(cx, |shell, cx| shell.open_bot_settings(&a, window, cx))
                    .ok();
            },
        )
        .entry(
            entry("notebook"),
            NOTEBOOK_ENTRY,
            Some(crate::glyphs::FILE),
            move |_, cx| {
                notebook
                    .update(cx, |shell, cx| shell.open_bot_notebook(&n, cx))
                    .ok();
            },
        )
        .entry(
            entry("memory"),
            MEMORY_ENTRY,
            Some(crate::glyphs::BOOK),
            move |_, cx| {
                memory
                    .update(cx, |shell, cx| shell.open_bot_memory(&m, cx))
                    .ok();
            },
        )
        .entry(
            entry("done"),
            crate::done::ENTRY,
            Some(Icon::Check),
            move |_, cx| {
                done.update(cx, |shell, cx| shell.open_bot_done(&d, cx))
                    .ok();
            },
        )
        .switch(
            entry("work"),
            SHOW_WORK,
            Some(crate::glyphs::SHOW),
            show_work,
            move |_, cx| {
                work.update(cx, |shell, cx| shell.toggle_bot_work(&w, cx))
                    .ok();
            },
        )
        .entry(entry("default"), MARK_DEFAULT, None, move |_, cx| {
            default
                .update(cx, |shell, cx| shell.mark_default_bot(&b, cx))
                .ok();
        })
        // This machine's view alone, as a project's row has it (#2101); a bot hidden, its page
        // opened from a notification or the switcher, is shown again from the same entry.
        .entry(
            entry("hide"),
            match hidden {
                true => SHOW_HERE,
                false => crate::tree::HIDE_LABEL,
            },
            // "Show its work" has the eye: this machine's own icon tells this one apart.
            hidden.then(|| crate::glyphs::device("desktop")),
            move |window, cx| {
                hide.update(cx, |shell, cx| match shell.is_bot_hidden(&h) {
                    true => shell.show_bot(&h, window, cx),
                    false => shell.hide_bot(&h, window, cx),
                })
                .ok();
            },
        )
        .danger(entry("remove"), REMOVE_BOT, move |_, cx| {
            remove
                .update(cx, |shell, cx| shell.open_bot_removal(&c, cx))
                .ok();
        })
    })
}

/// A bot's picture, decoded from what `bot.show` gave.
pub fn picture_of(shown: &Value) -> Option<Arc<gpui_kit::Image>> {
    use base64::Engine as _;
    let data = shown["bot"]["picture"].as_str()?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .ok()?;
    Some(Arc::new(gpui_kit::Image::from_bytes(
        gpui_kit::ImageFormat::Png,
        bytes,
    )))
}

/// The header of a bot's page: its name, its machine when it is another (its icon and its name; that
/// it is off is said over the field), where it works, then its work and its "⋯" at the right. Its
/// face is beside the field ([`beside_field`]).
pub(crate) fn header(
    bot: &Bot,
    home: Option<&crate::model::Home>,
    works: Option<AnyElement>,
    work: Option<AnyElement>,
    menu: Entity<Menu>,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let name = SharedString::from(bot.name.clone());
    let machine = home.map(|home| {
        let mark = crate::machines::mark(
            ElementId::Name(format!("bot-page-machine-icon-{}", bot.id).into()),
            &home.icon,
            &home.colour,
            MACHINE,
            window,
            cx,
        );
        let mark = div()
            .id(bot_page_machine_id(&bot.id))
            .flex_none()
            .reads(SharedString::from(home.machine.clone()))
            .child(mark)
            .test_support();
        let mark = div().id("bot-page-machine-tip").flex_none().child(mark);
        tipped(mark, home.machine.clone(), MACHINE, window, cx).into_any_element()
    });
    let fade = changed(&"bot-title".into(), &name, window, cx);
    div()
        .id("bot-header")
        .flex()
        .items_center()
        .gap(step::WIDE)
        .min_w_0()
        .flex_1()
        .child(
            div()
                .id("bot-title")
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_title()
                .opacity(fade)
                .reads(name.clone())
                .child(name)
                .test_support(),
        )
        .children(machine)
        .children(works)
        .child(div().flex_1())
        .child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap(step::HAIR)
                .children(work)
                .child(menu),
        )
        .test_support()
}

/// The side of the icon of its machine in its header.
const MACHINE: f32 = 16.;

/// The face of the open bot, at the left of its field, its foot by the field's: the one that lives
/// (its avatar, when its look is no face).
pub(crate) fn beside_field(
    bot: &Bot,
    picture: Option<Arc<gpui_kit::Image>>,
    waiting: bool,
    column: Column,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement + use<> {
    let (side, left) = face_place(column);
    let face = living(bot, f32::from(side), picture, waiting, window, cx);
    div()
        .id(bot_page_avatar_id(&bot.id))
        .absolute()
        .left(left)
        .bottom(step::HAIR)
        .size(side)
        .child(enter(
            ElementId::Name(format!("bot-face-enter-{}", bot.id).into()),
            1,
            face,
        ))
        .test_support()
}

/// The card over the field while the machine of the bot is off: which one, what one can do meanwhile
/// and the way to the machines.
pub(crate) fn off_card(said: SharedString, shell: WeakEntity<Shell>, p: Palette) -> AnyElement {
    let card = div()
        .id("bot-off")
        .flex()
        .items_center()
        .gap(space::MD)
        .p(step::WIDE)
        .rounded(radius::CARD)
        .bg(p.card)
        .reads(said.clone())
        .child(
            icon(crate::glyphs::MACHINES)
                .size(px(20.))
                .flex_none()
                .text_color(p.mute),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(div().medium().child(said))
                .child(
                    div()
                        .text_detail()
                        .text_color(p.mute)
                        .child(say!("bot_page.off.meanwhile")),
                ),
        )
        .child(
            Button::quiet("bot-off-machines", say!("bot_page.off.machines")).on_click(
                move |_, window, cx| {
                    shell
                        .update(cx, |shell, cx| {
                            shell.open_settings_at(Reveal::Machines, window, cx)
                        })
                        .ok();
                },
            ),
        )
        .test_support();
    div().pb(step::SNUG).child(card).into_any_element()
}

/// Where the bot of `page` works, in its header: its projects, and under them, once it is clicked,
/// each of them, which opens its page, and the way to change them.
pub(crate) fn works(page: WeakEntity<SessionPage>, cx: &mut Context<Popover>) -> Popover {
    let (shown, listed) = (page.clone(), page.clone());
    if let Some(page) = page.upgrade() {
        cx.observe(&page, |_, _, cx| cx.notify()).detach();
    }
    let popover = cx.entity().downgrade();
    Popover::new(
        "bot-where",
        move |open, toggle, _, cx| {
            let works = shown
                .upgrade()
                .and_then(|page| page.read(cx).works().cloned());
            let Some(works) = works else {
                return div().into_any_element();
            };
            works_button(&works, open, toggle, cx)
        },
        move |_, cx| {
            let Some(page) = listed.upgrade() else {
                return div().into_any_element();
            };
            let page = page.read(cx);
            let (Some(name), Some(works)) = (page.bot_name(), page.works()) else {
                return div().into_any_element();
            };
            let (title, faint) = (say!("bot_page.where.title", name = name), palette(cx).faint);
            let shell = page.shell();
            let rows: Vec<_> = works
                .projects()
                .iter()
                .map(|place| {
                    let (opens, row, closes) = (shell.clone(), place.row.clone(), popover.clone());
                    let line = ListRow::new(
                        ElementId::Name(format!("bot-where-project-{}", place.name).into()),
                        place.name.clone(),
                    )
                    .leading(crate::project_picture::drawn(&place.row, PICTURE, cx));
                    let line = match &place.folder {
                        Some(folder) => line.line(folder.clone()),
                        None => line,
                    };
                    line.on_click(move |_, window, cx| {
                        close(&closes, window, cx);
                        let to = Selection::Project(row.clone());
                        opens
                            .update(cx, |shell, cx| shell.open(to, window, cx))
                            .ok();
                    })
                })
                .collect();
            let (shell, bot, closes) = (
                shell.clone(),
                page.bot_id().unwrap_or_default().to_owned(),
                popover.clone(),
            );
            let change = ListRow::new("bot-where-change", say!("bot_page.where.change"))
                .leading(icon(crate::glyphs::SLIDERS).size(PICTURE).text_color(faint))
                .on_click(move |_, window, cx| {
                    close(&closes, window, cx);
                    shell
                        .update(cx, |shell, cx| shell.open_bot_settings(&bot, window, cx))
                        .ok();
                });
            div()
                .w(WHERE)
                .flex()
                .flex_col()
                .gap(step::HAIR)
                .child(
                    div()
                        .id("bot-where-title")
                        .px(space::SM)
                        .py(step::TIGHT)
                        .text_detail()
                        .text_color(faint)
                        .reads(title.clone())
                        .child(title)
                        .test_support(),
                )
                .children(rows)
                .child(change)
                .into_any_element()
        },
        cx,
    )
    .align(Align::Start)
    .label(say!("bot_page.where.label"))
}

/// The side of a project's picture, and of what stands in its place.
const PICTURE: Pixels = px(18.);

/// The pictures of the first projects it works in and their names; a folder when it works in all.
fn works_button(works: &Works, open: bool, toggle: Toggle, cx: &App) -> AnyElement {
    let p = palette(cx);
    let pictures: Vec<_> = works
        .projects()
        .iter()
        .take(2)
        .map(|place| crate::project_picture::drawn(&place.row, PICTURE, cx).into_any_element())
        .collect();
    let said = works.said();
    let focus = toggle.focus().clone();
    let button = div()
        .id("bot-where")
        .track_focus(&focus)
        .flex()
        .min_w_0()
        .items_center()
        .gap(step::TIGHT)
        .h(design::BUTTON)
        .px(space::SM)
        .rounded(radius::CONTROL)
        .cursor_pointer()
        .aria_expanded(open)
        .aria_label(said.clone())
        .when(pictures.is_empty(), |d| {
            d.child(icon(Icon::Folder).size(PICTURE).flex_none())
        })
        .children(pictures)
        .child(
            div()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_interface()
                .child(said),
        )
        .presses(move |_, window, cx| toggle.call(window, cx));
    selectable(button, open, move |d, hover, chosen| {
        d.bg(mix(p.hover.opacity(hover), p.card2, chosen))
            .text_color(mix(mix(p.faint, p.text, hover), p.text, chosen))
    })
    .into_any_element()
}

/// How wide the list of the projects of a bot is.
const WHERE: Pixels = px(300.);

fn close(popover: &WeakEntity<Popover>, window: &mut Window, cx: &mut App) {
    popover
        .update(cx, |popover, cx| popover.close(window, cx))
        .ok();
}

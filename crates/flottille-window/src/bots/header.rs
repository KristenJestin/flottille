//! The top of a bot's page: its picture, its name, its "⋯".

use std::sync::Arc;

use gpui_design_system::{Button, Icon, Menu, changed, space};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, ElementId, Entity, InteractiveElement, IntoElement,
    ParentElement, SharedString, Styled, TestSupportExt as _, WeakEntity, Window, div, px,
};
use serde_json::Value;

use super::avatar::{avatar, face, page_face_id};
use super::{
    BOT_MENU, MARK_DEFAULT, MEMORY_ENTRY, NOTEBOOK_ENTRY, PAGE_AVATAR, REMOVE_BOT, SETTINGS_ENTRY,
    SHOW_HERE, SHOW_WORK, bot_page_avatar_id, bot_page_machine_id, bot_row_menu_id,
    bot_settings_button_id, routines_entry,
};
use crate::a11y::Told as _;
use crate::face::FaceSize;
use crate::model::Bot;
use crate::shell::Shell;

/// The menu of a bot: its page's ⋯ (`row` false) or its row's, which a right click opens (`row`
/// true), the same entries from this one code: its settings, its notebook (read only), its
/// routines (`routines` of them, which open the Routines showing its own), its
/// memory, what was done in its scope, Show its work (`show_work`), Mark as default, and Remove bot… as the danger entry,
/// after a line; no Stop, no Start.
pub fn menu(
    shell: WeakEntity<Shell>,
    bot: &str,
    routines: usize,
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
            entry("settings"),
            SETTINGS_ENTRY,
            Some(Icon::Settings),
            move |window, cx| {
                settings
                    .update(cx, |shell, cx| shell.open_bot_settings(&a, window, cx))
                    .ok();
            },
        )
        .entry(
            entry("notebook"),
            NOTEBOOK_ENTRY,
            Some(Icon::File),
            move |_, cx| {
                notebook
                    .update(cx, |shell, cx| shell.open_bot_notebook(&n, cx))
                    .ok();
            },
        )
        .entry(
            entry("routines"),
            routines_entry(routines),
            Some(crate::glyphs::ROUTINES),
            move |window, cx| {
                owned
                    .update(cx, |shell, cx| shell.open_bot_routines(&r, window, cx))
                    .ok();
            },
        )
        .entry(
            entry("memory"),
            MEMORY_ENTRY,
            Some(Icon::Text),
            move |_, cx| {
                memory
                    .update(cx, |shell, cx| shell.open_bot_memory(&m, cx))
                    .ok();
            },
        )
        .entry(
            entry("done"),
            crate::done::ENTRY,
            Some(Icon::Clock),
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
        .entry(
            entry("default"),
            MARK_DEFAULT,
            Some(Icon::Check),
            move |_, cx| {
                default
                    .update(cx, |shell, cx| shell.mark_default_bot(&b, cx))
                    .ok();
            },
        )
        // This machine's view alone, as a project's row has it (#2101); a bot hidden, its page
        // opened from a notification or the switcher, is shown again from the same entry.
        .entry(
            entry("hide"),
            match hidden {
                true => SHOW_HERE,
                false => crate::tree::HIDE_LABEL,
            },
            // "Show its work" has the eye: this machine's own icon tells this one apart.
            Some(match hidden {
                true => crate::glyphs::device("desktop"),
                false => crate::glyphs::HIDE,
            }),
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

/// The bot's page header, as the prototype draws it: its avatar at 40 px, its name and, for a bot
/// of another machine, that machine's mark, whose badge alone says it is off (its state is its
/// face's or its row's to say, #2112; the mark's tooltip keeps the words), then Settings and its ⋯. A face is still there, with its events
/// (blinks, glances, changes), not alive: a face's frames redraw it alone only where GPUI can draw
/// the view around it again from its last frame, and a page with a composer cannot be (its slash
/// menu is a deferred draw, which `gpui-fast` will not splice around), so an alive face would
/// build the whole page on every frame.
#[allow(clippy::too_many_arguments)]
pub fn header(
    shell: WeakEntity<Shell>,
    bot: &Bot,
    picture: Option<Arc<gpui_kit::Image>>,
    waiting: bool,
    home: Option<&crate::model::Home>,
    menu: Option<Entity<Menu>>,
    rail: Option<AnyElement>,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let name = SharedString::from(bot.name.clone());
    // Another machine's bot says which after its name, as its row does (#2101).
    let machine = home.map(|home| {
        div()
            .id(bot_page_machine_id(&bot.id))
            .flex_none()
            // The mark says it to a client.
            .noted(SharedString::from(home.said()))
            .child(crate::tree::machine_mark(
                ElementId::Name(format!("bot-page-machine-icon-{}", bot.id).into()),
                home,
                gpui_design_system::MarkSize::Medium,
                None,
            ))
            .test_support()
    });
    let face = face(
        bot,
        page_face_id(&bot.id),
        FaceSize::Medium,
        waiting,
        window,
        cx,
    );
    // A face's head is drawn inside its square with room around it for its moves: its frame
    // comes a step closer to the name, so that the head stands 12 px from it, as the prototype's
    // avatar does.
    let inset = match face.is_some() {
        true => -space::XS,
        false => gpui_kit::Pixels::ZERO,
    };
    let avatar = face.unwrap_or_else(|| avatar(bot, PAGE_AVATAR, picture, waiting, window, cx));
    let fade = changed(&"bot-title".into(), &name, window, cx);
    let id = bot.id.clone();
    let settings = Button::icon(bot_settings_button_id(), Icon::Settings, "Settings").on_click(
        move |_, window, cx| {
            shell
                .update(cx, |shell, cx| shell.open_bot_settings(&id, window, cx))
                .ok();
        },
    );
    div()
        .id("bot-header")
        .flex()
        .items_center()
        .gap(space::MD)
        .min_w_0()
        .flex_1()
        .child(
            div()
                .id(bot_page_avatar_id(&bot.id))
                .flex_none()
                .mr(inset)
                .size(px(PAGE_AVATAR))
                .flex()
                .items_center()
                .justify_center()
                .child(avatar)
                .test_support(),
        )
        .child(
            div()
                .id("bot-title")
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_size(px(14.))
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .opacity(fade)
                .reads(name.clone())
                .child(name)
                .test_support(),
        )
        .children(machine)
        .child(div().flex_1())
        .child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap(space::XS)
                .children(rail)
                .child(settings)
                .when_some(menu, |d, menu| d.child(menu)),
        )
        .test_support()
}

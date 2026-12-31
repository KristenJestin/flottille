//! Connections: the other services the bots and the sessions reach, and the web. The services are
//! [`ConnectionsSection`](crate::extensions::connections::ConnectionsSection)'s, with their dialogs.
//!
//! What moves: the field of the key unfolds under its line and folds away once it is saved, and the
//! words of both lines fade to the next ones.

use gpui_design_system::{Block, Button, Card, Field, SettingRow, presence, space};
use gpui_kit::base::input::Input;
use gpui_kit::{
    AnyElement, Context, IntoElement, ParentElement, SharedString, Styled, Window, div,
};

use super::groups;
use crate::commands::{boxed, problem_line};
use crate::design::step;
use crate::extensions::connections::titled;
use crate::glyphs;
use crate::sentences::{say, say_count};
use crate::settings::SettingsPage;
use crate::settings::subject::{Line, Subject, place};

pub static SUBJECT: Subject<SettingsPage> = Subject::new(
    "connections",
    groups::uses,
    glyphs::PLUG,
    || say!("settings.subjects.connections.title"),
    LINES,
)
.shown(|page, cx| !page.is_of_all(cx))
.off(|page, cx| page.connections().read(cx).is_used(cx) == Some(false))
.waits(|page, cx| {
    let waiting = page.connections().read(cx).waiting();
    let said = || say_count!("settings.subjects.connections.to_look_at", waiting);
    (waiting > 0).then(|| said().into())
})
.read(|page, cx| {
    let section = page.connections().clone();
    // Its row says what waits, whichever subject is shown.
    let follows = cx.observe(&section, |_, _, cx| cx.notify());
    section.update(cx, |section, cx| {
        section.followed = Some(follows);
        section.read(cx);
    });
    // The shell, which has the registry, is opening the page now.
    let page = cx.weak_entity();
    cx.defer(move |cx| {
        page.update(cx, |page, cx| {
            if let Some(registry) = page.registry(cx) {
                let section = page.connections().clone();
                section.update(cx, |section, cx| section.follow(&registry, cx));
            }
        })
        .ok();
    });
})
.draw(draw);

const LINES: &[Line<SettingsPage>] = &[
    Line::new("connections", || {
        say!("settings.subjects.connections.services")
    })
    .also(|| say!("settings.subjects.connections.words.services")),
    Line::new("connections", || say!("settings.subjects.connections.use"))
        .also(|| say!("settings.subjects.connections.words.use")),
    Line::new("web", || say!("settings.subjects.connections.web.searches"))
        .also(|| say!("settings.subjects.connections.words.web")),
    Line::new("web", || say!("settings.subjects.connections.web.key"))
        .also(|| say!("settings.subjects.connections.words.key")),
];

fn draw(
    page: &mut SettingsPage,
    window: &mut Window,
    cx: &mut Context<SettingsPage>,
) -> Vec<AnyElement> {
    // Where they come from, when all machines share some.
    let services = crate::all_settings::around(
        &page.all_settings,
        "connections",
        page.has_hub(cx),
        page.of.as_deref(),
        page.connections().clone().into_any_element(),
        cx,
    );
    vec![
        place("connections", services).into_any_element(),
        place("web", web(page, window, cx)).into_any_element(),
    ]
}

/// The web: what searches it, and the key of Brave Search, typed once and never shown.
fn web(page: &mut SettingsPage, window: &mut Window, cx: &mut Context<SettingsPage>) -> AnyElement {
    let field = page.web_field(window, cx);
    let state = page.web_key_state(cx);
    // Open for the key that is saved now: another state folds it.
    let open = window.use_keyed_state("web-key-open", cx, |_, _| None::<&'static str>);
    let (saving, refused) = (page.web_saving, page.web_refused.clone());
    let typing = *open.read(cx) == Some(state) || saving || refused.is_some();
    let toggled = open.clone();
    let button = Button::secondary(
        "web-key-change",
        match state {
            "missing" => say!("settings.subjects.connections.web.add_key"),
            _ => say!("settings.subjects.connections.web.change_key"),
        },
    )
    .expanded(typing)
    .on_click(move |_, _, cx| {
        toggled.update(cx, |open, cx| {
            *open = if typing { None } else { Some(state) };
            cx.notify();
        });
    });
    let searches = SettingRow::new(
        "web-searches",
        say!("settings.subjects.connections.web.searches"),
    )
    .line(match state {
        "set" => say!("settings.subjects.connections.web.brave"),
        _ => say!("settings.subjects.connections.web.duck"),
    });
    let key = SettingRow::new("web-key-row", say!("settings.subjects.connections.web.key"))
        .line(match state {
            "set" => say!("settings.subjects.connections.web.key_set"),
            "refused" => say!("settings.subjects.connections.web.key_refused"),
            _ => say!("settings.subjects.connections.web.key_missing"),
        })
        .control(button);
    let closes = open.clone();
    let save = Button::secondary("web-key-save", say!("common.save"))
        .disabled(saving)
        .on_click(cx.listener(move |page, _, window, cx| {
            page.save_web_key(window, cx);
            closes.update(cx, |open, _| *open = None);
        }));
    let field = div()
        .px(step::WIDE)
        .pb(space::MD)
        .flex()
        .flex_col()
        .child(
            Field::new(
                "web-key-field",
                say!("settings.subjects.connections.web.key_new"),
                div()
                    .flex()
                    .items_center()
                    .gap(space::SM)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(boxed("web-key", Input::new(&field), cx)),
                    )
                    .child(save),
            )
            .hint(say!("settings.subjects.connections.web.key_hint")),
        )
        .child(problem_line(
            "web-key-error",
            refused.map(SharedString::from),
            space::SM,
            cx,
        ));
    let card = Card::new()
        .id("web")
        .block(Block::new().child(searches))
        .block(
            Block::new()
                .child(key)
                .child(presence("web-key-field-block", typing, field)),
        );
    titled(
        "web",
        say!("settings.subjects.connections.web.title"),
        Some(say!("settings.subjects.connections.web.line")),
        card,
        cx,
    )
}

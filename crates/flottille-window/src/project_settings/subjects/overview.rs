//! Overview: where the project is, who works in it, what rings here, and leaving it.
//!
//! What moves: a bot's line and a machine's unfold as they come and fold away as they go; a bot's
//! chevron goes right and its name lights under the mouse.

use gpui_design_system::color::mix;
use gpui_design_system::motion::HOVER;
use gpui_design_system::{
    Button, Icon, Skeleton, Switch, awaiting, fade, hoverable, icon, palette, space,
};
use gpui_kit::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement as _, Styled, TestSupportExt as _, Window, div,
};

use super::super::{ProjectSettingsPage, shown_folder};
use super::groups;
use crate::a11y::Told as _;
use crate::design::{HEADER, Scale as _, radius, step};
use crate::face::FaceSize;
use crate::glyphs;
use crate::model::Bot;
use crate::notification_settings::project_line;
use crate::sentences::say;
use crate::settings::card::{SettingsCard, line, part, setting};
use crate::settings::subject::{Line, Subject, place};
use crate::shell::Selection;

pub static SUBJECT: Subject<ProjectSettingsPage> = Subject::new(
    "overview",
    groups::top,
    glyphs::SLIDERS,
    || say!("project_settings.overview.title"),
    LINES,
)
.draw(draw);

/// The two kinds that ring most, always in sight; the others are under "More".
const FIRST: [&str; 2] = ["report", "failure"];

const LINES: &[Line<ProjectSettingsPage>] = &[
    Line::new("where", || say!("project_settings.overview.is_at"))
        .also(|| say!("project_settings.words.is_at")),
    Line::new("bots", || say!("project_settings.overview.bots")),
    Line::new("rings", || say!("project_settings.overview.rings"))
        .also(|| say!("project_settings.words.rings")),
    Line::new("hidden", || say!("project_settings.overview.hide"))
        .also(|| say!("project_settings.words.hide")),
    Line::new("removal", || say!("project_settings.overview.remove"))
        .also(|| say!("project_settings.words.remove")),
];

fn draw(
    page: &mut ProjectSettingsPage,
    window: &mut Window,
    cx: &mut Context<ProjectSettingsPage>,
) -> Vec<AnyElement> {
    vec![
        place("where", is_at(page, cx)).into_any_element(),
        place("bots", bots(page, window, cx)).into_any_element(),
        place("rings", rings(page, window, cx)).into_any_element(),
        leaving(page, cx),
    ]
}

fn is_at(page: &ProjectSettingsPage, cx: &Context<ProjectSettingsPage>) -> AnyElement {
    let p = palette(cx);
    let shown = page.shell.machine().map(str::to_owned);
    let homes = &page.people.homes;
    let here = homes.iter().find(|home| match &shown {
        Some(machine) => home.machine == *machine,
        None => home.here,
    });
    let machine = here.map(|home| home.machine.clone());
    let mut card = SettingsCard::new("project-where")
        .title(say!("project_settings.overview.is_at"))
        .line(setting(
            "project-where-here",
            machine.unwrap_or_else(|| say!("project_settings.overview.this_machine").to_owned()),
            Some(shown_folder(&page.folder).into()),
            div(),
            cx,
        ));
    for home in homes {
        if here.is_some_and(|here| here.machine == home.machine) {
            continue;
        }
        let other = (home.project != page.name)
            .then(|| say!("project_settings.overview.named", name = home.project).into());
        card = card.line(setting(
            &format!("project-where-{}", home.machine),
            home.machine.clone(),
            other,
            div()
                .id(part("project-where-state", &home.machine))
                .reads(SharedString::from(home.state.clone()))
                .text_interface()
                .text_color(p.mute)
                .child(SharedString::from(home.state.clone()))
                .test_support(),
            cx,
        ));
    }
    card.into_any_element()
}

fn bots(
    page: &ProjectSettingsPage,
    window: &mut Window,
    cx: &mut Context<ProjectSettingsPage>,
) -> AnyElement {
    let p = palette(cx);
    let mut card = SettingsCard::new("project-bots").title(say!("project_settings.overview.bots"));
    if page.people.bots.is_empty() {
        card = card.line(
            line().child(
                div()
                    .id("project-no-bot")
                    .reads(say!("project_settings.overview.no_bot"))
                    .text_interface()
                    .text_color(p.mute)
                    .child(say!("project_settings.overview.no_bot"))
                    .test_support(),
            ),
        );
    }
    for bot in &page.people.bots {
        card = card.line(bot_line(page, bot, window, cx));
    }
    card.into_any_element()
}

fn bot_line(
    page: &ProjectSettingsPage,
    bot: &Bot,
    window: &mut Window,
    cx: &mut Context<ProjectSettingsPage>,
) -> AnyElement {
    const FACE: f32 = crate::design::switcher::FACE;
    let p = palette(cx);
    let id = part("project-bot", &bot.id);
    let focus = window
        .use_keyed_state(part("project-bot-focus", &bot.id), cx, |_, cx| {
            cx.focus_handle().tab_stop(true)
        })
        .read(cx)
        .clone();
    let reached = focus.is_focused(window) && window.last_input_was_keyboard();
    let lit = fade(part("project-bot-lit", &bot.id), reached, HOVER, window, cx);
    let face_id = part("project-bot-face", &bot.id);
    let face = crate::bots::face(bot, face_id, FaceSize::Row, FACE, false, window, cx)
        .unwrap_or_else(|| crate::bots::avatar(bot, FACE, None, false, window, cx));
    let name = SharedString::from(bot.name.clone());
    let (shell, opened) = (page.shell.clone(), bot.id.clone());
    let row = div()
        .id(id)
        .aria_label(name.clone())
        .cursor_pointer()
        .track_focus(&focus)
        .rounded(radius::CONTROL)
        .presses(move |_, window, cx| {
            let bot = Selection::Bot(opened.clone());
            shell
                .update(cx, |shell, cx| shell.open(bot, window, cx))
                .ok();
        });
    hoverable(row, move |row, over| {
        let over = over.max(lit);
        row.child(
            line()
                .child(div().flex_none().child(face))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_interface()
                        .text_color(p.text)
                        .child(name),
                )
                .child(
                    div().flex_none().w(space::LG).pl(step::HAIR * over).child(
                        icon(Icon::Next)
                            .size(space::MD)
                            .text_color(mix(p.faint, p.text, over)),
                    ),
                ),
        )
    })
    .into_any_element()
}

fn rings(
    page: &ProjectSettingsPage,
    window: &mut Window,
    cx: &mut Context<ProjectSettingsPage>,
) -> AnyElement {
    let known = page.notifications.read(cx).shown().is_some();
    let of = |kind: &str, cx: &mut Context<ProjectSettingsPage>| {
        project_line(&page.notifications, kind, &page.shell, cx)
    };
    let mut card = SettingsCard::new("project-rings")
        .title(say!("project_settings.overview.rings"))
        .sentence(say!("project_settings.overview.rings_line"));
    for kind in FIRST {
        card = card.line(of(kind, cx));
    }
    let others = flottille_core::notification_settings::KINDS
        .iter()
        .filter(|kind| !FIRST.contains(kind));
    let mut more = div().flex().flex_col();
    for kind in others {
        more = more.child(of(kind, cx));
    }
    let more = page.more("overview", more, window, cx);
    awaiting(
        "project-rings-waiting",
        !known,
        Skeleton::new("project-rings-skeleton").h(HEADER),
        card.line(more),
    )
    .into_any_element()
}

/// Out of this machine's list, or out of Flottille.
fn leaving(page: &ProjectSettingsPage, cx: &mut Context<ProjectSettingsPage>) -> AnyElement {
    let (shell, name) = (page.shell.clone(), page.name.clone());
    let hidden = page.people.hidden;
    let hide = Switch::new(
        "project-hidden",
        hidden.unwrap_or_default(),
        say!("project_settings.overview.hide"),
    )
    .unlabelled()
    .on_click(move |_, window, cx| {
        let hidden = hidden.unwrap_or_default();
        shell
            .update(cx, |shell, cx| match hidden {
                true => shell.show_project(&name, window, cx),
                false => shell.hide_project(&name, window, cx),
            })
            .ok();
    });
    let remove = Button::secondary(
        "remove-project",
        say!("project_settings.overview.remove_button"),
    )
    .on_click(cx.listener(|this, _, _, cx| this.ask_removal(cx)));
    let mut card = SettingsCard::new("project-leaving");
    if hidden.is_some() {
        card = card.line(place(
            "hidden",
            setting(
                "project-hide",
                say!("project_settings.overview.hide"),
                Some(say!("project_settings.overview.hide_line").into()),
                hide,
                cx,
            ),
        ));
    }
    card.line(place(
        "removal",
        setting(
            "project-remove",
            say!("project_settings.overview.remove"),
            Some(say!("project_settings.overview.remove_line").into()),
            remove,
            cx,
        ),
    ))
    .into_any_element()
}

//! General: who the user is, the look of the window, what is hidden here. Its look and what it
//! hides are this computer's alone.
//!
//! What moves: light or dark unfolds while the window follows no desktop's colours, and folds away
//! once it does; why it cannot follow them, and why the look kept could not be read, unfold.

use gpui_design_system::appearance::{self, Appearance, Source};
use gpui_design_system::theme::Shade;
use gpui_design_system::{Icon, Segmented, Switch, palette, presence_of, space};
use gpui_kit::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, SharedString, Styled,
    TestSupportExt as _, Window, div,
};

use super::groups;
use crate::a11y::Told as _;
use crate::design::Scale as _;
use crate::sentences::say;
use crate::settings::SettingsPage;
use crate::settings::card::{SettingsCard, setting};
use crate::settings::subject::{Line, Subject, place};

pub static SUBJECT: Subject<SettingsPage> = Subject::new(
    "general",
    groups::top,
    Icon::Settings,
    || say!("settings.subjects.general.title"),
    LINES,
)
.shown(|page, cx| !page.is_of_all(cx))
.draw(draw);

const LINES: &[Line<SettingsPage>] = &[
    Line::new("about", || say!("settings.subjects.general.about"))
        .also(|| say!("settings.subjects.general.words.about")),
    Line::new("about", || say!("settings.subjects.general.name")),
    Line::new("about", || say!("settings.subjects.general.pronouns"))
        .also(|| say!("settings.subjects.general.words.pronouns")),
    Line::new("about", || say!("settings.subjects.general.notes"))
        .also(|| say!("settings.subjects.general.words.notes")),
    Line::new("appearance", || say!("settings.subjects.general.look"))
        .also(|| say!("settings.subjects.general.words.appearance")),
    Line::new("appearance", || say!("settings.subjects.general.follow"))
        .also(|| say!("settings.subjects.general.words.colours")),
    Line::new("appearance", || say!("settings.subjects.general.shade"))
        .also(|| say!("settings.subjects.general.words.shade")),
    Line::new("hidden", || say!("settings.subjects.general.hidden"))
        .also(|| say!("settings.subjects.general.words.hidden")),
];

fn draw(
    page: &mut SettingsPage,
    window: &mut Window,
    cx: &mut Context<SettingsPage>,
) -> Vec<AnyElement> {
    page.place_about(false, window, cx);
    let look = look(page, cx);
    let mut blocks = vec![
        place("about", page.about().clone()).into_any_element(),
        place("appearance", page.marked("appearance", look, cx)).into_any_element(),
    ];
    // What is hidden is this computer's own: another machine has none of it.
    if page.of.is_none() {
        blocks.push(place("hidden", page.hidden().clone()).into_any_element());
    }
    blocks
}

fn look(page: &SettingsPage, cx: &mut Context<SettingsPage>) -> AnyElement {
    let p = palette(cx);
    let known = page.appearance_known();
    let shown = appearance::shown(cx);
    let shade = (page.appearance.clone().unwrap_or(shown.clone())).shade;
    let follows = matches!(shown.source, Source::Desktop(_));
    let refused = crate::settings::desktop::omarchy_refused(cx);
    let can = known && (refused.is_none() || follows);
    let this = cx.entity().downgrade();
    let choose = move |source: Source, shade: Shade, cx: &mut gpui_kit::App| {
        let appearance = Appearance { source, shade };
        this.update(cx, |this, cx| this.choose_appearance(appearance, cx))
            .ok();
    };
    let chooses = choose.clone();
    let follow = Switch::new(
        "appearance-follow",
        follows,
        say!("settings.subjects.general.follow"),
    )
    .unlabelled()
    .disabled(!can)
    .on_click(move |_, _, cx| {
        let source = match follows {
            true => Source::Theme(crate::OWN_THEME.into()),
            false => Source::Desktop(crate::OMARCHY.into()),
        };
        chooses(source, shade, cx)
    });
    let shades = Segmented::new(
        "appearance-shade",
        say!("settings.subjects.general.shade"),
        [
            ("light", say!("settings.appearance.light")),
            ("dark", say!("settings.appearance.dark")),
        ],
        match shown.shade {
            Shade::Light => 0,
            Shade::Dark => 1,
        },
    )
    .disabled(!known)
    .on_choose(move |at, _, cx| {
        let shade = match at {
            0 => Shade::Light,
            _ => Shade::Dark,
        };
        choose(Source::Theme(crate::OWN_THEME.into()), shade, cx)
    });
    let unread = (page.appearance_unread.as_ref())
        .map(|why| SharedString::from(say!("settings.appearance.unread", why = why)));
    let unread = presence_of("appearance-unread-line", unread, move |line| {
        div()
            .id("appearance-unread")
            .reads(line.clone())
            .pb(space::SM)
            .text_detail()
            .text_color(p.mute)
            .child(line)
            .test_support()
            .into_any_element()
    });
    let hint = refused.unwrap_or_else(|| say!("settings.subjects.general.follow_line").to_owned());
    SettingsCard::new("look")
        .title(say!("settings.subjects.general.look"))
        .line(
            div()
                .child(setting(
                    "appearance-follow",
                    say!("settings.subjects.general.follow"),
                    Some(hint.into()),
                    follow,
                    cx,
                ))
                .child(unread),
        )
        .line_while(
            "appearance-shade-block",
            !follows,
            setting(
                "appearance-shade",
                say!("settings.subjects.general.shade"),
                None,
                shades,
                cx,
            ),
        )
        .into_any_element()
}

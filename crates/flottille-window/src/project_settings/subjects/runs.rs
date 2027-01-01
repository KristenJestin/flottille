//! What they run: the project's tasks ([`crate::tasks`], a view of its own), the user's screen, and
//! what is never run.

use gpui_design_system::{Button, Icon, Switch, palette, space};
use gpui_kit::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Styled,
    TestSupportExt as _, Window, div,
};

use super::super::rare::line_of;
use super::super::{ProjectSettingsPage, Typed, WINDOWS_HINT};
use super::groups;
use crate::a11y::Told as _;
use crate::design::{Scale as _, step};
use crate::sentences::say;
use crate::settings::card::{SettingsCard, setting, setting_text};
use crate::settings::subject::{Line, Subject, place};

pub static SUBJECT: Subject<ProjectSettingsPage> = Subject::new(
    "runs",
    groups::sessions,
    Icon::Play,
    || say!("project_settings.runs.title"),
    LINES,
)
.draw(draw);

const LINES: &[Line<ProjectSettingsPage>] = &[
    Line::new("tasks", || say!("project_settings.runs.tasks"))
        .also(|| say!("project_settings.words.tasks")),
    Line::new("windows", || say!("project_settings.runs.windows"))
        .also(|| say!("project_settings.words.windows")),
    Line::new("never", || say!("project_settings.runs.never"))
        .also(|| say!("project_settings.words.never"))
        .unfold(|page, cx| page.open_more("runs", cx)),
];

fn draw(
    page: &mut ProjectSettingsPage,
    window: &mut Window,
    cx: &mut Context<ProjectSettingsPage>,
) -> Vec<AnyElement> {
    let this = cx.entity().downgrade();
    let windows = Switch::new(
        "project-windows",
        page.windows,
        say!("project_settings.runs.windows"),
    )
    .unlabelled()
    .on_click(move |_, _, cx| {
        this.update(cx, |this, cx| this.toggle_windows(cx)).ok();
    });
    let windows = SettingsCard::new("project-windows-card").line(setting(
        "project-windows",
        say!("project_settings.runs.windows"),
        Some(say!("project_settings.runs.windows_line").into()),
        windows,
        cx,
    ));
    let p = palette(cx);
    let hint = div()
        .id("project-windows-explained")
        .reads(WINDOWS_HINT)
        .py(space::MD)
        .flex()
        .flex_col()
        .gap(step::HAIR)
        .child(
            div()
                .text_interface()
                .text_color(p.text)
                .child(say!("project_settings.runs.windows_more")),
        )
        .child(div().text_detail().text_color(p.mute).child(WINDOWS_HINT))
        .test_support();
    let never = page.rare.as_ref().map(|rare| {
        let lines: Vec<String> = rare.never.iter().map(|words| line_of(words)).collect();
        let edit = Button::secondary("project-never-edit", say!("common.edit"))
            .on_click(cx.listener(|this, _, window, cx| this.type_rare(Typed::Never, window, cx)));
        setting_text(
            "project-never",
            say!("project_settings.runs.never"),
            &lines.join("\n"),
            say!("project_settings.runs.never_none"),
            true,
            edit,
            cx,
        )
    });
    let more = div().flex().flex_col().children(never).child(hint);
    let fold = page.more("runs", more, window, cx);
    let card = SettingsCard::new("project-runs-rare").line(fold);
    vec![
        place("tasks", page.tasks.clone()).into_any_element(),
        place("windows", windows).into_any_element(),
        place("never", card).into_any_element(),
    ]
}

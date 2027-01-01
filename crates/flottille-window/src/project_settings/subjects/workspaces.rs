//! Their workspaces: where the copies of the project go, how their branches are named, what makes one
//! ready and what undoes it. The steps are views of their own ([`crate::setup`]).

use gpui_design_system::{Button, Select, SelectOption, palette, space};
use gpui_kit::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, SharedString, Styled,
    TestSupportExt as _, Window, div,
};

use super::super::{PREFIX_SAVED, ProjectSettingsPage, Typed};
use super::groups;
use crate::a11y::Told as _;
use crate::design::{SELECT, Scale as _, WIDE_SELECT};
use crate::glyphs;
use crate::sentences::{say, say_count};
use crate::settings::Reveal;
use crate::settings::card::{SettingsCard, setting, setting_over, setting_text};
use crate::settings::own::Own;
use crate::settings::subject::{Line, Subject, place};
use crate::workspaces_folder::{Place, relative_to_home};

pub static SUBJECT: Subject<ProjectSettingsPage> = Subject::new(
    "workspaces",
    groups::sessions,
    glyphs::WORKSPACE,
    || say!("project_settings.workspaces.title"),
    LINES,
)
.draw(draw);

const LINES: &[Line<ProjectSettingsPage>] = &[
    Line::new("workspaces", || say!("project_settings.workspaces.place"))
        .also(|| say!("project_settings.words.place")),
    Line::new("workspaces", || say!("project_settings.workspaces.prefix"))
        .also(|| say!("project_settings.words.branch")),
    Line::new("workspaces", || say!("project_settings.workspaces.format"))
        .also(|| say!("project_settings.words.branch")),
    Line::new("setup", || say!("project_settings.workspaces.ready"))
        .also(|| say!("project_settings.words.setup")),
    Line::new("teardown", || say!("project_settings.workspaces.undone"))
        .also(|| say!("project_settings.words.teardown")),
    Line::new("workspaces-more", || {
        say!("project_settings.workspaces.limit")
    })
    .also(|| say!("project_settings.words.limit"))
    .unfold(|page, cx| page.open_more("workspaces", cx)),
    Line::new("workspaces-more", || {
        say!("project_settings.workspaces.variables")
    })
    .also(|| say!("project_settings.words.variables"))
    .unfold(|page, cx| page.open_more("workspaces", cx)),
];

/// The time limits of a step that are offered, in minutes.
const LIMITS: [u64; 5] = [5, 10, 30, 60, 120];

fn draw(
    page: &mut ProjectSettingsPage,
    window: &mut Window,
    cx: &mut Context<ProjectSettingsPage>,
) -> Vec<AnyElement> {
    let copies = SettingsCard::new("project-workspaces")
        .sentence(say!("project_settings.workspaces.line"))
        .line(is_made_in(page, cx))
        .line(prefix(page, cx))
        .line(format(page, cx));
    let mut blocks = vec![
        place("workspaces", copies).into_any_element(),
        place("setup", page.setup.clone()).into_any_element(),
        place("teardown", page.teardown.clone()).into_any_element(),
    ];
    if let Some(rare) = page.rare.clone() {
        let body = more(&rare, cx);
        let fold = page.more("workspaces", body, window, cx);
        let card = SettingsCard::new("project-workspaces-rare").line(fold);
        blocks.push(place("workspaces-more", card).into_any_element());
    }
    blocks
}

/// The folder they are made in: every project's, or one of the project's own.
fn is_made_in(page: &ProjectSettingsPage, cx: &mut Context<ProjectSettingsPage>) -> AnyElement {
    let section = page.workspaces.read(cx);
    let shown = section.shown();
    let own = section.place() == Place::Own;
    let everywhere = shown
        .and_then(|shown| shown.default_folder.as_deref())
        .map(relative_to_home)
        .unwrap_or_default();
    let path = shown
        .filter(|_| own)
        .and_then(|shown| shown.path.clone())
        .unwrap_or_default();
    // A folder that cannot be followed, or read, is said under it.
    let wrong = shown
        .and_then(|shown| shown.error.clone().or_else(|| shown.fallback.clone()))
        .or_else(|| section.problem().map(str::to_owned));
    let (chooses, changes, follows) = (
        page.workspaces.downgrade(),
        page.workspaces.downgrade(),
        page.workspaces.downgrade(),
    );
    let last = match own {
        true => SharedString::from(path),
        false => say!("project_settings.workspaces.own").into(),
    };
    let select = Select::new(
        "project-workspaces-place",
        [
            SelectOption::new("data", say!("project_settings.workspaces.as_everywhere")),
            SelectOption::new("own", last),
        ],
        usize::from(own),
    )
    .width(WIDE_SELECT)
    .disabled(shown.is_none())
    .on_choose(move |at, window, cx| {
        let place = [Place::Data, Place::Own][at];
        chooses
            .update(cx, |section, cx| section.choose(place, window, cx))
            .ok();
    });
    let change = own.then(|| {
        Button::secondary("project-workspaces-change", say!("common.change")).on_click(
            move |_, window, cx| {
                changes
                    .update(cx, |section, cx| section.edit(window, cx))
                    .ok();
            },
        )
    });
    let controls = div()
        .flex()
        .items_center()
        .gap(space::SM)
        .children(change)
        .child(select);
    let line = Own::new(
        "project-workspaces-in",
        say!("project_settings.workspaces.place"),
        own,
        everywhere,
    )
    .base(&page.shell, Reveal::Line("sessions", "workspaces"))
    .on_follow(move |window, cx| {
        follows
            .update(cx, |section, cx| section.choose(Place::Data, window, cx))
            .ok();
    })
    .line(controls, cx);
    div()
        .child(line)
        .child(crate::commands::problem_line(
            "project-workspaces-wrong",
            wrong.map(SharedString::from),
            space::SM,
            cx,
        ))
        .into_any_element()
}

fn prefix(page: &ProjectSettingsPage, cx: &mut Context<ProjectSettingsPage>) -> AnyElement {
    let kept = page.branch_prefix.clone().unwrap_or_default();
    let refused = ProjectSettingsPage::refused_by_format(kept.trim(), &page.branch_format, cx);
    let example = match kept.trim() {
        "" => "fix-export".to_owned(),
        prefix => format!("{prefix}/fix-export"),
    };
    let edit = Button::secondary("project-prefix-edit", say!("common.change"))
        .disabled(page.branch_prefix.is_none() || page.unread.holds(PREFIX_SAVED, cx))
        .on_click(cx.listener(|this, _, window, cx| this.edit_branch_prefix(window, cx)));
    let p = palette(cx);
    let ink = match refused {
        Some(_) => p.wait_ink(),
        None => p.mute,
    };
    let said = refused.unwrap_or_else(|| {
        say!("project_settings.workspaces.prefix_line", branch = example).into()
    });
    let said = div()
        .id("project-prefix-hint")
        .reads(said.clone())
        .text_detail()
        .text_color(ink)
        .child(said)
        .test_support()
        .into_any_element();
    setting_over(
        "project-prefix",
        say!("project_settings.workspaces.prefix"),
        Some(said),
        edit,
        cx,
    )
    .into_any_element()
}

fn format(page: &ProjectSettingsPage, cx: &mut Context<ProjectSettingsPage>) -> AnyElement {
    let format = page.branch_format.read(cx);
    let saved = format.saved().map(str::to_owned);
    let said = match saved.as_deref() {
        Some("") | None => say!("project_settings.workspaces.any_name").to_owned(),
        Some(format) => format.to_owned(),
    };
    let opens = page.branch_format.downgrade();
    let edit = Button::secondary("project-format-edit", say!("common.change"))
        .disabled(saved.is_none() || format.is_saving(cx))
        .on_click(move |_, window, cx| {
            opens.update(cx, |format, cx| format.edit(window, cx)).ok();
        });
    setting(
        "project-format",
        say!("project_settings.workspaces.format"),
        Some(said.into()),
        edit,
        cx,
    )
    .into_any_element()
}

fn more(rare: &super::super::Rare, cx: &mut Context<ProjectSettingsPage>) -> AnyElement {
    let mut limits: Vec<u64> = LIMITS.iter().map(|minutes| minutes * 60).collect();
    if !limits.contains(&rare.run_limit) {
        limits.push(rare.run_limit);
        limits.sort();
    }
    let options = limits.iter().map(|seconds| {
        let said = match (seconds % 3600, seconds % 60) {
            (0, _) => say_count!("project_settings.workspaces.hours", seconds / 3600),
            (_, 0) => say_count!("project_settings.workspaces.minutes", seconds / 60),
            _ => say_count!("project_settings.workspaces.seconds", *seconds),
        };
        SelectOption::new(seconds.to_string(), said)
    });
    let options: Vec<_> = options.collect();
    let at = limits.iter().position(|limit| *limit == rare.run_limit);
    let this = cx.entity().downgrade();
    let limit = Select::new("project-limit-choice", options, at.unwrap_or_default())
        .width(SELECT)
        .on_choose(move |at, _, cx| {
            let seconds = limits[at];
            this.update(cx, |this, cx| {
                this.choose_key("run_time_limit", seconds, cx)
            })
            .ok();
        });
    let change = Button::secondary("project-variables-edit", say!("common.edit"))
        .on_click(cx.listener(|this, _, window, cx| this.type_rare(Typed::Variables, window, cx)));
    let variables = rare.variables.iter();
    let variables: Vec<_> = variables
        .map(|(name, value)| format!("{name}={value}"))
        .collect();
    div()
        .flex()
        .flex_col()
        .child(setting(
            "project-limit",
            say!("project_settings.workspaces.limit"),
            Some(say!("project_settings.workspaces.limit_line").into()),
            limit,
            cx,
        ))
        .child(setting_text(
            "project-variables",
            say!("project_settings.workspaces.variables"),
            &variables.join("\n"),
            say!("project_settings.none_yet"),
            true,
            change,
            cx,
        ))
        .into_any_element()
}

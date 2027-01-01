//! Approvals: who decides in Auto, and what it is told.
//!
//! What moves: the model unfolds under the switch and folds away with it; the card takes the place of
//! its skeleton once the providers are known.

use gpui_design_system::{Skeleton, Switch, awaiting, space};
use gpui_kit::{AnyElement, Context, IntoElement, ParentElement, Styled, Window, div};

use super::groups;
use crate::design::HEADER;
use crate::glyphs;
use crate::sentences::say;
use crate::settings::SettingsPage;
use crate::settings::card::{SettingsCard, model_line, setting};
use crate::settings::subject::{Line, Subject, place};

pub static SUBJECT: Subject<SettingsPage> = Subject::new(
    "approvals",
    groups::crew,
    glyphs::SHIELD,
    || say!("settings.subjects.approvals.title"),
    LINES,
)
.shown(|page, cx| !page.is_of_all(cx))
.draw(draw);

const LINES: &[Line<SettingsPage>] = &[
    Line::new("judge", || say!("settings.subjects.approvals.switch"))
        .also(|| say!("settings.subjects.approvals.words.judge")),
    Line::new("judge", || say!("settings.subjects.approvals.model"))
        .also(|| say!("settings.subjects.approvals.words.model")),
    Line::new("judge-guidance", || {
        say!("settings.subjects.approvals.told")
    })
    .also(|| say!("settings.subjects.approvals.words.told")),
];

fn draw(
    page: &mut SettingsPage,
    _: &mut Window,
    cx: &mut Context<SettingsPage>,
) -> Vec<AnyElement> {
    let judge = judge_card(page, cx);
    let told = page.judge_guidance().clone().into_any_element();
    vec![
        place("judge", page.marked("judge", judge, cx)).into_any_element(),
        place("judge-guidance", page.marked("guidance", told, cx)).into_any_element(),
    ]
}

fn judge_card(page: &SettingsPage, cx: &mut Context<SettingsPage>) -> AnyElement {
    let on = page.judge_on();
    let switch = Switch::new(
        "judge-switch",
        on,
        say!("settings.subjects.approvals.switch"),
    )
    .unlabelled()
    .disabled(page.judge_pending)
    .on_click(cx.listener(|this, _, _, cx| this.flip_judge(cx)));
    let name = say!("settings.subjects.approvals.model");
    let model = model_line(
        "judge-model-line",
        name,
        Some(say!("settings.subjects.approvals.model_line")),
        page.judge_choice(name, cx),
        cx,
    );
    let unready = crate::not_ready::not_ready(
        "judge",
        &page.providers,
        crate::not_ready::opens_providers(page.shell.clone()),
        cx,
    );
    let card = SettingsCard::new("judge-card")
        .title(say!("settings.subjects.approvals.in_auto"))
        .sentence(say!("settings.subjects.approvals.in_auto_line"))
        .line(setting(
            "judge",
            say!("settings.subjects.approvals.switch"),
            None,
            switch,
            cx,
        ))
        .line_while(
            "judge-model-block",
            on,
            div().pb(space::XS).child(model).child(unready),
        );
    awaiting(
        "judge-waiting",
        !page.providers.known,
        Skeleton::new("judge-skeleton").h(HEADER),
        card,
    )
    .into_any_element()
}

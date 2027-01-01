//! How they work: what the project's sessions start on, and how many agents one may have at work.

use gpui_design_system::{Chosen, ModelChoice, Select, SelectOption};
use gpui_kit::{AnyElement, Context, IntoElement, Window};

use super::super::{ProjectSettingsPage, Saving};
use super::groups;
use crate::design::SELECT;
use crate::glyphs;
use crate::opening::For;
use crate::sentences::{say, say_count};
use crate::settings::Reveal;
use crate::settings::card::{SettingsCard, setting};
use crate::settings::own::Own;
use crate::settings::subject::{Line, Subject, place};

pub static SUBJECT: Subject<ProjectSettingsPage> = Subject::new(
    "works",
    groups::sessions,
    glyphs::SESSION,
    || say!("project_settings.works.title"),
    LINES,
)
// A machine of a version that does not say what its projects start on has nothing here.
.shown(|page, _| page.rare.is_some())
.draw(draw);

const LINES: &[Line<ProjectSettingsPage>] = &[
    Line::new("works", || say!("project_settings.works.model"))
        .also(|| say!("project_settings.words.model")),
    Line::new("works", || say!("project_settings.works.children"))
        .also(|| say!("project_settings.words.children"))
        .unfold(|page, cx| page.open_more("works", cx)),
];

fn draw(
    page: &mut ProjectSettingsPage,
    window: &mut Window,
    cx: &mut Context<ProjectSettingsPage>,
) -> Vec<AnyElement> {
    let Some(rare) = page.rare.clone() else {
        return Vec::new();
    };
    let providers = &page.people.providers;
    let own = rare.provider.is_some() || rare.model.is_some();
    let started = providers.new_session.as_ref();
    let title = |name: &str| {
        let known = providers.get(name);
        known.map_or_else(|| name.to_owned(), |provider| provider.title.clone())
    };
    let everywhere = match started {
        Some((provider, model, _)) => providers
            .model_said(provider, model.as_deref())
            .unwrap_or_else(|| title(provider)),
        None => say!("project_settings.works.recommended").to_owned(),
    };
    let name = say!("project_settings.works.model");
    // The model alone is one of the provider every project starts on.
    let base = started.map(|(provider, model, _)| (provider.clone(), model.clone()));
    let (provider, model) = match own {
        true => (
            rare.provider
                .clone()
                .or(base.clone().map(|(provider, _)| provider)),
            rare.model.clone(),
        ),
        false => match base.clone() {
            Some((provider, model)) => (Some(provider), model),
            None => (None, None),
        },
    };
    let chosen = match provider {
        Some(provider) => providers.chosen(&provider, model.as_deref()),
        None => Chosen::First,
    };
    let this = cx.entity().downgrade();
    let choice = crate::model_choice::dressed(
        ModelChoice::new("project-model", name, chosen),
        crate::model_choice::offered(providers, None),
        crate::not_ready::opens_providers(page.shell.clone()),
    )
    .follows()
    // A project keeps no effort: the model's own.
    .models(
        (providers.model_entries().into_iter()).map(|model| model.efforts(Vec::<String>::new())),
    )
    .compact()
    .unlabelled(name)
    .on_choose(move |chosen, _, _, cx| {
        let (provider, model) = match chosen {
            Chosen::Model(provider, model) => (provider.to_string(), model.map(|m| m.to_string())),
            _ => (String::new(), None),
        };
        this.update(cx, |this, cx| {
            this.start_on(provider, model.unwrap_or_default(), cx)
        })
        .ok();
    });
    let follows = cx.entity().downgrade();
    let model = Own::new("project-model", name, own, everywhere)
        .base(&page.shell, Reveal::Line("sessions", "new-sessions"))
        .on_follow(move |_, cx| {
            follows
                .update(cx, |this, cx| {
                    this.start_on(String::new(), String::new(), cx)
                })
                .ok();
        })
        .line(choice, cx);
    let children = children(rare.children, cx);
    let more = setting(
        "project-children",
        say!("project_settings.works.children"),
        Some(say!("project_settings.works.children_line").into()),
        children,
        cx,
    );
    let more = page.more("works", more, window, cx);
    let card = SettingsCard::new("project-works")
        .sentence(say!("project_settings.works.line", project = page.name))
        .line(model)
        .line(more);
    vec![place("works", card).into_any_element()]
}

/// How many agents a session may have at work at once.
fn children(now: u64, cx: &mut Context<ProjectSettingsPage>) -> Select {
    let most = u64::from(*flottille_core::project::CHILDREN_CAP.end());
    let options = (1..=most).map(|n| {
        SelectOption::new(
            n.to_string(),
            say_count!("project_settings.works.agents", n),
        )
    });
    let options: Vec<_> = options.collect();
    let this = cx.entity().downgrade();
    let at = now.clamp(1, most) - 1;
    Select::new("project-children-choice", options, at as usize)
        .width(SELECT)
        .on_choose(move |at, _, cx| {
            this.update(cx, |this, cx| {
                this.choose_key("max_children", at as u64 + 1, cx)
            })
            .ok();
        })
}

impl ProjectSettingsPage {
    /// What its sessions start on, nothing to follow every project.
    fn start_on(&mut self, provider: String, model: String, cx: &mut Context<Self>) {
        let keys = serde_json::json!({"provider": provider, "model": model});
        self.save_keys(keys, For::no_form(Saving::Key("model")), cx);
    }
}

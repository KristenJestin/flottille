//! Approvals, the Auto judge: its model and its guidance.

use gpui_design_system::{
    Chosen, ModelChoice, Section, Skeleton, Switch, Toast, awaiting, palette, presence, space,
    toast,
};
use gpui_kit::{
    Context, Entity, InteractiveElement, IntoElement, ParentElement, Styled, TestSupportExt as _,
    div, px,
};

use super::SettingsPage;
use crate::actions::Command;
use crate::design::radius;
use crate::providers::Providers;
use crate::rules::RulesEditor;
use crate::sentences::say;

/// A judge, or a compactor, as the daemon lists it: its provider and its model, the provider's
/// default when none.
pub type Judge = (String, Option<String>);

/// What the page says of the judge's cost, under its model.
pub fn judge_quota() -> &'static str {
    say!("settings.judge.quota")
}

impl SettingsPage {
    pub fn judge_guidance(&self) -> &Entity<RulesEditor> {
        &self.judge_guidance
    }

    /// The judge as the page shows it: `None`, or a provider's title and the model.
    pub fn judge_shown(&self) -> (String, Option<String>) {
        match &self.providers.judge {
            None => (say!("settings.judge.none").into(), None),
            Some((name, model)) => {
                let title = self
                    .providers
                    .get(name)
                    .map_or_else(|| name.clone(), |p| p.title.clone());
                (
                    title,
                    Some(self.providers.model_line(name, model.as_deref())),
                )
            }
        }
    }

    /// Asks the daemon for this judge, or for none.
    pub fn choose_judge(&mut self, judge: Option<Judge>, cx: &mut Context<Self>) {
        if self.judge_pending || judge == self.providers.judge {
            cx.notify();
            return;
        }
        self.judge_pending = true;
        self.judge_refused = None;
        let (provider, model) = match judge {
            Some((provider, model)) => (Some(provider), model),
            None => (None, None),
        };
        self.shell
            .perform(Command::SetJudge { provider, model }, cx);
        cx.notify();
    }

    /// Whether the judge's switch shows it on: what it was asked to become while the daemon has
    /// not answered.
    pub fn judge_on(&self) -> bool {
        self.judge_turning
            .unwrap_or_else(|| self.providers.judge.is_some())
    }

    /// The judge's switch: off writes no judge (`judge = "none"`), on asks the daemon to pick
    /// one as for a user who never chose.
    fn flip_judge(&mut self, cx: &mut Context<Self>) {
        if self.judge_pending {
            return;
        }
        let on = !self.judge_on();
        self.judge_turning = Some(on);
        if !on {
            self.choose_judge(None, cx);
            return;
        }
        self.judge_pending = true;
        self.judge_refused = None;
        self.shell.perform(Command::PickJudge, cx);
        cx.notify();
    }

    /// The daemon's answer to a judge chosen: a toast says it.
    pub fn judge_answered(&mut self, refused: Option<String>, cx: &mut Context<Self>) {
        self.judge_pending = false;
        if refused.is_some() {
            self.judge_turning = None;
        }
        match &refused {
            Some(why) => toast(
                Toast::failure(say!("settings.judge.not_changed")).detail(why.clone()),
                cx,
            ),
            None => toast(
                Toast::success(say!("settings.judge.saved"))
                    .detail(say!("settings.judge.saved_when")),
                cx,
            ),
        }
        self.judge_refused = refused;
        cx.notify();
    }

    pub(super) fn judge_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let on = self.judge_on();
        let switch = Switch::new("judge-switch", on, say!("settings.judge.switch"))
            .hint(say!("settings.judge.hint"))
            .disabled(self.judge_pending)
            .on_click(cx.listener(|this, _, _, cx| this.flip_judge(cx)));
        let chosen = match &self.providers.judge {
            Some((provider, model)) => self.providers.chosen_running(provider, model.as_deref()),
            None => Chosen::First,
        };
        let this = cx.entity().downgrade();
        // Marked recommended: the model Flottille picks for the judge.
        let smallest = Providers::smallest();
        let providers = self.providers.clone();
        // A judge runs on its model's own effort: the daemon keeps none for it.
        let models = self
            .providers
            .model_entries_giving(&smallest)
            .into_iter()
            .map(|entry| entry.efforts(Vec::<String>::new()));
        let model = ModelChoice::new("judge", say!("settings.judge.model"), chosen);
        let model = self
            .dressed(model)
            .models(models)
            .picked(self.providers.judge_picked)
            .cost(judge_quota())
            .disabled(self.judge_pending)
            .on_choose(move |chosen, _, _, cx| {
                if let Chosen::Model(provider, model) = chosen {
                    let model = model
                        .map(|m| m.to_string())
                        .or_else(|| providers.recommended(&provider, &smallest));
                    let judge = (provider.to_string(), model);
                    this.update(cx, |this, cx| this.choose_judge(Some(judge), cx))
                        .ok();
                }
            });
        let unready = crate::not_ready::not_ready(
            "judge",
            &self.providers,
            crate::not_ready::opens_providers(self.shell.clone()),
            cx,
        );
        let card = div()
            .id("judge")
            .p(space::LG)
            .flex()
            .flex_col()
            .rounded(radius::CARD)
            .bg(p.card)
            .border_1()
            .border_color(p.card)
            .child(switch)
            .child(div().pt(space::SM).child(crate::extensions::usage_line(
                "judge-usage",
                say!("settings.judge.usage"),
                cx,
            )))
            .child(presence(
                "judge-model-block",
                on,
                div().pt(space::MD).child(model).child(unready),
            ))
            .test_support();
        // Its models are the providers': the card crossfades in from a skeleton once they are known.
        self.scoped(
            Section::new("judge", say!("settings.judge.title")),
            "judge",
            cx,
        )
        .child(awaiting(
            "judge-waiting",
            !self.providers.known,
            Skeleton::new("judge-skeleton").h(px(96.)),
            card,
        ))
    }
}

//! Features, Compaction: whether it is on, when it compacts, what it keeps.

use flottille_protocol::words::provider_title;
use gpui_design_system::{Chosen, ModelChoice, Select, SelectOption, Toast, toast};
use gpui_kit::{AppContext as _, Context, Entity, SharedString, WeakEntity};
use serde_json::{Value, json};

use super::SettingsPage;
use crate::actions::Command;
use crate::providers::Providers;
use crate::rules::RulesEditor;
use crate::sentences::{say, say_count};

/// The row of Features that is the compaction's, and its place among the declared ones: after
/// Review, before Connections.
pub const COMPACTION: &str = "compaction";

/// The compaction as the daemon says it (`compaction.show`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Compaction {
    /// The compactor's provider, model and effort (`None` is the provider's or the model's
    /// default); none when each CLI compacts on its own.
    pub compactor: Option<(String, Option<String>, Option<String>)>,
    /// Flottille picked it and the user has not seen the notice yet.
    pub picked: bool,
    /// The agents write their own handoff, not the compactor.
    pub by_agent: bool,
    pub automatic: bool,
    /// Percent of the model's context window.
    pub threshold: u64,
    /// A ceiling in tokens; none is no ceiling.
    pub maximum: Option<u64>,
    /// Tokens kept word for word.
    pub kept: u64,
    /// An agent at rest is compacted `margin` minutes before its prompt cache expires.
    pub before_expiry: bool,
    pub margin: u64,
    /// A message to an agent whose cache expired compacts it first.
    pub after_expiry: bool,
    /// Below this context, in tokens, neither of the two compacts.
    pub minimum: u64,
    /// Each provider's cache lifetime in seconds, in the daemon's order; none when unknown.
    pub lifetimes: Vec<(String, Option<u64>)>,
}

impl Default for Compaction {
    /// What the page shows until the daemon says it.
    fn default() -> Self {
        Self::of(&Value::Null)
    }
}

impl Compaction {
    /// How long the talk of each program is cheap to read again.
    pub(super) fn lifetimes_said(&self) -> String {
        let lifetimes = self
            .lifetimes
            .iter()
            .map(|(provider, seconds)| {
                let title = provider_title(provider);
                match seconds {
                    Some(seconds) if seconds % 3_600 == 0 => say_count!(
                        "settings.compaction.lifetime.hours",
                        seconds / 3_600,
                        title = title
                    ),
                    Some(seconds) => say_count!(
                        "settings.compaction.lifetime.minutes",
                        seconds / 60,
                        title = title
                    ),
                    None => say!("settings.compaction.lifetime.unknown", title = title),
                }
            })
            .collect::<Vec<_>>()
            .join(" · ");
        say!("settings.compaction.lifetimes", lifetimes = lifetimes)
    }

    /// Whether a conversation is summed up by Flottille, whoever writes the summary.
    pub fn is_on(&self) -> bool {
        self.compactor.is_some() || self.by_agent
    }

    pub fn of(value: &Value) -> Compaction {
        let compactor = &value["compactor"];
        let text = |key: &str| compactor[key].as_str().map(str::to_owned);
        Compaction {
            compactor: text("provider").map(|provider| (provider, text("model"), text("effort"))),
            picked: compactor["picked"] == true,
            by_agent: value["summary"] == "agent",
            automatic: value["automatic"] != false,
            threshold: value["threshold"].as_u64().unwrap_or(70),
            maximum: value["maximum"].as_u64(),
            kept: value["kept"].as_u64().unwrap_or(20_000),
            before_expiry: value["before_expiry"] == true,
            margin: value["margin"].as_u64().unwrap_or(5),
            after_expiry: value["after_expiry"] != false,
            minimum: value["minimum"].as_u64().unwrap_or(50_000),
            lifetimes: value["lifetimes"]
                .as_object()
                .map(|lifetimes| {
                    lifetimes
                        .iter()
                        .map(|(provider, seconds)| (provider.clone(), seconds.as_u64()))
                        .collect()
                })
                .unwrap_or_default(),
        }
    }
}

/// The thresholds the compaction's page offers, in percent; the daemon takes 10 to 95.
pub const THRESHOLDS: [u64; 5] = [50, 60, 70, 80, 90];
/// The maximum sizes it offers, in tokens, after No ceiling.
pub const MAXIMUMS: [u64; 4] = [100_000, 150_000, 200_000, 400_000];
/// A value of the compaction offered as a segment: its key, its words and the value.
pub(super) type Choice = (&'static str, &'static str, u64);
/// The margins before a cache's expiry it offers, in minutes; the daemon takes 1 to 30.
pub(super) fn margins() -> [Choice; 4] {
    [
        ("2", say!("settings.compaction.margins.min_2"), 2),
        ("5", say!("settings.compaction.margins.min_5"), 5),
        ("10", say!("settings.compaction.margins.min_10"), 10),
        ("15", say!("settings.compaction.margins.min_15"), 15),
    ]
}
/// The minimum sizes of the compaction around the cache's expiry it offers, in tokens.
pub const MINIMUMS: [Choice; 4] = [
    ("20000", "20,000", 20_000),
    ("50000", "50,000", 50_000),
    ("100000", "100,000", 100_000),
    ("200000", "200,000", 200_000),
];
/// The sizes kept word for word it offers, in tokens.
pub const KEPTS: [Choice; 4] = [
    ("5000", "5,000", 5_000),
    ("10000", "10,000", 10_000),
    ("20000", "20,000", 20_000),
    ("40000", "40,000", 40_000),
];

impl SettingsPage {
    pub fn compaction_guidance(&self) -> &Entity<RulesEditor> {
        &self.compaction_guidance
    }

    /// The compaction as the daemon last said it.
    pub fn compaction(&self) -> Option<&Compaction> {
        self.compaction.as_ref()
    }

    /// Asks the daemon to change the compaction's settings: the fields of `params` only.
    pub fn set_compaction(&mut self, params: Value, cx: &mut Context<Self>) {
        if self.compaction_pending || self.compaction.is_none() {
            return;
        }
        self.compaction_pending = true;
        self.shell.perform(Command::CompactionSet { params }, cx);
        cx.notify();
    }

    /// The daemon's answer to a read or a change: a change refused stays as it was, and a toast
    /// says why.
    pub fn compaction_answered(
        &mut self,
        shown: Result<Compaction, String>,
        written: bool,
        cx: &mut Context<Self>,
    ) {
        if written {
            self.compaction_pending = false;
        }
        match shown {
            Ok(shown) => {
                self.compaction = Some(shown);
            }
            Err(why) if written => toast(
                Toast::failure(say!("settings.compaction.not_changed")).detail(why),
                cx,
            ),
            Err(_) => {}
        }
        cx.notify();
    }

    /// Turns the summing up on, by the model Flottille picks, or off: each program is left to its own.
    pub(super) fn flip_compaction(&mut self, cx: &mut Context<Self>) {
        let params = match self.compaction.as_ref().is_some_and(Compaction::is_on) {
            true => json!({"compactor": "none", "summary": "compactor"}),
            false => json!({"compactor": "pick"}),
        };
        self.set_compaction(params, cx)
    }

    /// Who writes the summary: the agent itself or a model, `label` its visible name.
    pub(super) fn summary_choice(
        &self,
        label: &'static str,
        cx: &mut Context<Self>,
    ) -> ModelChoice {
        let shown = self.compaction.clone().unwrap_or_default();
        let off = self.compaction.is_none() || self.compaction_pending;
        let this = cx.entity().downgrade();
        let chosen = match (&shown.compactor, shown.by_agent) {
            (_, true) => Chosen::Choice("agent".into()),
            (Some((provider, model, _)), false) => {
                self.providers.chosen_running(provider, model.as_deref())
            }
            (None, false) => Chosen::First,
        };
        // Marked recommended: the model Flottille picks for the compactor.
        let smallest = Providers::smallest();
        self.dressed(ModelChoice::new("compaction-summary", label, chosen))
            .choice(
                "agent",
                say!("settings.compaction.own_agent"),
                say!("settings.compaction.own_agent_line"),
            )
            .models(self.providers.model_entries_giving(&smallest))
            .effort(
                shown
                    .compactor
                    .as_ref()
                    .and_then(|(_, _, effort)| effort.clone().map(Into::into)),
            )
            .picked(shown.picked)
            .disabled(off)
            .on_choose({
                let this = this.clone();
                let providers = self.providers.clone();
                move |chosen, effort, _, cx| {
                    let params = match chosen {
                        Chosen::Model(provider, model) => json!({
                            "summary": "compactor",
                            "compactor": {
                                "provider": provider,
                                "model": model.map(|m| m.to_string()).or_else(|| {
                                    providers.recommended(&provider, &smallest)
                                }),
                                "effort": effort,
                            },
                        }),
                        _ => json!({"summary": "agent"}),
                    };
                    this.update(cx, |this, cx| this.set_compaction(params, cx))
                        .ok();
                }
            })
    }

    /// A select of numbers, one of which is chosen, for a setting of the compaction: the value in
    /// force is offered too when a file edited by hand holds another.
    #[allow(clippy::type_complexity)]
    pub(super) fn compaction_select(
        off: bool,
        this: WeakEntity<Self>,
    ) -> impl Fn(
        &'static str,
        Vec<Option<u64>>,
        Option<u64>,
        fn(Option<u64>) -> String,
        &'static str,
    ) -> Select {
        move |id, values, now, label, key| {
            let mut values = values;
            if !values.contains(&now) {
                values.push(now);
                values.sort();
            }
            let at = values.iter().position(|v| *v == now).unwrap_or(0);
            let options = values.iter().map(|v| {
                SelectOption::new(
                    SharedString::from(v.map_or("none".to_owned(), |v| v.to_string())),
                    SharedString::from(label(*v)),
                )
            });
            let picked = values.clone();
            let this = this.clone();
            Select::new(id, options, at)
                .disabled(off)
                .on_choose(move |index, _, cx| {
                    let value = picked[index].map_or(json!("none"), |v| json!(v));
                    this.update(cx, |this, cx| this.set_compaction(json!({key: value}), cx))
                        .ok();
                })
        }
    }
}

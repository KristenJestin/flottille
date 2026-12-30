//! Features, Compaction: whether it is on, when it compacts, what it keeps.

use flottille_protocol::words::provider_title;
use gpui_design_system::{
    Chosen, Field, Fold, Icon, ModelChoice, Segmented, Select, SelectOption, Switch, Toast, enter,
    hoverable, icon, palette, presence, space, toast, turning,
};
use gpui_kit::{
    AnyElement, AnyView, AppContext as _, Context, Entity, InteractiveElement, IntoElement,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, TestSupportExt as _,
    Transformation, WeakEntity, Window, div, px, radians,
};
use serde_json::{Value, json};

use super::{Part, SettingsPage, grouped};
use crate::a11y::Told as _;
use crate::actions::Command;
use crate::commands::spaced;
use crate::providers::Providers;
use crate::rules::RulesEditor;

/// The row of Features that is the compaction's, and its place among the declared ones: after
/// Review, before Connections.
pub const COMPACTION: &str = "compaction";
pub(super) const COMPACTION_ORDER: u64 = 5;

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

impl Compaction {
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
type Choice = (&'static str, &'static str, u64);
/// The margins before a cache's expiry it offers, in minutes; the daemon takes 1 to 30.
pub const MARGINS: [Choice; 4] = [
    ("2", "2 min", 2),
    ("5", "5 min", 5),
    ("10", "10 min", 10),
    ("15", "15 min", 15),
];
/// The minimum sizes of the compaction around the cache's expiry it offers, in tokens.
pub const MINIMUMS: [Choice; 4] = [
    ("20000", "20,000", 20_000),
    ("50000", "50,000", 50_000),
    ("100000", "100,000", 100_000),
    ("200000", "200,000", 200_000),
];
/// The labels of the three segmented choices: their unit, which their words leave out.
const KEPT_LABEL: &str = "Recent messages kept as they are, in tokens";
const MARGIN_LABEL: &str = "How long before";
const MINIMUM_LABEL: &str = "Not below, in tokens";
/// The sizes kept word for word it offers, in tokens.
pub const KEPTS: [Choice; 4] = [
    ("5000", "5,000", 5_000),
    ("10000", "10,000", 10_000),
    ("20000", "20,000", 20_000),
    ("40000", "40,000", 40_000),
];

/// The compaction's row of Features.
pub(super) const COMPACTION_LINE: &str = "Long conversations summarised so agents keep going.";

/// Where and how the compaction acts (`**` around the words found elsewhere in the window).
pub(super) const COMPACTION_USAGE: &str = "Automatic past the threshold below, or **Compact** in a session's \
     ⋯ menu, or the **Compact** control in its composer, left of Send, once the cache expired.";

/// What the compaction's switch says under its label.
pub const COMPACTION_HINT: &str = "When an agent's context fills up, its conversation is \
     summarised and it goes on from the summary. Off, each program compacts on its own.";

/// What the page says of the summary's cost, under the model that writes it.
pub const COMPACTOR_COST: &str = "Each summary is a turn of this model, on your own quota.";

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
                if written {
                    toast(
                        Toast::success("Compaction saved")
                            .detail("It applies at the next end of a turn."),
                        cx,
                    );
                }
                self.compaction = Some(shown);
            }
            Err(why) if written => toast(
                Toast::failure("The compaction was not changed").detail(why),
                cx,
            ),
            Err(_) => {}
        }
        cx.notify();
    }

    /// The compaction's page of Features (`docs/extensions.md`, "Compaction"): its switch, its
    /// sentence and its usage line, and while it is on the summary's model, "Compact
    /// automatically" with the threshold under it, "More settings" folded, and what a summary
    /// keeps.
    pub(super) fn compaction_page(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        let shown = self.compaction.clone().unwrap_or(Compaction {
            compactor: None,
            picked: false,
            by_agent: false,
            automatic: true,
            threshold: 70,
            maximum: None,
            kept: 20_000,
            before_expiry: false,
            margin: 5,
            after_expiry: true,
            minimum: 50_000,
            lifetimes: Vec::new(),
        });
        let off = self.compaction.is_none() || self.compaction_pending;
        let this = cx.entity().downgrade();
        let some = shown.compactor.is_some() || shown.by_agent;
        let switch = Switch::new("compaction-switch", some, "Compact long conversations")
            .hint(COMPACTION_HINT)
            .disabled(off)
            .on_click(cx.listener(move |this, _, _, cx| {
                let on = this
                    .compaction
                    .as_ref()
                    .is_some_and(|c| c.compactor.is_some() || c.by_agent);
                let params = if on {
                    json!({"compactor": "none", "summary": "compactor"})
                } else {
                    json!({"compactor": "pick"})
                };
                this.set_compaction(params, cx)
            }));
        let chosen = match (&shown.compactor, shown.by_agent) {
            (_, true) => Chosen::Choice("agent".into()),
            (Some((provider, model, _)), false) => {
                self.providers.chosen_running(provider, model.as_deref())
            }
            (None, false) => Chosen::First,
        };
        // Marked recommended: the model Flottille picks for the compactor.
        let smallest = Providers::smallest();
        let summary = ModelChoice::new("compaction-summary", "Summary written by", chosen)
            .choice(
                "agent",
                "The session's own agent",
                "The agent summarises its own conversation, in its session.",
            )
            .models(self.providers.model_entries_giving(&smallest))
            .effort(
                shown
                    .compactor
                    .as_ref()
                    .and_then(|(_, _, effort)| effort.clone().map(Into::into)),
            )
            .picked(shown.picked)
            .cost(COMPACTOR_COST)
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
            });
        let automatic = Switch::new(
            "compaction-automatic",
            shown.automatic,
            "Compact automatically",
        )
        .hint("At the end of a turn, past the threshold. Off, only when you ask.")
        .disabled(off)
        .on_click(cx.listener(move |this, _, _, cx| {
            let on = this.compaction.as_ref().is_some_and(|c| c.automatic);
            this.set_compaction(json!({"automatic": !on}), cx)
        }));
        let select = Self::compaction_select(off, this);
        let threshold = select(
            "compaction-threshold",
            THRESHOLDS.iter().map(|v| Some(*v)).collect(),
            Some(shown.threshold),
            |v| format!("{} % of the context window", v.unwrap_or(0)),
            "threshold",
        );
        let more = self.more_settings(window, cx);
        let card = div()
            .id("compaction")
            .p(space::LG)
            .flex()
            .flex_col()
            .rounded(px(12.))
            .bg(p.card)
            .border_1()
            .border_color(p.line)
            .child(switch)
            .child(div().pt(space::SM).child(crate::extensions::usage_line(
                "compaction-usage",
                COMPACTION_USAGE,
                cx,
            )))
            .child(presence(
                "compaction-summary-block",
                some,
                div().pt(space::MD).child(summary),
            ))
            .child(presence(
                "compaction-settings-block",
                some,
                div()
                    .pt(space::MD)
                    .flex()
                    .flex_col()
                    .child(automatic)
                    .child(
                        presence(
                            "compaction-threshold-block",
                            shown.automatic,
                            Field::new(
                                "compaction-threshold-field",
                                "When the context reaches",
                                threshold,
                            ),
                        )
                        .space(space::MD),
                    )
                    .child(spaced(space::MD, more)),
            ))
            .test_support();
        div()
            .flex()
            .flex_col()
            .child(enter("compaction-page-enter", 0, card))
            .child(
                presence(
                    "compaction-guidance-block",
                    some,
                    self.compaction_guidance.clone(),
                )
                .space(space::XXL),
            )
            .into_any_element()
    }

    /// A select of numbers, one of which is chosen, for a setting of the compaction: the value in
    /// force is offered too when a file edited by hand holds another.
    #[allow(clippy::type_complexity)]
    fn compaction_select(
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

    /// A setting of the compaction among four values: a segmented choice (rule 13), its highlight
    /// sliding to the one clicked. A value a file edited by hand holds outside the four is offered
    /// in a select beside them, as the others are.
    #[allow(clippy::too_many_arguments)]
    fn compaction_choice(
        off: bool,
        this: WeakEntity<Self>,
        id: &'static str,
        label: &'static str,
        choices: &'static [Choice; 4],
        now: u64,
        said: fn(Option<u64>) -> String,
        key: &'static str,
    ) -> AnyElement {
        let Some(at) = choices.iter().position(|(_, _, value)| *value == now) else {
            let values = choices.iter().map(|(_, _, value)| Some(*value)).collect();
            return Self::compaction_select(off, this)(id, values, Some(now), said, key)
                .into_any_element();
        };
        Segmented::new(
            id,
            label,
            choices.iter().map(|(key, words, _)| (*key, *words)),
            at,
        )
        .disabled(off)
        .on_choose(move |index, _, cx| {
            let value = choices[index].2;
            this.update(cx, |this, cx| this.set_compaction(json!({key: value}), cx))
                .ok();
        })
        .into_any_element()
    }

    /// "More settings": a header with a turning chevron, and under it, folded, what is rarely
    /// set.
    fn more_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let page = cx.entity();
        let fold = match self.more.clone() {
            Some(fold) => fold,
            None => {
                let content: AnyView = self.part_view(Part::CompactionMore, cx).into();
                let fold = cx.new(|_| Fold::new("compaction-more-fold", content, false));
                self.more = Some(fold.clone());
                fold
            }
        };
        let open = fold.read(cx).is_open();
        let turned = turning("compaction-more-chevron", open, window, cx);
        let header = hoverable(
            div()
                .id("compaction-more")
                .aria_label("More settings")
                .flex()
                .items_center()
                .gap(space::XS)
                .cursor_pointer()
                .text_size(px(12.5))
                .child(icon(Icon::Chevron).size(px(12.)).with_transformation(
                    Transformation::rotate(radians(-std::f32::consts::FRAC_PI_2 * turned)),
                ))
                .child("More settings")
                .presses({
                    let fold = fold.clone();
                    move |_, _, cx| {
                        fold.update(cx, |fold, cx| fold.toggle(cx));
                        page.update(cx, |_, cx| cx.notify());
                    }
                }),
            move |d, t| d.text_color(gpui_design_system::color::mix(p.faint, p.text, t)),
        );
        div()
            .flex()
            .flex_col()
            .gap(space::SM)
            .child(header)
            .child(fold)
            .into_any_element()
    }

    /// What "More settings" holds: the maximum size, the messages kept as they are, the two
    /// settings around the cache's expiry and the cache lifetime of each provider.
    pub(super) fn compaction_more(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let shown = self.compaction.clone().unwrap_or(Compaction {
            compactor: None,
            picked: false,
            by_agent: false,
            automatic: true,
            threshold: 70,
            maximum: None,
            kept: 20_000,
            before_expiry: false,
            margin: 5,
            after_expiry: true,
            minimum: 50_000,
            lifetimes: Vec::new(),
        });
        let off = self.compaction.is_none() || self.compaction_pending;
        let select = Self::compaction_select(off, cx.entity().downgrade());
        let mut maximums: Vec<Option<u64>> = vec![None];
        maximums.extend(MAXIMUMS.iter().map(|v| Some(*v)));
        let maximum = select(
            "compaction-maximum",
            maximums,
            shown.maximum,
            |v| match v {
                None => "No ceiling".to_owned(),
                Some(v) => format!("{} tokens", grouped(v as usize)),
            },
            "maximum",
        );
        let this = cx.entity().downgrade();
        let tokens = |v: Option<u64>| format!("{} tokens", grouped(v.unwrap_or(0) as usize));
        let kept = Self::compaction_choice(
            off,
            this.clone(),
            "compaction-kept",
            KEPT_LABEL,
            &KEPTS,
            shown.kept,
            tokens,
            "kept",
        );
        let before_expiry = Switch::new(
            "compaction-before-expiry",
            shown.before_expiry,
            "Compact an idle agent before its cache expires",
        )
        .disabled(off)
        .on_click(cx.listener(move |this, _, _, cx| {
            let on = this.compaction.as_ref().is_some_and(|c| c.before_expiry);
            this.set_compaction(json!({"before_expiry": !on}), cx)
        }));
        let margin = Self::compaction_choice(
            off,
            this.clone(),
            "compaction-margin",
            MARGIN_LABEL,
            &MARGINS,
            shown.margin,
            |v| format!("{} minutes before", v.unwrap_or(0)),
            "margin",
        );
        let after_expiry = Switch::new(
            "compaction-after-expiry",
            shown.after_expiry,
            "Compact when a session comes back after its cache expired",
        )
        .disabled(off)
        .on_click(cx.listener(move |this, _, _, cx| {
            let on = this.compaction.as_ref().is_some_and(|c| c.after_expiry);
            this.set_compaction(json!({"after_expiry": !on}), cx)
        }));
        let minimum = Self::compaction_choice(
            off,
            this,
            "compaction-minimum",
            MINIMUM_LABEL,
            &MINIMUMS,
            shown.minimum,
            tokens,
            "minimum",
        );
        let lifetimes = shown
            .lifetimes
            .iter()
            .map(|(provider, seconds)| {
                let title = provider_title(provider);
                match seconds {
                    Some(seconds) if seconds % 3_600 == 0 => {
                        format!("{title}: {} hour", seconds / 3_600).replace(" 1 hour", " an hour")
                    }
                    Some(seconds) => format!("{title}: {} minutes", seconds / 60),
                    None => format!("{title}: unknown, neither compacts"),
                }
            })
            .collect::<Vec<_>>()
            .join(" · ");
        div()
            .flex()
            .flex_col()
            .pl(space::LG)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(space::MD)
                    .child(Field::new("compaction-maximum-field", "Or above", maximum))
                    .child(Field::new("compaction-kept-field", KEPT_LABEL, kept))
                    .child(before_expiry),
            )
            .child(
                presence(
                    "compaction-margin-block",
                    shown.before_expiry,
                    Field::new("compaction-margin-field", MARGIN_LABEL, margin),
                )
                .space(space::MD),
            )
            .child(
                div()
                    .mt(space::MD)
                    .flex()
                    .flex_col()
                    .gap(space::MD)
                    .child(after_expiry)
                    .child(Field::new(
                        "compaction-minimum-field",
                        MINIMUM_LABEL,
                        minimum,
                    ))
                    .child(
                        div()
                            .id("compaction-lifetimes")
                            .text_size(px(12.))
                            .text_color(p.faint)
                            .reads(SharedString::from(format!(
                                "Prompt cache lifetimes. {lifetimes}"
                            )))
                            .child(format!("Prompt cache lifetimes. {lifetimes}"))
                            .test_support(),
                    ),
            )
            .into_any_element()
    }
}

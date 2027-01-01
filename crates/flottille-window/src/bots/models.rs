//! The models a bot may use (`docs/bots.md`, "The models it may use"), as its settings and New bot
//! hold them: a row for each, its model, its effort and what it is for, the usual one first; and,
//! for its helpers, whether they follow its sessions'. While the user chose none, the one row is left
//! alone, on what its provider recommends.

use gpui_design_system::{
    Button, ChoiceRow, Chosen, Field, Icon, Item, Listing, ModelChoice, changing, palette,
    presence, space,
};
use gpui_kit::base::input::{Input, InputState};
use gpui_kit::{
    AnyElement, App, Context, ElementId, Entity, InteractiveElement, IntoElement, ParentElement,
    SharedString, Styled, TestSupportExt as _, Window, div,
};
use serde_json::{Value, json};

use super::form::{ModelOffer, ModelPick};
use crate::a11y::Told as _;
use crate::commands::{boxed, line_field};
use crate::design::Scale as _;
use crate::providers::Providers;
use crate::sentences::say;

/// A model of the list.
#[derive(Clone)]
struct Row {
    /// Its own while the dialog is open, whatever its place.
    key: u64,
    /// No model while the list is left alone: the one its provider recommends.
    pick: ModelPick,
    /// What it is for.
    words: Entity<InputState>,
}

/// The models of what a bot launches, for its sessions or for its helpers.
pub(super) struct ModelList {
    /// The id its first row's choice has; the others' end with their key.
    id: &'static str,
    session: bool,
    rows: Vec<Row>,
    drawn: Listing<Row>,
    made: u64,
    /// Its machine keeps a list; one of before keeps the usual model alone.
    keeps: bool,
    /// The helpers follow the list of the sessions.
    as_sessions: bool,
}

/// What its provider says a model is for.
fn said_of(providers: &Providers, pick: &ModelPick) -> String {
    let provider = pick
        .provider
        .as_deref()
        .and_then(|name| providers.get(name));
    let model = provider.and_then(|provider| provider.model(pick.model.as_deref()?));
    model
        .and_then(|model| model.description.clone())
        .unwrap_or_default()
}

impl ModelList {
    pub(super) fn new(id: &'static str, session: bool) -> Self {
        Self {
            id,
            session,
            rows: Vec::new(),
            drawn: Listing::default().at_rest(),
            made: 0,
            keeps: true,
            as_sessions: false,
        }
    }

    fn row(&mut self, pick: ModelPick, words: &str, window: &mut Window, cx: &mut App) -> Row {
        let field = line_field(say!("bots.models.example"), window, cx);
        field.update(cx, |field, cx| {
            field.set_value(words.to_owned(), window, cx)
        });
        let key = self.made;
        self.made += 1;
        Row {
            key,
            pick,
            words: field,
        }
    }

    /// Opens on `lines`, as the bot's machine says them, or on `alone` when there are none.
    pub(super) fn open(
        &mut self,
        lines: Option<&[Value]>,
        as_sessions: bool,
        alone: ModelPick,
        own: Option<&str>,
        window: &mut Window,
        cx: &mut App,
    ) {
        *self = Self {
            keeps: lines.is_some(),
            as_sessions,
            ..Self::new(self.id, self.session)
        };
        let text = |value: &Value| value.as_str().map(str::to_owned);
        for line in lines.unwrap_or_default() {
            let pick = ModelPick {
                provider: text(&line["provider"]).or_else(|| own.map(str::to_owned)),
                model: text(&line["model"]),
                effort: text(&line["effort"]),
            };
            let words = line["for"].as_str().unwrap_or_default();
            let row = self.row(pick, words, window, cx);
            self.rows.push(row);
        }
        if self.rows.is_empty() {
            let row = self.row(alone, "", window, cx);
            self.rows.push(row);
        }
    }

    /// The words typed for each row, which change with no word to the view that holds the list.
    pub(super) fn words(&self) -> Vec<Entity<InputState>> {
        self.rows.iter().map(|row| row.words.clone()).collect()
    }

    /// Nothing is chosen: any model.
    fn left_alone(&self) -> bool {
        self.rows.iter().all(|row| row.pick.model.is_none())
    }

    /// Puts what is chosen in `models`, by `kind` (`sessions`, `helpers`): the list, and its usual
    /// model where a machine of before reads it.
    pub(super) fn put(&self, models: &mut Value, kind: &str, cx: &App) {
        // Followed, the sessions' list is named by nothing of the helpers' own.
        let rows = match self.as_sessions {
            true => &self.rows[..0],
            false => &self.rows[..],
        };
        let first = rows.first().map(|row| row.pick.clone());
        let first = first.unwrap_or_default();
        models[kind] = json!(first.model);
        models[format!("{kind}_effort")] = json!(first.effort);
        models[format!("{kind}_provider")] = json!(first.provider);
        if !self.keeps {
            return;
        }
        let rows = rows.iter().filter(|row| row.pick.model.is_some());
        let line = |row: &Row| {
            json!({"provider": row.pick.provider, "model": row.pick.model,
                "effort": row.pick.effort, "for": row.words.read(cx).value().trim()})
        };
        models[format!("{kind}_models")] = rows.map(line).collect();
        if !self.session {
            models["helpers_as_sessions"] = self.as_sessions.into();
        }
    }

    /// The model `pick` for the row `key`; the words follow it while they are its provider's.
    fn choose(
        &mut self,
        key: u64,
        pick: ModelPick,
        providers: &Providers,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(row) = self.rows.iter_mut().find(|row| row.key == key) else {
            return;
        };
        let theirs = said_of(providers, &row.pick);
        if row.words.read(cx).value().trim() == theirs.trim() {
            let words = said_of(providers, &pick);
            row.words
                .update(cx, |field, cx| field.set_value(words, window, cx));
        }
        row.pick = pick;
    }

    /// Names the model of a list left alone: the one that is recommended.
    fn named(&mut self, own: &str, providers: &Providers, window: &mut Window, cx: &mut App) {
        let Some(row) = self.rows.first().filter(|_| self.left_alone()) else {
            return;
        };
        let (key, effort) = (row.key, row.pick.effort.clone());
        let provider = row.pick.provider.clone().unwrap_or_else(|| own.to_owned());
        let model = providers.get(&provider).and_then(|of| of.default_model());
        if let Some(model) = model {
            let pick = ModelPick {
                provider: Some(provider),
                model: Some(model.id.clone()),
                effort,
            };
            self.choose(key, pick, providers, window, cx);
        }
    }

    /// The first model offered that the list has not, one of the bot's provider before the others.
    fn next(&self, own: &str, providers: &Providers) -> Option<ModelPick> {
        let recommended = providers.get(own).and_then(|of| of.default_model());
        let has = |provider: &str, model: &str| {
            let alone = self.left_alone() && provider == own;
            alone && recommended.is_some_and(|of| of.id == model)
                || self.rows.iter().any(|row| {
                    row.pick.provider.as_deref() == Some(provider)
                        && row.pick.model.as_deref() == Some(model)
                })
        };
        let its = providers.offered().filter(|provider| provider.name == own);
        let others = providers.offered().filter(|provider| provider.name != own);
        its.chain(others).find_map(|provider| {
            let models = provider.models.iter().flatten();
            let mut free = models.filter(|model| {
                model.id != crate::composer::DEFAULT && !has(&provider.name, &model.id)
            });
            free.next().map(|model| ModelPick {
                provider: Some(provider.name.clone()),
                model: Some(model.id.clone()),
                effort: None,
            })
        })
    }

    /// The models the other rows than `key` have, each by the id its provider lists it under.
    fn taken(&self, key: u64, own: &str, providers: &Providers) -> Vec<(String, String)> {
        let has = |row: &Row| {
            let provider = row.pick.provider.as_deref().unwrap_or(own);
            let model = providers.get(provider)?.model(row.pick.model.as_deref()?)?;
            Some((provider.to_owned(), model.id.clone()))
        };
        let its = self.rows.iter().find(|row| row.key == key).and_then(has);
        let others = self.rows.iter().filter(|row| row.key != key);
        // One it has too, at another effort, stays its own to change.
        others
            .filter_map(has)
            .filter(|model| Some(model) != its.as_ref())
            .collect()
    }

    fn add(&mut self, own: &str, providers: &Providers, window: &mut Window, cx: &mut App) {
        self.named(own, providers, window, cx);
        let Some(pick) = self.next(own, providers).filter(|_| !self.left_alone()) else {
            return;
        };
        let words = said_of(providers, &pick);
        let row = self.row(pick, &words, window, cx);
        self.rows.push(row);
    }

    fn move_first(&mut self, key: u64) {
        if let Some(at) = self.rows.iter().position(|row| row.key == key) {
            self.rows[..=at].rotate_right(1);
        }
    }

    /// Takes the row `key` away; with the last, the list is left alone.
    fn remove(&mut self, key: u64, window: &mut Window, cx: &mut App) {
        match self.rows.as_slice() {
            [only] if only.key == key => self.leave_alone(window, cx),
            _ => self.rows.retain(|row| row.key != key),
        }
    }

    /// Nothing is chosen any more: one row, on what is recommended.
    fn leave_alone(&mut self, window: &mut Window, cx: &mut App) {
        self.rows.truncate(1);
        if let Some(row) = self.rows.first_mut() {
            row.pick = ModelPick::default();
            row.words
                .update(cx, |field, cx| field.set_value("", window, cx));
        }
    }

    /// The rule of the list, as the user reads it.
    fn rule(&self) -> &'static str {
        match self.rows.len() {
            _ if self.left_alone() => say!("bots.models.any"),
            1 => say!("bots.models.one"),
            _ => say!("bots.models.several"),
        }
    }

    /// The field of the list `get` of `V`, its rows and what adds one.
    pub(super) fn field<V: 'static>(
        &mut self,
        offer: ModelOffer,
        get: fn(&mut V) -> &mut ModelList,
        cx: &mut Context<V>,
    ) -> AnyElement {
        let (now, reduce) = (cx.background_executor().now(), cx.reduce_motion());
        let rows = self.rows.iter();
        self.drawn.sync(
            rows.map(|row| (row.key.to_string(), row.clone())),
            now,
            reduce,
        );
        let own = offer.own.clone().unwrap_or_default();
        let drawn: Vec<(Row, _)> = self
            .drawn
            .rows()
            .map(|row| (row.value.clone(), row.placement))
            .collect();
        let mut list = div().flex().flex_col().min_w_0();
        for (row, placement) in drawn {
            let at = self.rows.iter().position(|other| other.key == row.key);
            let id = match row.key {
                0 => self.id.to_owned(),
                key => format!("{}-{key}", self.id),
            };
            let content = self.drawn_row(&id, at, &row, &offer, &own, get, cx);
            let item = ElementId::Name(format!("{id}-item").into());
            list = list.child(Item::new(item, placement, content));
        }
        if self.keeps {
            list = list.child(self.under(&offer, own, get, cx));
        }
        if self.session || !self.keeps {
            return list.into_any_element();
        }
        // Three states, each kept as such: its sessions' list whatever it becomes, one of its own, or
        // any.
        let state = match (self.as_sessions, self.left_alone()) {
            (true, _) => 0,
            (false, false) => 1,
            (false, true) => 2,
        };
        let titles = [
            ("as-sessions", say!("bots.models.helpers.as_sessions")),
            ("own", say!("bots.models.helpers.own")),
            ("any", say!("bots.models.helpers.any")),
        ];
        let own = offer.own.unwrap_or_default();
        let choices = titles.into_iter().enumerate().map(|(at, (key, title))| {
            let (this, own) = (cx.entity().downgrade(), own.clone());
            let providers = offer.providers.clone();
            ChoiceRow::new(SharedString::from(format!("{}s-{key}", self.id)), title)
                .chosen(at == state)
                .on_click(move |window, cx| {
                    this.update(cx, |this, cx| {
                        let list = get(this);
                        list.as_sessions = at == 0;
                        match at {
                            1 => list.named(&own, &providers, window, cx),
                            2 if !list.left_alone() => list.leave_alone(window, cx),
                            _ => {}
                        }
                        cx.notify();
                    })
                    .ok();
                })
        });
        div()
            .flex()
            .flex_col()
            .min_w_0()
            .child(Field::new(
                SharedString::from(format!("{}s-field", self.id)),
                say!("bots.models.helpers.title"),
                div()
                    .id(SharedString::from(format!("{}s", self.id)))
                    .reads(say!("bots.models.helpers.title"))
                    .flex()
                    .flex_col()
                    .gap(space::XS)
                    .children(choices)
                    .test_support(),
            ))
            .child(
                presence(
                    SharedString::from(format!("{}s-list", self.id)),
                    !self.as_sessions,
                    list,
                )
                .space(space::MD),
            )
            .into_any_element()
    }

    /// A row: its model and its effort, then, once one is chosen, what it is for, what makes it the
    /// usual one and what takes it away. `at` is its place, none while it folds away.
    #[allow(clippy::too_many_arguments)]
    fn drawn_row<V: 'static>(
        &self,
        id: &str,
        at: Option<usize>,
        row: &Row,
        offer: &ModelOffer,
        own: &str,
        get: fn(&mut V) -> &mut ModelList,
        cx: &mut Context<V>,
    ) -> AnyElement {
        let provider = row.pick.provider.as_deref().unwrap_or(own);
        let chosen = match provider {
            // None is known yet.
            "" => Chosen::First,
            provider => offer.providers.chosen(provider, row.pick.model.as_deref()),
        };
        let label = match (at, self.session) {
            (Some(1..), true) => say!("bots.models.another_of_sessions"),
            (Some(1..), false) => say!("bots.models.another_of_helpers"),
            (_, true) => say!("bots.models.of_sessions"),
            (_, false) => say!("bots.models.of_helpers"),
        };
        let (this, key) = (cx.entity().downgrade(), row.key);
        let taken = self.taken(key, own, offer.providers);
        let (providers, own) = (offer.providers.clone(), own.to_owned());
        let (alone, before) = (self.left_alone(), offer.only.is_some());
        let see = offer.see.clone();
        let offered = crate::model_choice::offered(offer.providers, offer.only.as_deref());
        let choice = ModelChoice::new(id.to_owned(), label, chosen);
        let choice =
            crate::model_choice::dressed(choice, offered, move |window, cx| see(window, cx))
                .models(offer.providers.list_entries(offer.only.as_deref(), &taken))
                .effort(row.pick.effort.clone().map(Into::into))
                .on_choose(move |chosen, effort, window, cx| {
                    // The provider, the model and its effort, kept and sent together.
                    let Chosen::Model(provider, model) = chosen else {
                        return;
                    };
                    let recommended = || {
                        let model = providers.get(&provider)?.default_model()?;
                        Some(model.id.clone())
                    };
                    // A list left alone stays so on the model recommended; a row of a list names it.
                    let model = match model {
                        Some(model) => Some(model.to_string()),
                        None if alone => None,
                        None => match recommended() {
                            Some(model) => Some(model),
                            None => return,
                        },
                    };
                    let follows = model.is_none() && provider == own;
                    let pick = ModelPick {
                        provider: (!follows && !before).then(|| provider.to_string()),
                        model,
                        effort: effort.map(|effort| effort.to_string()),
                    };
                    this.update(cx, |this, cx| {
                        get(this).choose(key, pick, &providers, window, cx);
                        cx.notify();
                    })
                    .ok();
                });
        let (first, remove) = (cx.entity().downgrade(), cx.entity().downgrade());
        let buttons = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(space::XS)
            .child(
                Button::icon(
                    SharedString::from(format!("{id}-first")),
                    Icon::ChevronUp,
                    say!("bots.models.first"),
                )
                .disabled(at.is_none_or(|at| at == 0))
                .on_click(move |_, _, cx| {
                    first
                        .update(cx, |this, cx| {
                            get(this).move_first(key);
                            cx.notify();
                        })
                        .ok();
                }),
            )
            .child(
                Button::icon(
                    SharedString::from(format!("{id}-remove")),
                    Icon::Close,
                    say!("bots.models.remove"),
                )
                .on_click(move |_, window, cx| {
                    remove
                        .update(cx, |this, cx| {
                            get(this).remove(key, window, cx);
                            cx.notify();
                        })
                        .ok();
                }),
            );
        let words = boxed(
            SharedString::from(format!("{id}-for")),
            Input::new(&row.words),
            cx,
        );
        let line = div()
            .flex()
            .items_center()
            .gap(space::SM)
            .min_w_0()
            .child(div().flex_1().min_w_0().child(words))
            .child(buttons);
        let what_for = Field::new(
            SharedString::from(format!("{id}-for-field")),
            say!("bots.models.what_for"),
            line,
        );
        div()
            .flex()
            .flex_col()
            .min_w_0()
            .pb(space::MD)
            .child(choice)
            .child(
                presence(
                    SharedString::from(format!("{id}-for-shown")),
                    self.keeps && row.pick.model.is_some(),
                    what_for,
                )
                .space(space::SM),
            )
            .into_any_element()
    }

    /// Under the rows: the rule they make, and what adds one.
    fn under<V: 'static>(
        &self,
        offer: &ModelOffer,
        own: String,
        get: fn(&mut V) -> &mut ModelList,
        cx: &mut Context<V>,
    ) -> AnyElement {
        let ink = palette(cx).mute;
        let id = SharedString::from(format!("{}-rule", self.id));
        let rule = changing(
            SharedString::from(format!("{}-rule-text", self.id)),
            SharedString::from(self.rule()),
            move |said| {
                div()
                    .id(id)
                    .reads(said.clone())
                    .text_detail()
                    .text_color(ink)
                    .child(said)
                    .test_support()
                    .into_any_element()
            },
        );
        let this = cx.entity().downgrade();
        let providers = offer.providers.clone();
        let add = Button::secondary(
            SharedString::from(format!("{}-add", self.id)),
            say!("bots.models.add"),
        )
        .disabled(self.next(&own, offer.providers).is_none())
        .on_click(move |_, window, cx| {
            this.update(cx, |this, cx| {
                get(this).add(&own, &providers, window, cx);
                cx.notify();
            })
            .ok();
        });
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap(space::SM)
            .child(rule)
            .child(add)
            .into_any_element()
    }
}

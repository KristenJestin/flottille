//! The models a bot may use (`docs/bots.md`, "The models it may use"), as its form holds them: a line
//! for each in a card, its model, its effort and what it is for, the usual one first; and, for its
//! helpers, whether they follow its sessions'. With none, any model: "Choose them" fills the list with
//! what its machine proposes.
//!
//! What moves: a line that comes, goes or goes first (the `Listing`), the card that gives way to the
//! other, the word "Usual" and what makes a line the usual one (`HOVER`), the rule as it changes, and
//! the line that says where the list comes from.

use std::collections::BTreeSet;

use flottille_protocol::words::FOR_SMALL;
use gpui_design_system::motion::HOVER;
use gpui_design_system::{
    Button, Chosen, Icon, Item, Listing, ModelChoice, Segmented, changing, fade, hoverable,
    palette, presence, presence_of, space,
};
use gpui_kit::base::input::{Input, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, Entity, InteractiveElement, IntoElement, ParentElement,
    Role, SharedString, StatefulInteractiveElement as _, Styled, TestSupportExt as _, Window, div,
};
use serde_json::{Value, json};

use super::form::{ModelOffer, ModelPick, Proposes};
use crate::a11y::Told as _;
use crate::commands::line_field;
use crate::design::{self, Scale as _, radius, step};
use crate::providers::Providers;
use crate::sentences::say;

/// A model of the list.
#[derive(Clone)]
struct Row {
    /// Its own while the form is kept, whatever its place.
    key: u64,
    pick: ModelPick,
    /// What it is for.
    words: Entity<InputState>,
}

/// What its machine proposed, while nothing of it was changed.
struct Proposed {
    lines: Value,
    /// The programs it comes from, by their titles.
    from: Vec<String>,
}

/// The models of what a bot launches, for its sessions or for its helpers.
pub(super) struct ModelList {
    /// The id its first row's choice has; the others' end with their key.
    id: String,
    session: bool,
    rows: Vec<Row>,
    drawn: Listing<Row>,
    made: u64,
    /// Its machine keeps a list; one of before keeps the usual model alone.
    keeps: bool,
    /// The helpers follow the list of the sessions.
    as_sessions: bool,
    proposed: Option<Proposed>,
    /// Why its machine proposed nothing.
    none: Option<SharedString>,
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

/// Why the provider of `pick` cannot run it any more, once its machine said its providers.
fn lost(providers: &Providers, pick: &ModelPick, own: &str) -> Option<SharedString> {
    let provider = providers.get(pick.provider.as_deref().unwrap_or(own))?;
    (providers.known && !provider.checking)
        .then(|| crate::model_choice::why_not(provider))
        .flatten()
        .map(Into::into)
}

impl ModelList {
    pub(super) fn new(form: &str, session: bool) -> Self {
        let of = if session { "sessions" } else { "helpers" };
        Self {
            id: format!("{form}-{of}-model"),
            session,
            rows: Vec::new(),
            drawn: Listing::default().at_rest(),
            made: 0,
            keeps: true,
            as_sessions: !session,
            proposed: None,
            none: None,
        }
    }

    /// Forgets what is chosen.
    pub(super) fn clear(&mut self) {
        self.rows.clear();
        self.as_sessions = !self.session;
        (self.proposed, self.none) = (None, None);
    }

    fn row(&mut self, pick: ModelPick, words: &str, window: &mut Window, cx: &mut App) {
        let field = line_field(say!("bots.models.what_for"), window, cx);
        field.update(cx, |field, cx| {
            field.set_value(words.to_owned(), window, cx)
        });
        let key = self.made;
        self.made += 1;
        self.rows.push(Row {
            key,
            pick,
            words: field,
        });
    }

    /// Fills it with `lines`, as a machine says them.
    fn fill(&mut self, lines: &[Value], own: Option<&str>, window: &mut Window, cx: &mut App) {
        let text = |value: &Value| value.as_str().map(str::to_owned);
        for line in lines {
            let pick = ModelPick {
                provider: text(&line["provider"]).or_else(|| own.map(str::to_owned)),
                model: text(&line["model"]),
                effort: text(&line["effort"]),
            };
            let words = line["for"].as_str().unwrap_or_default();
            self.row(pick, words, window, cx);
        }
    }

    /// Opens on `lines`, as the bot's machine says them; one of before says none, and keeps `alone`.
    pub(super) fn open(
        &mut self,
        lines: Option<&[Value]>,
        as_sessions: bool,
        alone: ModelPick,
        own: Option<&str>,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.clear();
        (self.drawn, self.made) = (Listing::default().at_rest(), 0);
        self.keeps = lines.is_some();
        self.as_sessions = as_sessions;
        match lines {
            Some(lines) => self.fill(lines, own, window, cx),
            None => self.row(alone, "", window, cx),
        }
    }

    /// The words typed for each row, which change with no word to the view that holds the list.
    pub(super) fn words(&self) -> Vec<Entity<InputState>> {
        self.rows.iter().map(|row| row.words.clone()).collect()
    }

    fn lines(&self, cx: &App) -> Value {
        let line = |row: &Row| {
            json!({"provider": row.pick.provider, "model": row.pick.model,
                "effort": row.pick.effort, "for": row.words.read(cx).value().trim()})
        };
        self.rows.iter().map(line).collect()
    }

    /// Puts what is chosen in `models`, by `kind` (`sessions`, `helpers`): the list, and its usual
    /// model where a machine of before reads it.
    pub(super) fn put(&self, models: &mut Value, cx: &App) {
        let kind = if self.session { "sessions" } else { "helpers" };
        // Followed, the sessions' list is named by nothing of the helpers' own.
        let first = self.rows.first().filter(|_| !self.as_sessions);
        let first = first.map(|row| row.pick.clone()).unwrap_or_default();
        models[kind] = json!(first.model);
        models[format!("{kind}_effort")] = json!(first.effort);
        models[format!("{kind}_provider")] = json!(first.provider);
        if !self.keeps {
            return;
        }
        models[format!("{kind}_models")] = match self.as_sessions {
            true => json!([]),
            false => self.lines(cx),
        };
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

    /// The first model offered that the list has not, one of the bot's provider before the others, its
    /// recommended one first.
    fn next(&self, own: &str, providers: &Providers) -> Option<ModelPick> {
        let has = |provider: &str, model: &str| {
            self.rows.iter().any(|row| {
                row.pick.provider.as_deref().unwrap_or(own) == provider
                    && row.pick.model.as_deref() == Some(model)
            })
        };
        let its = providers.offered().filter(|provider| provider.name == own);
        let others = providers.offered().filter(|provider| provider.name != own);
        its.chain(others).find_map(|provider| {
            let best = provider.default_model().into_iter();
            let mut models = best
                .chain(provider.models.iter().flatten())
                .filter(|model| model.id != crate::composer::DEFAULT);
            let free = models.find(|model| !has(&provider.name, &model.id))?;
            Some(ModelPick {
                provider: Some(provider.name.clone()),
                model: Some(free.id.clone()),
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
        if let Some(pick) = self.next(own, providers) {
            let words = said_of(providers, &pick);
            self.row(pick, &words, window, cx);
        }
    }

    fn move_first(&mut self, key: u64) {
        if let Some(at) = self.rows.iter().position(|row| row.key == key) {
            self.rows[..=at].rotate_right(1);
        }
    }

    /// Whether what its machine proposes still has its place: nothing was chosen meanwhile.
    pub(super) fn waits(&self) -> bool {
        self.keeps && !self.as_sessions && self.rows.is_empty()
    }

    /// Takes what its machine answered to "Choose them" (`bot.suggest_models`): its lines, and the small
    /// one alone for the helpers. When it gives none, why, and the first model it offers, if any, so
    /// that one may choose by hand.
    pub(super) fn propose(
        &mut self,
        answer: Result<&Value, String>,
        own: &str,
        providers: &Providers,
        window: &mut Window,
        cx: &mut App,
    ) {
        if !self.waits() {
            return;
        }
        let lines = answer
            .as_ref()
            .ok()
            .and_then(|said| said["models"].as_array());
        let mut lines = lines.cloned().unwrap_or_default();
        if !self.session
            && let Some(first) = lines.first().cloned()
        {
            let small = lines.iter().find(|line| line["for"] == FOR_SMALL);
            let mut line = small.cloned().unwrap_or(first);
            // What it is for among its sessions' is not what it is for here.
            line["for"] = Value::Null;
            lines = vec![line];
        }
        if lines.is_empty() {
            let without = answer.as_ref().ok().and_then(|said| said["without"].get(0));
            self.none = Some(none_said(without, providers));
            self.add(own, providers, window, cx);
            return;
        }
        self.none = None;
        self.fill(&lines, Some(own), window, cx);
        for row in &self.rows {
            if row.words.read(cx).value().is_empty() {
                let words = said_of(providers, &row.pick);
                row.words
                    .update(cx, |field, cx| field.set_value(words, window, cx));
            }
        }
        let names: BTreeSet<&str> = lines
            .iter()
            .filter_map(|l| l["provider"].as_str())
            .collect();
        let mut from: Vec<String> = names
            .into_iter()
            .map(|name| providers.get(name).map_or(name, |of| &of.title).to_owned())
            .collect();
        // The one of the usual model first.
        let usual = lines[0]["provider"]
            .as_str()
            .and_then(|of| providers.get(of));
        from.sort_by_key(|title| Some(title) != usual.map(|of| &of.title));
        self.proposed = Some(Proposed {
            lines: self.lines(cx),
            from,
        });
    }

    /// Where the list comes from, until the first change of it.
    fn proposed_said(&mut self, cx: &App) -> Option<SharedString> {
        let lines = self.lines(cx);
        self.proposed.take_if(|proposed| proposed.lines != lines);
        let said = match self.proposed.as_ref()?.from.as_slice() {
            [one] => say!("bots.models.proposed.one", program = one),
            [one, other, ..] => say!("bots.models.proposed.two", one = one, other = other),
            [] => return None,
        };
        Some(said.into())
    }

    /// The rule of the list, as the user reads it.
    fn rule(&self) -> &'static str {
        match self.rows.len() {
            _ if !self.session => say!("bots.models.helpers.rule"),
            0 => say!("bots.models.none"),
            1 => say!("bots.models.one"),
            _ => say!("bots.models.several"),
        }
    }

    fn part(&self, name: &str) -> SharedString {
        format!("{}-{name}", self.id).into()
    }

    /// The list `get` of `V`: what it is of and its rule, and its card.
    pub(super) fn field<V: Proposes>(
        &mut self,
        offer: &ModelOffer,
        get: fn(&mut V) -> &mut ModelList,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> AnyElement {
        let ink = palette(cx).mute;
        let title = match self.session {
            true => say!("bots.models.of_sessions"),
            false => say!("bots.models.of_helpers"),
        };
        let rule = self.part("rule");
        let words = div()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .id(self.part("title"))
                    .reads(title)
                    .text_interface()
                    .child(title)
                    .test_support(),
            )
            .child(changing(
                self.part("rule-text"),
                SharedString::from(self.rule()),
                move |said| {
                    div()
                        .id(rule)
                        .reads(said.clone())
                        .text_detail()
                        .text_color(ink)
                        .child(said)
                        .test_support()
                        .into_any_element()
                },
            ));
        let this = cx.entity().downgrade();
        // The helpers': the list of the sessions, whatever it becomes, or one of their own.
        let whose = (!self.session && self.keeps).then(|| {
            Segmented::new(
                SharedString::from(format!("{}s", self.id)),
                title,
                [
                    ("as-sessions", say!("bots.models.helpers.as_sessions")),
                    ("own", say!("bots.models.helpers.own")),
                ],
                usize::from(!self.as_sessions),
            )
            .on_choose(move |at, _, cx| {
                this.update(cx, |this, cx| {
                    get(this).as_sessions = at == 0;
                    cx.notify();
                })
                .ok();
            })
        });
        let head = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(space::MD)
            .child(words)
            .children(whose);
        let card = self.card(offer, get, window, cx);
        div()
            .flex()
            .flex_col()
            .min_w_0()
            .child(head)
            .child(
                presence(self.part("card"), self.session || !self.as_sessions, card)
                    .space(step::SNUG),
            )
            .into_any_element()
    }

    /// Its lines and what adds one, or, with none, that any model does.
    fn card<V: Proposes>(
        &mut self,
        offer: &ModelOffer,
        get: fn(&mut V) -> &mut ModelList,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> AnyElement {
        let p = palette(cx);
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
        let surface = || div().px(step::WIDE).rounded(radius::CARD).bg(p.card);
        let mut lines = surface().flex().flex_col();
        for (row, placement) in drawn {
            let at = self.rows.iter().position(|other| other.key == row.key);
            let id = match row.key {
                0 => self.id.clone(),
                key => format!("{}-{key}", self.id),
            };
            let content = self.line(&id, at, &row, offer, &own, get, window, cx);
            // One that leaves keeps its rule, unless it was the only one.
            let content = div()
                .border_color(p.line)
                .when(at != Some(0), |line| line.border_t_1())
                .child(content);
            let item = ElementId::Name(format!("{id}-item").into());
            lines = lines.child(Item::new(item, placement, content));
        }
        if !self.keeps {
            return lines.into_any_element();
        }
        let asks = cx.entity().downgrade();
        let session = self.session;
        let any = surface()
            .py(space::MD)
            .flex()
            .items_center()
            .gap(space::MD)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .id(self.part("any"))
                            .reads(say!("bots.models.any"))
                            .text_interface()
                            .child(say!("bots.models.any"))
                            .test_support(),
                    )
                    .child(
                        div()
                            .text_detail()
                            .text_color(p.mute)
                            .child(say!("bots.models.any_line")),
                    ),
            )
            .child(
                Button::secondary(self.part("choose"), say!("bots.models.choose")).on_click(
                    move |_, _, cx| {
                        asks.update(cx, |this, cx| this.ask_models(session, cx))
                            .ok();
                    },
                ),
            );
        let quiet = |id: SharedString, ink| {
            move |said: SharedString| {
                div()
                    .id(id.clone())
                    .reads(said.clone())
                    .px(step::WIDE)
                    .text_detail()
                    .text_color(ink)
                    .child(said)
                    .test_support()
                    .into_any_element()
            }
        };
        let proposed = self.proposed_said(cx);
        let this = cx.entity().downgrade();
        let providers = offer.providers.clone();
        let add = Button::quiet(self.part("add"), say!("bots.models.add"))
            .leading(Icon::Plus)
            .disabled(self.next(&own, offer.providers).is_none())
            .on_click(move |_, window, cx| {
                this.update(cx, |this, cx| {
                    get(this).add(&own, &providers, window, cx);
                    cx.notify();
                })
                .ok();
            });
        let chosen = !self.rows.is_empty();
        div()
            .flex()
            .flex_col()
            .min_w_0()
            .child(presence(self.part("any-block"), !chosen, any))
            .child(lines)
            .child(
                presence_of(
                    self.part("proposed-block"),
                    proposed,
                    quiet(self.part("proposed"), p.faint),
                )
                .space(space::SM),
            )
            .child(
                presence_of(
                    self.part("none-block"),
                    self.none.clone(),
                    quiet(self.part("none"), p.mute),
                )
                .space(space::SM),
            )
            .child(
                presence(self.part("add-block"), chosen, div().flex().child(add))
                    .space(step::TIGHT),
            )
            .into_any_element()
    }

    /// A line: its model and its effort, whether it is the usual one or what makes it so, and what
    /// takes it away; then why it cannot run, and what it is for. `at` is its place, none while it
    /// folds away.
    #[allow(clippy::too_many_arguments)]
    fn line<V: Proposes>(
        &self,
        id: &str,
        at: Option<usize>,
        row: &Row,
        offer: &ModelOffer,
        own: &str,
        get: fn(&mut V) -> &mut ModelList,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> AnyElement {
        let p = palette(cx);
        let choice = self.choice(id, row, offer, own, get, cx);
        if !self.keeps {
            return div()
                .min_h(design::SETTING)
                .flex()
                .items_center()
                .child(choice)
                .into_any_element();
        }
        let part = |name: &str| SharedString::from(format!("{id}-{name}"));
        let key = row.key;
        let lost = lost(offer.providers, &row.pick, own);
        let several = self.rows.len() > 1;
        let usual = fade(
            part("usual-shown"),
            several && at == Some(0),
            HOVER,
            window,
            cx,
        );
        let can = several && at.is_some_and(|at| at > 0) && lost.is_none();
        let focus = window
            .use_keyed_state(part("first-focus"), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let reached = fade(
            part("first-reached"),
            can && focus.is_focused(window),
            HOVER,
            window,
            cx,
        );
        let (first, remove) = (cx.entity().downgrade(), cx.entity().downgrade());
        let first = Button::quiet(part("first"), say!("bots.models.first"))
            .track_focus(&focus)
            .on_click(move |_, _, cx| {
                first
                    .update(cx, |this, cx| {
                        get(this).move_first(key);
                        cx.notify();
                    })
                    .ok();
            });
        let usual = (usual > 0.).then(|| {
            div()
                .id(part("usual"))
                .reads(say!("bots.models.usual"))
                .flex_none()
                .px(step::TIGHT)
                .rounded(radius::SMALL)
                .bg(p.card2)
                .text_small()
                .text_color(p.mute)
                .opacity(usual)
                .child(say!("bots.models.usual"))
                .test_support()
        });
        let remove = Button::icon(part("remove"), Icon::Trash, say!("bots.models.remove"))
            .on_click(move |_, _, cx| {
                remove
                    .update(cx, |this, cx| {
                        let list = get(this);
                        list.rows.retain(|row| row.key != key);
                        list.none = None;
                        cx.notify();
                    })
                    .ok();
            });
        let words_reached =
            super::look::reached(part("for-reached").to_string(), &row.words, window, cx);
        let words = hoverable(
            div()
                .id(part("for"))
                .role(Role::Group)
                .aria_label(say!("bots.models.what_for"))
                .ml(-space::SM)
                .px(space::SM)
                .min_h(design::BUTTON)
                .flex()
                .items_center()
                .rounded(radius::CONTROL)
                .text_detail()
                .text_color(p.mute)
                .relative()
                .child(Input::new(&row.words))
                .child(gpui_design_system::toast::uncovered("uncovered"))
                .children(words_reached),
            move |field, over| field.bg(p.card2.opacity(over)),
        );
        let why = part("lost");
        let gone = presence_of(part("lost-block"), lost, move |said| {
            div()
                .id(why.clone())
                .reads(said.clone())
                .text_detail()
                .text_color(p.wait_ink())
                .child(said)
                .test_support()
                .into_any_element()
        });
        // Under the pointer or the focus, in the place of "Usual".
        hoverable(
            div()
                .id(part("line"))
                .py(space::SM)
                .flex()
                .flex_col()
                .min_w_0(),
            move |line, over| {
                line.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(space::SM)
                        .child(choice)
                        .children(usual)
                        .children(can.then(|| div().opacity(over.max(reached)).child(first)))
                        .child(div().flex_1())
                        .child(remove),
                )
                .child(gone)
                .child(words)
            },
        )
        .into_any_element()
    }

    /// The choice of a line's model, whose list greys those of the other lines.
    fn choice<V: Proposes>(
        &self,
        id: &str,
        row: &Row,
        offer: &ModelOffer,
        own: &str,
        get: fn(&mut V) -> &mut ModelList,
        cx: &mut Context<V>,
    ) -> AnyElement {
        let chosen = match row.pick.provider.as_deref().unwrap_or(own) {
            // None is known yet.
            "" => Chosen::First,
            provider => offer.providers.chosen(provider, row.pick.model.as_deref()),
        };
        let label = match self.session {
            true => say!("bots.models.model_of_sessions"),
            false => say!("bots.models.model_of_helpers"),
        };
        let (this, key) = (cx.entity().downgrade(), row.key);
        let taken = self.taken(key, own, offer.providers);
        let (providers, own) = (offer.providers.clone(), own.to_owned());
        let (keeps, before) = (self.keeps, offer.only.is_some());
        let see = offer.see.clone();
        let offered = crate::model_choice::offered(offer.providers, offer.only.as_deref());
        let choice = ModelChoice::new(id.to_owned(), label, chosen)
            .compact()
            .unlabelled(label);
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
                // A line of a list names its model; the one setting of a machine of before may not.
                let model = match model {
                    Some(model) => Some(model.to_string()),
                    None if !keeps => None,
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
            })
            .into_any_element()
    }
}

/// Why nothing is proposed: what its machine says of the first program that gives none.
fn none_said(without: Option<&Value>, providers: &Providers) -> SharedString {
    let name = without.and_then(|row| row["provider"].as_str());
    let Some(name) = name else {
        return say!("bots.models.none_proposed.any").into();
    };
    let program = providers.get(name).map_or(name, |of| &of.title);
    let said = match without.and_then(|row| row["why"].as_str()) {
        Some("signed_out") => say!("bots.models.none_proposed.signed_out", program = program),
        Some("not_said") => say!("bots.models.none_proposed.not_said", program = program),
        _ => say!("bots.models.none_proposed.not_ready", program = program),
    };
    said.into()
}

//! The form of a bot, the one that makes it and the one that changes it (`docs/bots.md`, "New bot"):
//! what it holds ([`Fields`]) and its parts, the same in both: its face and its name, what it does,
//! where it works, what it runs on, what it may do alone, its models.

use std::hash::{BuildHasher as _, RandomState};
use std::rc::Rc;

use gpui_design_system::{
    Button, ChoiceRow, Chosen, Icon, ModelChoice, Segmented, Toast, Type as _, palette, presence,
    space,
};
use gpui_kit::base::input::{InputEvent, InputState, TextareaState};
use gpui_kit::{
    AnyElement, App, AppContext as _, Bounds, Context, Entity, InteractiveElement, IntoElement,
    ParentElement, Pixels, SharedString, StatefulInteractiveElement as _, Styled, Subscription,
    TestSupportExt as _, TextAlign, WeakEntity, Window, div,
};
use serde_json::{Value, json};

use super::Then;
use super::look::{LookChoice, Looks, stage};
use super::models::ModelList;
use crate::a11y::Told as _;
use crate::commands::{ShellOf, boxed, line_field, offered};
use crate::design::{self, Scale as _, radius, step};
use crate::face_maker::Maker;
use crate::model::Bot;
use crate::not_ready::not_ready;
use crate::sentences::say;
use crate::shell::Shell;

/// What the form of a bot holds, made or changed. A form closed keeps it until the application closes.
pub(super) struct Fields {
    /// What the ids of its elements start with.
    pub(super) id: &'static str,
    /// The side of the bot as it will be.
    pub(super) preview: f32,
    pub(super) name: Entity<InputState>,
    /// The name drawn for a new bot, until the user writes one.
    drawn_name: Option<String>,
    pub(super) role: Entity<TextareaState>,
    pub(super) look: LookChoice,
    pub(super) maker: Maker,
    /// "Everywhere": its scope follows the projects as they are registered.
    pub(super) scope_all: bool,
    /// The projects its scope covers while it is not all.
    pub(super) scope: Vec<String>,
    /// The projects offered that the window's list may not have: those of its machine, those its scope
    /// names, those added from here.
    pub(super) more_projects: Vec<String>,
    /// Its mode, by its place in [`MODES`]; `None` until one is chosen, the mode of the sessions the
    /// user starts.
    pub(super) mode: Option<usize>,
    pub(super) bot_model: ModelPick,
    /// The account it runs on, `None` for the default one of its provider.
    pub(super) account: Option<String>,
    pub(super) sessions_models: ModelList,
    pub(super) helpers_models: ModelList,
    /// The models New bot opened on, which are no choice made in it.
    opened_on: Value,
    _written: Subscription,
}

/// A view that holds the lists of models of a bot, which "Choose them" fills.
pub(super) trait Proposes: Sized + 'static {
    /// Asks the bot's machine for the models it proposes, for its sessions or for its helpers.
    fn ask_models(&mut self, sessions: bool, cx: &mut Context<Self>);
    /// A field at `at` was reached by the Tab key: a dialog scrolls it in sight, a page does not.
    fn reached(&mut self, _at: Bounds<Pixels>, _cx: &mut Context<Self>) {}
}

/// A view that holds the form of a bot.
pub(super) trait Form: Looks + Proposes {
    fn fields(&mut self) -> &mut Fields;
    fn shell(&self) -> &WeakEntity<Shell>;
    /// The machine whose projects it offers, and where one that is missing is made.
    fn machine_of(&self) -> Option<String>;
}

impl Fields {
    pub(super) fn new<V: Form>(
        id: &'static str,
        preview: f32,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> Self {
        let name = line_field(say!("bot_form.name"), window, cx);
        name.update(cx, |name, cx| name.set_text_align(TextAlign::Center, cx));
        let role = cx.new(|cx| {
            let mut field = TextareaState::new(window, cx)
                .auto_grow(4, 12)
                .placeholder(say!("bot_form.role.example"));
            gpui_design_system::follow_theme(&mut field, cx);
            field
        });
        Self {
            id,
            preview,
            _written: cx.subscribe(&role, |this: &mut V, _, event, cx| {
                if let InputEvent::Change = event {
                    this.suggest(cx);
                    // What it does unfolds the examples again once it is empty.
                    cx.notify();
                }
            }),
            name,
            drawn_name: None,
            role,
            look: LookChoice::new(),
            maker: Maker::new(),
            scope_all: true,
            scope: Vec::new(),
            more_projects: Vec::new(),
            mode: None,
            bot_model: ModelPick::default(),
            account: None,
            sessions_models: ModelList::new(id, true),
            helpers_models: ModelList::new(id, false),
            opened_on: Value::Null,
        }
    }

    pub(super) fn list(&mut self, sessions: bool) -> &mut ModelList {
        match sessions {
            true => &mut self.sessions_models,
            false => &mut self.helpers_models,
        }
    }

    pub(super) fn name_said(&self, cx: &App) -> String {
        self.name.read(cx).value().trim().to_owned()
    }

    pub(super) fn role_said(&self, cx: &App) -> String {
        self.role.read(cx).value().to_string()
    }

    /// Whether the user wrote or chose something in the form of a new bot.
    pub(super) fn is_touched(&self, cx: &App) -> bool {
        let own_name = self.drawn_name.as_deref() != Some(self.name_said(cx).as_str());
        own_name
            || !self.role_said(cx).trim().is_empty()
            || self.look.is_touched()
            || !self.scope_all
            || self.mode.is_some()
            || self.models_touched(cx)
    }

    /// Whether a model or an account was chosen since it opened.
    fn models_touched(&self, cx: &App) -> bool {
        self.account.is_some() || self.models(&self.bot_model, cx) != self.opened_on
    }

    /// No model chosen: what the programs of its machine say.
    pub(super) fn no_models(&mut self, cx: &App) {
        self.bot_model = ModelPick::default();
        self.account = None;
        self.sessions_models.clear();
        self.helpers_models.clear();
        self.opened_on = self.models(&self.bot_model, cx);
    }

    /// Takes `models`, what the user chose once for a new bot (`bot.starts`), unless they chose another
    /// here meanwhile.
    pub(super) fn start_on(&mut self, models: &Value, window: &mut Window, cx: &mut App) {
        if !models.is_object() || self.models_touched(cx) {
            return;
        }
        let text = |key: &str| models[key].as_str().map(str::to_owned);
        self.bot_model = ModelPick {
            provider: text("bot_provider"),
            model: text("bot"),
            effort: text("bot_effort"),
        };
        let own = self.bot_model.provider.clone();
        let lines = |key: &str| models[key].as_array().cloned().unwrap_or_default();
        for (list, key, follows) in [
            (&mut self.sessions_models, "sessions_models", false),
            (
                &mut self.helpers_models,
                "helpers_models",
                models["helpers_as_sessions"] == true,
            ),
        ] {
            let (lines, alone) = (lines(key), ModelPick::default());
            list.open(Some(&lines), follows, alone, own.as_deref(), window, cx);
        }
        self.opened_on = self.models(&self.bot_model, cx);
    }

    /// Draws a name none of `taken` has, in the place of the one drawn before; one the user wrote stays.
    /// None is drawn once all are taken.
    pub(super) fn draw_name(&mut self, taken: &[String], window: &mut Window, cx: &mut App) {
        let now = self.name_said(cx);
        if !now.is_empty() && self.drawn_name.as_ref() != Some(&now) {
            return;
        }
        let free: Vec<&str> = say!("bot_form.names")
            .split_whitespace()
            .filter(|name| *name != now)
            .filter(|name| !taken.iter().any(|taken| taken.eq_ignore_ascii_case(name)))
            .collect();
        let chance = RandomState::new().hash_one(0) as usize;
        let drawn = free.get(chance % free.len().max(1)).copied();
        let drawn = drawn.unwrap_or_default().to_owned();
        self.name
            .update(cx, |field, cx| field.set_value(drawn.clone(), window, cx));
        self.drawn_name = Some(drawn);
    }

    /// Its models as they are chosen, `bot` its own, as `bot.create` and `bot.set` take them.
    pub(super) fn models(&self, bot: &ModelPick, cx: &App) -> Value {
        let mut models = json!({
            "bot": bot.model, "bot_effort": bot.effort, "bot_provider": bot.provider,
        });
        self.sessions_models.put(&mut models, cx);
        self.helpers_models.put(&mut models, cx);
        models
    }

    /// The projects its scope may cover: those of the window, then those it knows beside them.
    /// Each with its folder and its repositories, when they are this machine's.
    fn projects(&self, shell: &WeakEntity<Shell>, cx: &App) -> Vec<(String, String)> {
        let shell = shell.upgrade();
        let mut offered = shell
            .map(|shell| shell.read(cx).project_lines())
            .unwrap_or_default();
        for name in &self.more_projects {
            if !offered.iter().any(|(known, _)| known == name) {
                offered.push((name.clone(), String::new()));
            }
        }
        offered
    }

    /// The scope as `bot.create` and `bot.set` take it.
    pub(super) fn scope_asked(&self) -> Value {
        match self.scope_all {
            true => json!("all"),
            false => json!(self.scope),
        }
    }
}

/// The names of the bots of every machine.
pub(super) fn names_taken(shell: &WeakEntity<Shell>, cx: &App) -> Vec<String> {
    let Some(shell) = shell.upgrade() else {
        return Vec::new();
    };
    let section = shell.read(cx).bots_section().read(cx);
    section.bots().iter().map(|bot| bot.name.clone()).collect()
}

/// A part of the form: its title `<id>-title`, one sentence when it needs one, and what it holds.
pub(super) fn part(
    id: String,
    title: &'static str,
    sentence: Option<&'static str>,
    content: impl IntoElement,
    cx: &App,
) -> AnyElement {
    let p = palette(cx);
    div()
        .id(SharedString::from(format!("{id}-block")))
        .flex()
        .flex_col()
        .gap(space::SM)
        .child(
            div()
                .id(SharedString::from(format!("{id}-title")))
                .reads(title)
                .text_interface()
                .semibold()
                .child(title)
                .test_support(),
        )
        .children(sentence.map(|sentence| {
            div()
                .id(SharedString::from(format!("{id}-sentence")))
                .reads(sentence)
                .text_detail()
                .text_color(p.mute)
                .child(sentence)
                .test_support()
        }))
        .child(div().min_w_0().child(content))
        .test_support()
        .into_any_element()
}

/// What the parts that choose a model need of the view.
pub(super) struct Runs<V: 'static> {
    pub(super) providers: crate::providers::Providers,
    /// What it runs on as it is shown.
    pub(super) bot_model: ModelPick,
    /// A machine of before takes no provider for a bot: the models of this one alone.
    pub(super) only: Option<String>,
    /// Its account may be chosen.
    pub(super) accounts: bool,
    pub(super) see: See,
    pub(super) set_model: fn(&mut V, ModelPick, &mut Context<V>),
    /// What the change chosen does, under the choice.
    pub(super) said: Option<AnyElement>,
    pub(super) mode: usize,
    /// "Runs on", while its machine is chosen.
    pub(super) machine: Option<AnyElement>,
}

/// The parts of the form, in their order, those of `this`.
pub(super) fn parts<V: Form>(
    this: &mut V,
    runs: Runs<V>,
    window: &mut Window,
    cx: &mut Context<V>,
) -> Vec<AnyElement> {
    let id = this.fields().id;
    let look = stage(this, window, cx);
    let role = role_part(this.fields(), cx);
    let shell = this.shell().clone();
    let projects = this.fields().projects(&shell, cx);
    // Chosen before the projects were read: the first is ticked once they are.
    let fields = this.fields();
    if !fields.scope_all && fields.scope.is_empty() {
        fields
            .scope
            .extend(projects.first().map(|(name, _)| name.clone()));
    }
    let scope = scope_part(this.fields(), &projects, cx);
    let Runs {
        providers,
        bot_model,
        only,
        accounts,
        see,
        set_model,
        said,
        mode,
        machine,
    } = runs;
    let offer = ModelOffer {
        own: bot_model.provider.clone().or_else(|| only.clone()),
        providers: &providers,
        only,
        see: see.clone(),
    };
    let account = accounts.then(|| this.fields().account.clone());
    let own = own_model(id, &bot_model, &offer, set_model, account, cx);
    let leaves = move |window: &mut Window, cx: &mut App| see(window, cx);
    let fields = this.fields();
    let sessions = fields.sessions_models.field(
        &offer,
        |this: &mut V| &mut this.fields().sessions_models,
        window,
        cx,
    );
    let helpers = fields.helpers_models.field(
        &offer,
        |this: &mut V| &mut this.fields().helpers_models,
        window,
        cx,
    );
    let models = div()
        .flex()
        .flex_col()
        .gap(space::LG)
        .child(
            div()
                .flex()
                .flex_col()
                .child(own)
                .child(not_ready(id, &providers, leaves, cx))
                .children(said),
        )
        .child(sessions)
        .child(helpers);
    let modes = modes::<V>(id, mode, cx);
    let machine = machine.map(|machine| {
        let title = say!("bot_form.runs_on.title");
        let sentence = Some(say!("bot_form.runs_on.sentence"));
        part(
            format!("{id}-machine-section"),
            title,
            sentence,
            machine,
            cx,
        )
    });
    [look, role, scope]
        .into_iter()
        .chain(machine)
        .chain([
            part(
                format!("{id}-mode-section"),
                say!("bot_form.mode.title"),
                None,
                modes,
                cx,
            ),
            part(
                format!("{id}-models-section"),
                say!("bot_form.models"),
                None,
                models,
                cx,
            ),
        ])
        .collect()
}

/// What it does: its text, three examples while it is empty, and what no text changes.
fn role_part<V: Form>(fields: &Fields, cx: &mut Context<V>) -> AnyElement {
    let (id, p) = (fields.id, palette(cx));
    let empty = fields.role.read(cx).value().is_empty();
    let examples = [
        (
            say!("bot_form.role.pulls.short"),
            say!("bot_form.role.pulls.text"),
        ),
        (
            say!("bot_form.role.site.short"),
            say!("bot_form.role.site.text"),
        ),
        (
            say!("bot_form.role.releases.short"),
            say!("bot_form.role.releases.text"),
        ),
    ];
    let shown = examples.map(|(short, _)| short.to_owned());
    let fills = cx.entity().downgrade();
    let examples = offered(&format!("{id}-example"), &shown, move |at, window, cx| {
        let text = examples[at].1;
        fills
            .update(cx, |this, cx| {
                let role = this.fields().role.clone();
                role.update(cx, |role, cx| role.set_value(text, window, cx));
                this.suggest(cx);
                cx.notify();
            })
            .ok();
    });
    let stays = say!("bot_form.role.stays_yours");
    let field = div()
        .id(SharedString::from(format!("{id}-role-field")))
        .reads(say!("bot_form.role.title"))
        .flex()
        .flex_col()
        .child(boxed(
            SharedString::from(format!("{id}-role")),
            // Words, not code.
            div()
                .flex_1()
                .min_w_0()
                .ui_face()
                .text_interface()
                .child(fields.role.clone()),
            cx,
        ))
        .child(presence(format!("{id}-examples"), empty, examples).space(space::SM))
        .child(
            div()
                .id(SharedString::from(format!("{id}-role-field-hint")))
                .reads(stays)
                .mt(space::SM)
                .text_detail()
                .text_color(p.faint)
                .child(stays)
                .test_support(),
        )
        .test_support();
    part(
        format!("{id}-role-section"),
        say!("bot_form.role.title"),
        None,
        field,
        cx,
    )
}

/// The modes: the daemon's word of each, in the order of the form.
pub(super) const MODES: [&str; 3] = ["ask", "auto", "full"];

/// What it may do alone: a row a mode, `chosen` its place in [`MODES`].
fn modes<V: Form>(id: &str, chosen: usize, cx: &mut Context<V>) -> AnyElement {
    let said = [
        (say!("bot_form.mode.ask"), say!("bot_form.mode.ask_line")),
        (say!("bot_form.mode.auto"), say!("bot_form.mode.auto_line")),
        (say!("bot_form.mode.full"), say!("bot_form.mode.full_line")),
    ];
    let rows = MODES.iter().zip(said).enumerate();
    let rows = rows.map(|(at, (key, (title, line)))| {
        let this = cx.entity().downgrade();
        ChoiceRow::new(SharedString::from(format!("{id}-mode-{key}")), title)
            .description(line)
            .chosen(at == chosen)
            .on_click(move |_, cx| {
                this.update(cx, |this, cx| {
                    this.fields().mode = Some(at);
                    cx.notify();
                })
                .ok();
            })
    });
    div()
        .id(SharedString::from(format!("{id}-mode")))
        .reads(say!("bot_form.mode.title"))
        .flex()
        .flex_col()
        .gap(step::HAIR)
        .children(rows)
        .test_support()
        .into_any_element()
}

/// Opens where a provider is set up.
pub(super) type See = Rc<dyn Fn(&mut Window, &mut App)>;

/// The models a field of a bot offers, and what one left alone stands for.
pub(super) struct ModelOffer<'a> {
    pub(super) providers: &'a crate::providers::Providers,
    /// The provider of a model that names none: the bot's own for what it launches, which follows it.
    pub(super) own: Option<String>,
    /// A machine of before takes no provider for a bot: the models of this one alone.
    pub(super) only: Option<String>,
    /// Where a provider that cannot be used is set up.
    pub(super) see: See,
}

/// The model the bot runs on, a line of its models, with its account.
fn own_model<V: Form>(
    id: &str,
    pick: &ModelPick,
    offer: &ModelOffer,
    set: fn(&mut V, ModelPick, &mut Context<V>),
    account: Option<Option<String>>,
    cx: &mut Context<V>,
) -> AnyElement {
    let id = format!("{id}-bot-model");
    let choice = model_choice(id, say!("bot_form.own_model"), pick, offer, set, cx)
        .compact()
        .hint(say!("bot_form.own_model_hint"));
    let Some(account) = account else {
        return choice.into_any_element();
    };
    let this = cx.entity().downgrade();
    choice
        .account(account.map(Into::into))
        .on_account(move |_, account, _, cx| {
            let account = account.map(|account| account.to_string());
            this.update(cx, |this, cx| {
                this.fields().account = account;
                cx.notify();
            })
            .ok();
        })
        .into_any_element()
}

/// The choice of the model a bot runs on: those of every provider enabled and ready, as a new session's.
/// One left alone is its provider's recommended one, shown by its own name.
pub(super) fn model_choice<V: 'static>(
    id: String,
    label: &'static str,
    pick: &ModelPick,
    offer: &ModelOffer,
    set: fn(&mut V, ModelPick, &mut Context<V>),
    cx: &mut Context<V>,
) -> ModelChoice {
    let own = offer.own.clone().unwrap_or_default();
    let chosen = match pick.provider.as_deref().unwrap_or(&own) {
        // None is known yet.
        "" => Chosen::First,
        provider => offer.providers.chosen(provider, pick.model.as_deref()),
    };
    let before = offer.only.is_some();
    let this = cx.entity().downgrade();
    let see = offer.see.clone();
    let providers = crate::model_choice::offered(offer.providers, offer.only.as_deref());
    let choice = ModelChoice::new(id, label, chosen);
    crate::model_choice::dressed(choice, providers, move |window, cx| see(window, cx))
        .models(offer.providers.agent_entries(offer.only.as_deref(), None))
        .effort(pick.effort.clone().map(Into::into))
        .on_choose(move |chosen, effort, _, cx| {
            // The provider, the model and its effort, kept and sent together.
            let Chosen::Model(provider, model) = chosen else {
                return;
            };
            let pick = ModelPick {
                provider: (!before).then(|| provider.to_string()),
                model: model.map(|model| model.to_string()),
                effort: effort.map(|effort| effort.to_string()),
            };
            this.update(cx, |this, cx| set(this, pick, cx)).ok();
        })
}

/// A model and its effort, of a provider: no model for the provider's recommended one, no effort for
/// the model's own, no provider for the one it follows.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct ModelPick {
    pub(super) provider: Option<String>,
    pub(super) model: Option<String>,
    pub(super) effort: Option<String>,
}

impl ModelPick {
    /// What `bot` runs on, as its settings say it.
    pub(super) fn of_bot(bot: &Bot) -> Self {
        Self {
            provider: bot.bot_provider.clone(),
            model: bot.bot_model.clone(),
            effort: bot.bot_effort.clone(),
        }
    }

    /// What it launches: a model that names no provider is one of the bot's, and stays so when the
    /// bot goes to another.
    fn launched(
        bot: &Bot,
        provider: &Option<String>,
        model: &Option<String>,
        effort: &Option<String>,
    ) -> Self {
        let own = bot.bot_provider.clone().filter(|_| model.is_some());
        Self {
            provider: provider.clone().or(own),
            model: model.clone(),
            effort: effort.clone(),
        }
    }

    pub(super) fn of_sessions(bot: &Bot) -> Self {
        Self::launched(
            bot,
            &bot.sessions_provider,
            &bot.sessions_model,
            &bot.sessions_effort,
        )
    }

    pub(super) fn of_helpers(bot: &Bot) -> Self {
        Self::launched(
            bot,
            &bot.helpers_provider,
            &bot.helpers_model,
            &bot.helpers_effort,
        )
    }
}

/// The provider a new bot starts on when none is chosen: the one of new sessions while it is ready,
/// else the first one ready.
pub(super) fn starts_on(providers: &crate::providers::Providers) -> Option<String> {
    let set = providers.new_session.as_ref().map(|(name, _, _)| name);
    providers
        .offered()
        .find(|provider| Some(&provider.name) == set)
        .or_else(|| providers.offered().next())
        .map(|provider| provider.name.clone())
}

/// What they say of another provider, until the bot runs on it.
pub fn moves_to(provider: &str) -> String {
    say!("bot_form.moves_to", provider = provider)
}

/// The providers of `machine`, read there for a dialog, once they were; those in front for this one,
/// and while another's could not be read.
#[derive(Default)]
pub(super) struct ReadThere(Option<(String, Option<crate::providers::Providers>)>);

impl ReadThere {
    /// A dialog is on `machine` now: whether its providers are to be read.
    pub(super) fn on(&mut self, machine: Option<&str>) -> bool {
        self.0 = machine.map(|machine| (machine.to_owned(), Some(Default::default())));
        machine.is_some()
    }

    /// The shell as the machine whose providers are shown asks it.
    pub(super) fn shell_of(&self, shell: &WeakEntity<Shell>, cx: &App) -> ShellOf {
        let machine = match &self.0 {
            Some((machine, _)) => Some(machine.clone()),
            None => (shell.upgrade()).and_then(|shell| shell.read(cx).machine_shown()),
        };
        ShellOf::on(shell.clone(), machine)
    }

    /// What `machine` answered: whether this dialog is on it.
    pub(super) fn read(&mut self, machine: &str, answer: Result<&Value, String>) -> bool {
        match &mut self.0 {
            Some((name, there)) if name == machine => {
                *there = answer
                    .ok()
                    .map(|listed| crate::providers::Providers::of(Ok(listed)));
                true
            }
            _ => false,
        }
    }

    pub(super) fn providers(
        &self,
        shell: &WeakEntity<Shell>,
        cx: &App,
    ) -> crate::providers::Providers {
        match &self.0 {
            Some((_, Some(there))) => there.clone(),
            _ => providers_of(shell, cx),
        }
    }
}

/// Asks the providers of `machine`, for the dialog that is on it.
pub(super) fn ask_providers(shell: &WeakEntity<Shell>, machine: String, cx: &mut App) {
    let shell = shell.clone();
    cx.defer(move |cx| {
        let then = Then::Providers(machine.clone());
        shell
            .update(cx, |shell, cx| {
                shell.ask_bot("provider.list", json!({}), then, Some(machine), cx)
            })
            .ok();
    });
}

/// The providers as the shell last read them.
pub(super) fn providers_of(shell: &WeakEntity<Shell>, cx: &App) -> crate::providers::Providers {
    shell
        .upgrade()
        .map(|shell| shell.read(cx).providers().clone())
        .unwrap_or_default()
}

/// A line of the projects, and how many are in sight before they scroll.
const PROJECTS_SEEN: f32 = 6.;

/// Where it works: everywhere, or in some projects alone, each with its picture, several at once, one at
/// least. One that is missing is made from here.
fn scope_part<V: Form>(
    fields: &Fields,
    projects: &[(String, String)],
    cx: &mut Context<V>,
) -> AnyElement {
    let (id, p, all) = (fields.id, palette(cx), fields.scope_all);
    let (ways, adds) = (cx.entity().downgrade(), cx.entity().downgrade());
    let ways = Segmented::new(
        format!("{id}-scope"),
        say!("bot_form.scope.title"),
        [
            ("all", say!("bot_form.scope.all")),
            ("some", say!("bot_form.scope.some")),
        ],
        usize::from(!all),
    )
    .on_choose(move |at, _, cx| {
        ways.update(cx, |this, cx| {
            this.fields().scope_all = at == 0;
            cx.notify();
        })
        .ok();
    });
    let rows = projects.iter().map(|(name, line)| {
        let ticked = fields.scope.contains(name);
        let (this, turned) = (cx.entity().downgrade(), name.clone());
        let row = ChoiceRow::new(
            SharedString::from(format!("{id}-scope-projects-{name}")),
            name.clone(),
        )
        .square()
        .chosen(ticked)
        .on_click(move |_, cx| {
            this.update(cx, |this, cx| turn_project(this.fields(), &turned, cx))
                .ok();
        });
        let row = match line.is_empty() {
            true => row,
            false => row.description(line.clone()),
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(step::TIGHT)
            .child(crate::project_picture::drawn(
                name,
                design::list::PICTURE,
                cx,
            ))
            .child(div().flex_1().min_w_0().child(row))
    });
    let list = div()
        .id(SharedString::from(format!("{id}-scope-projects")))
        .max_h(design::FIELD * PROJECTS_SEEN)
        .overflow_y_scroll()
        .px(space::MD)
        .py(space::XS)
        .rounded(radius::CARD)
        .bg(p.card)
        .flex()
        .flex_col()
        .gap(step::HAIR)
        .children(rows)
        .test_support();
    let every = say!("bot_form.scope.all_line");
    let every = div()
        .id(SharedString::from(format!("{id}-scope-all-line")))
        .reads(every)
        .text_detail()
        .text_color(p.mute)
        .child(every)
        .test_support();
    // Over this form, which waits as it is: the project is given to its scope.
    let adds = Button::quiet(
        SharedString::from(format!("{id}-scope-new-project")),
        say!("new_project.from_form"),
    )
    .leading(Icon::Plus)
    .on_click(move |_, window, cx| {
        adds.update(cx, |this, cx| new_project(this, window, cx))
            .ok();
    });
    let field = div()
        .id(SharedString::from(format!("{id}-scope-field")))
        .flex()
        .flex_col()
        .child(div().flex().child(ways))
        .child(presence(format!("{id}-scope-every"), all, every).space(step::SNUG))
        .child(presence(format!("{id}-scope-list"), !all, list).space(step::SNUG))
        .child(div().flex().mt(space::SM).child(adds))
        .test_support();
    part(
        format!("{id}-scope-section"),
        say!("bot_form.scope.title"),
        None,
        field,
        cx,
    )
}

/// What a scope left with no project is refused with: a bot covers one project at least, or all
/// (`docs/bots.md`, "Its scope"). The daemon refuses it too.
pub fn pick_a_project() -> &'static str {
    say!("bot_form.scope.none")
}

/// Ticks `name`, or unticks it, unless the scope would cover no project: refused at once, in a toast.
fn turn_project<V: 'static>(fields: &mut Fields, name: &str, cx: &mut Context<V>) {
    match fields.scope.iter().position(|ticked| ticked == name) {
        None => fields.scope.push(name.to_owned()),
        Some(at) if fields.scope.len() > 1 => {
            fields.scope.remove(at);
        }
        Some(_) => gpui_design_system::toast(Toast::failure(pick_a_project()), cx),
    }
    cx.notify();
}

/// Whether its scope covers something: with no project to pick, it is said before anything is asked.
pub(super) fn covers_some(fields: &Fields, cx: &mut App) -> bool {
    let some = fields.scope_all || !fields.scope.is_empty();
    if !some {
        gpui_design_system::toast(Toast::failure(pick_a_project()), cx);
    }
    some
}

/// A project that is missing, made over this form, on the bot's machine.
fn new_project<V: Form>(this: &mut V, window: &mut Window, cx: &mut Context<V>) {
    let form = cx.entity().downgrade();
    let added = move |name: String, cx: &mut App| {
        form.update(cx, |this, cx| {
            let fields = this.fields();
            // While it covers them all, it covers this one.
            if !fields.scope_all && !fields.scope.contains(&name) {
                fields.scope.push(name.clone());
            }
            fields.more_projects.push(name);
            cx.notify();
        })
        .ok();
    };
    let machine = this.machine_of();
    crate::add_project::asked_from(this.shell().clone(), machine, added, window, cx);
}

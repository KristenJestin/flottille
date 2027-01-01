//! The fields the dialog that makes a bot and the settings of one share: its role, its mode, its
//! models, its scope.

use std::rc::Rc;

use gpui_design_system::{
    Button, ChipOption, ChipPicker, ChoiceRow, Chosen, Icon, ModelChoice, Switch, Toast, palette,
    presence, space,
};
use gpui_kit::base::input::{InputEvent, InputState, TextareaState};
use gpui_kit::{
    AnyElement, App, Context, Entity, InteractiveElement, IntoElement, ParentElement, SharedString,
    Styled, Subscription, TestSupportExt as _, WeakEntity, Window, div,
};
use serde_json::{Value, json};

use super::look::Looks;
use super::{ALL_PROJECTS, GATE_STAYS_YOURS, Then};
use crate::a11y::Told as _;
use crate::choice_picture;
use crate::commands::{ShellOf, boxed};
use crate::design::Scale as _;
use crate::model::Bot;
use crate::sentences::say;
use crate::shell::Shell;

/// The hat a role suggests follows it as it is written.
pub(super) fn suggests<T: Looks>(
    role: &Entity<TextareaState>,
    cx: &mut Context<T>,
) -> Subscription {
    cx.subscribe(role, |this, _, event, cx| {
        if let InputEvent::Change = event {
            this.suggest(cx);
        }
    })
}

/// The role's box, under its section's title (the title is its label, said once), and the line
/// that says what no role changes: `<scope>-role-field`, its hint `<scope>-role-field-hint`.
pub(super) fn role_field(scope: &str, role: Entity<TextareaState>, cx: &App) -> AnyElement {
    let p = palette(cx);
    div()
        .id(SharedString::from(format!("{scope}-role-field")))
        .reads("Role")
        .flex()
        .flex_col()
        .gap(space::SM)
        .child(boxed(SharedString::from(format!("{scope}-role")), role, cx))
        .child(
            div()
                .id(SharedString::from(format!("{scope}-role-field-hint")))
                .reads(GATE_STAYS_YOURS)
                .text_detail()
                .text_color(p.faint)
                .child(GATE_STAYS_YOURS)
                .test_support(),
        )
        .test_support()
        .into_any_element()
}

/// The modes, as the radios offer them: the daemon's word, the word said, and what it means.
pub(super) const MODE_CHOICES: [(&str, &str, &str); 3] = [
    ("ask", "Ask", "Every write and every command waits for you."),
    (
        "auto",
        "Auto",
        "Safe calls go through; the judge asks you the rest.",
    ),
    ("full", "Full", "Your own terminal: nothing is held back."),
];

/// The mode as the kit's rows of a choice, `chosen` its index in [`MODE_CHOICES`]; `set` is given the one clicked.
pub(super) fn mode_radios<V: 'static>(
    scope: &str,
    chosen: usize,
    set: fn(&mut V, usize, &mut Context<V>),
    cx: &mut Context<V>,
) -> AnyElement {
    // The kit's rows of a choice: the chosen one filled and bordered, its mark filling.
    let rows = MODE_CHOICES
        .iter()
        .enumerate()
        .map(|(at, (key, title, line))| {
            let this = cx.entity().downgrade();
            ChoiceRow::new(SharedString::from(format!("{scope}-mode-{key}")), *title)
                .description(*line)
                .chosen(at == chosen)
                .on_click(move |_, cx| {
                    this.update(cx, |this, cx| set(this, at, cx)).ok();
                })
        });
    div()
        .id(SharedString::from(format!("{scope}-mode")))
        .reads("Mode")
        .flex()
        .flex_col()
        .gap(space::XS)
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

/// The account a model of a bot's runs on, chosen with it: the one named, `None` for the default
/// one, and what naming one does.
pub(super) type AccountOffer<V> = (Option<String>, fn(&mut V, Option<String>, &mut Context<V>));

/// The model a bot runs on, through the window's model choice: those of every provider enabled and ready,
/// as New session's. One left alone is its provider's recommended one, shown by its own name,
/// selected and marked, as everywhere a model is chosen.
pub(super) fn model_field<V: 'static>(
    id: String,
    label: &'static str,
    pick: &ModelPick,
    offer: ModelOffer,
    set: fn(&mut V, ModelPick, &mut Context<V>),
    account: Option<AccountOffer<V>>,
    cx: &mut Context<V>,
) -> AnyElement {
    model_choice(id, label, pick, offer, set, account, cx).into_any_element()
}

/// The choice [`model_field`] draws, for who gives it a line of its own.
pub(super) fn model_choice<V: 'static>(
    id: String,
    label: &'static str,
    pick: &ModelPick,
    offer: ModelOffer,
    set: fn(&mut V, ModelPick, &mut Context<V>),
    account: Option<AccountOffer<V>>,
    cx: &mut Context<V>,
) -> ModelChoice {
    let own = offer.own.unwrap_or_default();
    let provider = pick.provider.as_deref().unwrap_or(&own);
    let chosen = match provider {
        // None is known yet.
        "" => Chosen::First,
        provider => offer.providers.chosen(provider, pick.model.as_deref()),
    };
    let before = offer.only.is_some();
    let this = cx.entity().downgrade();
    let see = offer.see;
    let providers = crate::model_choice::offered(offer.providers, offer.only.as_deref());
    let choice = ModelChoice::new(id, label, chosen);
    let mut choice =
        crate::model_choice::dressed(choice, providers, move |window, cx| see(window, cx));
    if let Some((account, set)) = account {
        let this = this.clone();
        choice = choice
            .account(account.map(Into::into))
            .on_account(move |_, account, _, cx| {
                let account = account.map(|account| account.to_string());
                this.update(cx, |this, cx| set(this, account, cx)).ok();
            });
    }
    choice
        .models(offer.providers.agent_entries(offer.only.as_deref(), None))
        .effort(pick.effort.clone().map(Into::into))
        .on_choose(move |chosen, effort, _, cx| {
            // The provider, the model and its effort, kept and sent together as New session keeps
            // them.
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

/// What the settings say of another model of the same provider, until the bot runs on it.
pub const TAKEN_NEXT: &str = "Taken with its next turn. Its conversation goes on.";

/// What they say of another provider, until the bot runs on it.
pub fn moves_to(provider: &str) -> String {
    format!(
        "It moves to {provider} with its next turn: same memory and tasks, starting from a summary \
         of the conversation."
    )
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

/// The scope: "All projects", and under it, unfolding when it is off, the projects it may act in
/// as chips, several at once, each of which can be removed: none is forced. One that is missing is
/// made from here.
#[allow(clippy::too_many_arguments)]
pub(super) fn scope_fields<V: 'static>(
    scope: &str,
    all: bool,
    chosen: &[String],
    offered: &[String],
    search: &Entity<InputState>,
    set_all: fn(&mut V, bool, &mut Context<V>),
    set: fn(&mut V, Vec<String>, &mut Context<V>),
    new_project: fn(&mut V, &mut Window, &mut Context<V>),
    cx: &mut Context<V>,
) -> AnyElement {
    let adds = cx.entity().downgrade();
    // Over this form, which waits as it is: the project is given to its scope.
    let adds = Button::quiet(
        SharedString::from(format!("{scope}-scope-new-project")),
        say!("new_project.from_form"),
    )
    .leading(Icon::Plus)
    .on_click(move |_, window, cx| {
        adds.update(cx, |this, cx| new_project(this, window, cx))
            .ok();
    });
    let flips = cx.entity().downgrade();
    let switch = Switch::new(
        SharedString::from(format!("{scope}-scope-all")),
        all,
        ALL_PROJECTS,
    )
    .on_click(move |_, _, cx| {
        flips.update(cx, |this, cx| set_all(this, !all, cx)).ok();
    });
    let changes = cx.entity().downgrade();
    let picker = ChipPicker::new(
        SharedString::from(format!("{scope}-scope-projects")),
        "Projects",
        search,
        offered.iter().map(|project| {
            ChipOption::new(project.clone(), project.clone())
                .picture(choice_picture::project(project))
        }),
        chosen.iter().cloned().map(SharedString::from),
    )
    .placeholder("Add a project…")
    .on_change(move |keys, _, cx| {
        let projects = keys.iter().map(ToString::to_string).collect();
        changes.update(cx, |this, cx| set(this, projects, cx)).ok();
    });
    let list = div().flex().flex_col().gap(space::SM).child(picker);
    div()
        .id(SharedString::from(format!("{scope}-scope-field")))
        .flex()
        .flex_col()
        .child(switch)
        .child(
            presence(
                SharedString::from(format!("{scope}-scope-list")),
                !all,
                list,
            )
            .space(space::MD),
        )
        .child(div().flex().mt(space::SM).child(adds))
        .test_support()
        .into_any_element()
}

/// What a scope left with no project is refused with: a bot covers one project at least, or all
/// (`docs/bots.md`, "Its scope"). The daemon refuses it too.
pub const PICK_A_PROJECT: &str = "Pick at least one project, or All projects.";

/// The scope as `chosen` leaves it: `None` when it would cover no project, which is refused at once
/// with its toast, the chips as they were.
pub(super) fn kept_scope(projects: Vec<String>, cx: &mut App) -> Option<Vec<String>> {
    if projects.is_empty() {
        gpui_design_system::toast(Toast::failure(PICK_A_PROJECT), cx);
        return None;
    }
    Some(projects)
}

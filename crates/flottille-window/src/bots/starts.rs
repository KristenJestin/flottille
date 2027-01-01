//! What a new bot starts with (`docs/bots.md`, "What a new bot starts with"), a card of Settings,
//! Bots: its own model, and the lists of its sessions and of its helpers, in the fields a bot's own
//! settings have. They are a form, which Save sends whole: what is typed beside a model goes with it.
//! "Choose them for me" fills it from what the programs recommend, and keeps nothing by itself.
//!
//! What moves: the card takes the place of its skeleton; Save and the line under the button unfold
//! and fold away; the rows are the lists' own.

use std::rc::Rc;

use gpui_design_system::{
    Button, Skeleton, Toast, awaiting, palette, presence, presence_of, space, toast,
};
use gpui_kit::{
    AnyElement, Context, EntityId, InteractiveElement, IntoElement, ParentElement, Render,
    SharedString, Styled, Subscription, TestSupportExt as _, Window, div,
};
use serde_json::{Value, json};

use super::form::{ModelOffer, ModelPick, Proposes, model_choice, starts_on};
use super::models::ModelList;
use crate::a11y::Told as _;
use crate::actions::Command;
use crate::commands::{ShellOf, perform_later};
use crate::design::{BUTTON, Scale as _};
use crate::providers::Providers;
use crate::sentences::say;
use crate::settings::card::{SettingsCard, model_line};

/// What an answer is to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Then {
    /// `bot.starts`.
    Read,
    /// `bot.set_starts`.
    Saved,
    /// `bot.suggest_models`.
    Proposed,
    /// The same, for the list of its sessions alone or of its helpers.
    ProposedFor { sessions: bool },
}

pub struct NewBotStarts {
    shell: ShellOf,
    own: ModelPick,
    sessions: ModelList,
    helpers: ModelList,
    /// The form as the daemon's answer filled it: none until it answered.
    had: Option<Value>,
    /// Something is chosen there.
    chosen: bool,
    /// The lines were proposed, and not saved yet.
    proposed: bool,
    /// Asked, until the daemon answers.
    waiting: bool,
    /// Why it could not be read.
    problem: Option<SharedString>,
    /// The words of each row are followed: Save comes with the first letter.
    followed: Vec<(EntityId, Subscription)>,
}

impl NewBotStarts {
    pub fn new(shell: ShellOf) -> Self {
        Self {
            shell,
            own: ModelPick::default(),
            sessions: ModelList::new("bot-starts", true),
            helpers: ModelList::new("bot-starts", false),
            had: None,
            chosen: false,
            proposed: false,
            waiting: false,
            problem: None,
            followed: Vec::new(),
        }
    }

    fn ask(&self, method: &str, params: Value, then: Then, cx: &mut Context<Self>) {
        let command = Command::Ask {
            method: method.into(),
            params,
            then: crate::extensions::Then::Starts(then),
        };
        perform_later(&self.shell, command, cx);
    }

    /// Asks the daemon.
    pub fn read(&self, cx: &mut Context<Self>) {
        self.ask("bot.starts", json!({}), Then::Read, cx);
    }

    fn providers(&self, cx: &gpui_kit::App) -> Providers {
        self.shell
            .upgrade()
            .map(|shell| shell.read(cx).providers().clone())
            .unwrap_or_default()
    }

    /// The form as it would be saved.
    fn typed(&self, cx: &gpui_kit::App) -> Value {
        let mut models = json!({"bot": self.own.model, "bot_effort": self.own.effort,
            "bot_provider": self.own.provider});
        self.sessions.put(&mut models, cx);
        self.helpers.put(&mut models, cx);
        models
    }

    /// Whether the form is not what the daemon keeps.
    pub fn is_edited(&self, cx: &gpui_kit::App) -> bool {
        (self.had.as_ref()).is_some_and(|had| *had != self.typed(cx))
    }

    /// Fills the lists with `lines`, and how the helpers are.
    fn fill(
        &mut self,
        sessions: &[Value],
        helpers: &[Value],
        as_sessions: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let own = self.own.provider.clone();
        let (own, alone) = (own.as_deref(), ModelPick::default);
        self.sessions
            .open(Some(sessions), false, alone(), own, window, cx);
        self.helpers
            .open(Some(helpers), as_sessions, alone(), own, window, cx);
    }

    /// What the daemon says, to a read, a save or a proposal.
    pub fn answered(
        &mut self,
        then: Then,
        answer: Result<Value, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Then::ProposedFor { sessions } = then {
            // Once the shell is done: the list reads the providers it holds.
            cx.defer_in(window, move |this, window, cx| {
                let answer = answer.as_ref().map_err(Clone::clone);
                let (own, providers) = (this.own.provider.clone(), this.providers(cx));
                let own = own.or_else(|| starts_on(&providers)).unwrap_or_default();
                let list = match sessions {
                    true => &mut this.sessions,
                    false => &mut this.helpers,
                };
                list.propose(answer, &own, &providers, window, cx);
                cx.notify();
            });
            return;
        }
        let edited = self.is_edited(cx);
        self.waiting = self.waiting && then == Then::Read;
        match (then, answer) {
            (Then::Proposed, Ok(given)) => self.take(&given["models"], window, cx),
            // What is being chosen stays when a read comes back.
            (Then::Read, Ok(_)) if edited => {}
            (Then::Read | Then::Saved, Ok(said)) => {
                let models = &said["models"];
                let text = |key: &str| models[key].as_str().map(str::to_owned);
                self.own = ModelPick {
                    provider: text("bot_provider"),
                    model: text("bot"),
                    effort: text("bot_effort"),
                };
                let lines = |key: &str| models[key].as_array().cloned().unwrap_or_default();
                let (sessions, helpers) = (lines("sessions_models"), lines("helpers_models"));
                let as_sessions = models["helpers_as_sessions"] == true;
                self.fill(&sessions, &helpers, as_sessions, window, cx);
                self.chosen = models.is_object();
                self.proposed = false;
                self.problem = None;
                self.had = Some(self.typed(cx));
            }
            (Then::Read, Err(why)) => self.problem = Some(why.into()),
            (Then::Saved, Err(why)) => toast(
                Toast::failure(say!("settings.subjects.bots.starts.not_saved")).detail(why),
                cx,
            ),
            (Then::Proposed, Err(why)) => toast(
                Toast::failure(say!("settings.subjects.bots.starts.not_proposed")).detail(why),
                cx,
            ),
            (Then::ProposedFor { .. }, _) => {}
        }
        cx.notify();
    }

    /// Takes the lines proposed: the usual one for the bot itself, all for its sessions, and the small
    /// one, when there is one, for its helpers.
    fn take(&mut self, lines: &Value, window: &mut Window, cx: &mut Context<Self>) {
        let lines = lines.as_array().cloned().unwrap_or_default();
        let Some(usual) = lines.first() else {
            toast(
                Toast::failure(say!("settings.subjects.bots.starts.none"))
                    .detail(say!("settings.subjects.bots.starts.none_why")),
                cx,
            );
            return;
        };
        let text = |line: &Value, key: &str| line[key].as_str().map(str::to_owned);
        self.own = ModelPick {
            provider: text(usual, "provider"),
            model: text(usual, "model"),
            effort: text(usual, "effort"),
        };
        let small = (lines.iter())
            .find(|line| line["for"] == flottille_protocol::words::FOR_SMALL)
            .unwrap_or(usual);
        let helpers = [
            json!({"provider": small["provider"], "model": small["model"],
            "effort": small["effort"], "for": ""}),
        ];
        self.fill(&lines, &helpers, false, window, cx);
        self.proposed = true;
    }

    fn save(&mut self, models: Value, cx: &mut Context<Self>) {
        if self.waiting {
            return;
        }
        self.waiting = true;
        let params = json!({"models": models});
        self.ask("bot.set_starts", params, Then::Saved, cx);
        cx.notify();
    }

    fn set_own(&mut self, pick: ModelPick, cx: &mut Context<Self>) {
        self.own = pick;
        cx.notify();
    }

    fn sessions_list(&mut self) -> &mut ModelList {
        &mut self.sessions
    }

    fn helpers_list(&mut self) -> &mut ModelList {
        &mut self.helpers
    }

    /// The words of each row say it as they are typed.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let mut words = self.sessions.words();
        words.extend(self.helpers.words());
        let same = self.followed.len() == words.len()
            && (self.followed.iter().zip(&words)).all(|((id, _), field)| *id == field.entity_id());
        if !same {
            self.followed = words
                .iter()
                .map(|field| (field.entity_id(), cx.observe(field, |_, _, cx| cx.notify())))
                .collect();
        }
    }

    /// The form: its own model, its sessions' and its helpers', then what saves it.
    fn form(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let providers = self.providers(cx);
        let own = self.own.provider.clone().or_else(|| starts_on(&providers));
        let see: super::form::See = Rc::new(crate::not_ready::opens_providers(self.shell.clone()));
        let offer = ModelOffer {
            providers: &providers,
            own,
            only: None,
            see,
        };
        let name = say!("settings.subjects.bots.starts.own");
        let (id, set) = ("bot-starts-model", Self::set_own);
        let model = model_choice(id.into(), name, &self.own, &offer, set, cx);
        let model = model_line(
            "bot-starts-own",
            name,
            Some(say!("settings.subjects.bots.starts.own_line")),
            model,
            cx,
        );
        let sessions = self.sessions.field(&offer, Self::sessions_list, window, cx);
        let helpers = self.helpers.field(&offer, Self::helpers_list, window, cx);
        let (edited, waiting) = (self.is_edited(cx), self.waiting);
        let save = Button::primary("bot-starts-save", say!("common.save"))
            .disabled(waiting)
            .on_click(cx.listener(|this, _, _, cx| {
                let models = this.typed(cx);
                this.save(models, cx)
            }));
        let clear = Button::quiet(
            "bot-starts-clear",
            say!("settings.subjects.bots.starts.clear"),
        )
        .disabled(!self.chosen || waiting)
        .on_click(cx.listener(|this, _, _, cx| this.save(Value::Null, cx)));
        let said = (self.proposed && edited)
            .then(|| SharedString::from(say!("settings.subjects.bots.starts.proposed")));
        let footer = div()
            .py(space::MD)
            .flex()
            .items_center()
            .gap(space::SM)
            .child(div().flex_1().min_w_0().child(presence_of(
                "bot-starts-said-block",
                said,
                move |said| {
                    div()
                        .id("bot-starts-said")
                        .reads(said.clone())
                        .text_detail()
                        .text_color(p.mute)
                        .child(said)
                        .test_support()
                        .into_any_element()
                },
            )))
            .child(div().flex_none().child(clear))
            // Its room is kept: a presence beside words takes their line.
            .child(div().flex_none().min_h(BUTTON).child(presence(
                "bot-starts-save-block",
                edited,
                save,
            )));
        let line = |content: AnyElement| div().w_full().py(space::MD).child(content);
        div()
            .child(model)
            .child(line(sessions))
            .child(line(helpers))
            .child(footer)
            .into_any_element()
    }
}

impl Proposes for NewBotStarts {
    fn ask_models(&mut self, sessions: bool, cx: &mut Context<Self>) {
        let then = Then::ProposedFor { sessions };
        self.ask("bot.suggest_models", json!({}), then, cx);
    }
}

impl Render for NewBotStarts {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.follow(cx);
        let p = palette(cx);
        let known = self.had.is_some();
        let problem = self.problem.clone().filter(|_| !known);
        let propose = Button::secondary(
            "bot-starts-propose",
            say!("settings.subjects.bots.starts.propose"),
        )
        .disabled(!known || self.waiting)
        .on_click(cx.listener(|this, _, _, cx| {
            this.waiting = true;
            this.ask("bot.suggest_models", json!({}), Then::Proposed, cx);
            cx.notify();
        }));
        let waiting = !known && problem.is_none();
        let why = presence_of("bot-starts-problem-block", problem, move |why| {
            div()
                .id("bot-starts-problem")
                .reads(why.clone())
                .py(space::MD)
                .text_detail()
                .text_color(p.fail)
                .child(why)
                .test_support()
                .into_any_element()
        });
        let form = match known {
            true => self.form(window, cx),
            false => div().into_any_element(),
        };
        SettingsCard::new("bot-starts")
            .title(say!("settings.subjects.bots.starts.title"))
            .sentence(say!("settings.subjects.bots.starts.line"))
            .trailing(propose)
            .line(div().child(why).child(awaiting(
                "bot-starts-waiting",
                waiting,
                Skeleton::new("bot-starts-skeleton").h(crate::design::HEADER),
                form,
            )))
    }
}

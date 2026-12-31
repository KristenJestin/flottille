//! The dialog that makes a bot.

use std::rc::Rc;

use gpui_design_system::{Button, Field, space};
use gpui_kit::base::input::{Input, InputEvent, InputState, TextareaState};
use gpui_kit::{
    App, AppContext as _, Context, Entity, Focusable as _, IntoElement, ParentElement, Render,
    SharedString, Styled as _, Subscription, WeakEntity, Window, div,
};
use serde_json::{Value, json};

use super::form::{
    MODE_CHOICES, ModelOffer, ModelPick, ReadThere, See, ask_providers, kept_scope, mode_radios,
    model_field, providers_of, role_field, scope_fields, starts_on, suggests,
};
use super::look::{LookChoice, LookKind, Looks, faces_of, look_row, section, sections};
use super::models::ModelList;
use super::{NEW_BOT, ROLE_PLACEHOLDER, Then};
use crate::commands::{boxed, line_field, problem_line};
use crate::face::Look;
use crate::face_maker::Maker;
use crate::not_ready::{not_ready, opens_providers};
use crate::opening::{For, Opened};
use crate::shell::Shell;

/// The dialog that makes a bot: a name, a look and its role, an empty field with its placeholder,
/// and the machine it runs on when there is more than one. The rest has defaults, changed in its
/// settings.
pub struct NewBot {
    shell: WeakEntity<Shell>,
    form: Opened,
    name: Entity<InputState>,
    role: Entity<TextareaState>,
    look: LookChoice,
    maker: Maker,
    /// "All projects" is on: its scope follows the projects as they are registered.
    scope_all: bool,
    /// The projects its scope covers while it is not all.
    scope: Vec<String>,
    scope_search: Entity<InputState>,
    /// The projects added from it, offered before the window reads them.
    added: Vec<String>,
    /// Its mode, by its place in [`MODE_CHOICES`]; `None` until one is chosen, the mode of the
    /// sessions the user starts.
    mode: Option<usize>,
    /// The model it runs on and those it may use for its sessions.
    bot_model: ModelPick,
    sessions_models: ModelList,
    /// The account it runs on, `None` for the default one of its provider.
    account: Option<String>,
    /// The machine chosen, by its name; `None` for this one.
    machine: Option<String>,
    there: ReadThere,
    error: Option<SharedString>,
    _subscriptions: [Subscription; 2],
}

impl Looks for NewBot {
    fn look(&mut self) -> &mut LookChoice {
        &mut self.look
    }
    fn maker(&mut self) -> (&mut LookChoice, &mut Maker) {
        (&mut self.look, &mut self.maker)
    }
    fn others(&self, cx: &App) -> Vec<Look> {
        faces_of(&self.shell, None, cx)
    }
    fn role(&self, cx: &App) -> String {
        self.role.read(cx).value().to_string()
    }
    fn said_picture(&mut self, why: Option<String>, _: &mut Context<Self>) {
        self.error = why.map(SharedString::from);
    }
}

impl NewBot {
    pub fn new(shell: WeakEntity<Shell>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = line_field("for example Ada", window, cx);
        let role = cx.new(|cx| {
            let mut field = TextareaState::new(window, cx)
                .auto_grow(4, 12)
                .placeholder(ROLE_PLACEHOLDER);
            gpui_design_system::follow_theme(&mut field, cx);
            field
        });
        let subscriptions = [
            cx.subscribe_in(&name, window, |this, _, event, _, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    this.create(cx);
                }
            }),
            suggests(&role, cx),
        ];
        Self {
            shell,
            form: Opened::default(),
            name,
            role,
            look: LookChoice::new(),
            maker: Maker::new(),
            scope_all: true,
            scope: Vec::new(),
            added: Vec::new(),
            scope_search: line_field("Add a project…", window, cx),
            mode: None,
            bot_model: ModelPick::default(),
            sessions_models: ModelList::new("new-bot-sessions-model", true),
            account: None,
            machine: None,
            there: ReadThere::default(),
            error: None,
            _subscriptions: subscriptions,
        }
    }

    pub fn is_open(&self) -> bool {
        self.form.is_open()
    }

    pub fn name_field(&self) -> &Entity<InputState> {
        &self.name
    }

    pub fn role_field(&self) -> &Entity<TextareaState> {
        &self.role
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// The machines a bot can be made on: this one (`None`) first, then the user's other runners,
    /// by their names.
    pub fn machines(&self, cx: &App) -> Vec<(Option<String>, String)> {
        let mut machines = vec![(None, "This machine".to_owned())];
        if let Some(shell) = self.shell.upgrade()
            && let Some(read) = shell.read(cx).machines().read(cx).machines()
        {
            machines.extend(
                read.runners()
                    .map(|machine| (Some(machine.name.clone()), machine.name.clone())),
            );
        }
        machines
    }

    /// Chooses the machine named `name` to make the bot on.
    pub fn choose_machine(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.set_machine(Some(name.to_owned()), window, cx);
    }

    /// Its providers are that machine's, and so are its models: none stays chosen.
    fn set_machine(
        &mut self,
        machine: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.machine != machine {
            self.bot_model = ModelPick::default();
            self.no_models(window, cx);
            self.account = None;
        }
        if self.there.on(machine.as_deref())
            && let Some(machine) = &machine
        {
            ask_providers(&self.shell, machine.clone(), cx);
        }
        self.machine = machine;
        cx.notify();
    }

    /// `machine` answered its providers.
    pub fn providers_read(
        &mut self,
        machine: &str,
        answer: Result<&Value, String>,
        cx: &mut Context<Self>,
    ) {
        if self.there.read(machine, answer) {
            cx.notify();
        }
    }

    /// The model it starts on: what is set for new sessions until another is chosen.
    fn bot_model_shown(&self, providers: &crate::providers::Providers) -> ModelPick {
        if self.bot_model != ModelPick::default() {
            return self.bot_model.clone();
        }
        let provider = starts_on(providers);
        let (model, effort) = match &providers.new_session {
            Some((name, model, effort)) if Some(name) == provider.as_ref() => {
                (model.clone(), effort.clone())
            }
            _ => (None, None),
        };
        ModelPick {
            provider,
            model,
            effort,
        }
    }

    /// The model of the bot as it is asked: the recommended one by its name when another is set for
    /// new sessions, which would be taken for one left alone.
    fn bot_model_asked(&self, providers: &crate::providers::Providers) -> ModelPick {
        let mut pick = self.bot_model.clone();
        if let Some(provider) = &pick.provider
            && pick.model.is_none()
            && let Some((name, Some(_), _)) = &providers.new_session
            && name == provider
        {
            let own = providers.get(provider).and_then(|p| p.default_model());
            pick.model = own.map(|model| model.id.clone());
        }
        pick
    }

    /// The machine chosen, by its name; `None` for this one.
    pub fn machine(&self) -> Option<&str> {
        self.machine.as_deref()
    }

    /// The field that adds a project to its scope.
    pub fn scope_search(&self) -> &Entity<InputState> {
        &self.scope_search
    }

    fn set_all(&mut self, all: bool, cx: &mut Context<Self>) {
        self.scope_all = all;
        // Switched off with none chosen, it covers the first project: never none.
        if !all && self.scope.is_empty() {
            let first = self
                .shell
                .upgrade()
                .and_then(|shell| shell.read(cx).project_names().into_iter().next());
            self.scope.extend(first);
        }
        cx.notify();
    }

    fn set_scope(&mut self, projects: Vec<String>, cx: &mut Context<Self>) {
        if let Some(projects) = kept_scope(projects, cx) {
            self.scope = projects;
        }
        cx.notify();
    }

    /// A project that is missing, made over this form, on the machine the bot is made on.
    fn new_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        let added = move |name: String, cx: &mut App| {
            this.update(cx, |this, cx| {
                // While it covers them all, it covers this one.
                if !this.scope_all && !this.scope.contains(&name) {
                    this.scope.push(name.clone());
                }
                this.added.push(name);
                cx.notify();
            })
            .ok();
        };
        let machine = self.machine.clone();
        crate::add_project::asked_from(self.shell.clone(), machine, added, window, cx);
    }

    fn set_mode(&mut self, at: usize, cx: &mut Context<Self>) {
        self.mode = Some(at);
        cx.notify();
    }

    /// Its mode as chosen, else the one a session the user starts is in.
    fn mode_shown(&self, cx: &App) -> usize {
        self.mode.unwrap_or_else(|| {
            let mode = providers_of(&self.shell, cx).new_session_mode;
            MODE_CHOICES
                .iter()
                .position(|(key, _, _)| Some(*key) == mode.as_deref())
                .unwrap_or(1)
        })
    }

    fn set_bot_model(&mut self, model: ModelPick, cx: &mut Context<Self>) {
        // An account is its provider's: another one starts on its default one.
        let providers = self.there.providers(&self.shell, cx);
        if self.bot_model_shown(&providers).provider != model.provider {
            self.account = None;
        }
        self.bot_model = model;
        cx.notify();
    }

    fn set_account(&mut self, account: Option<String>, cx: &mut Context<Self>) {
        self.account = account;
        cx.notify();
    }

    fn sessions_list(&mut self) -> &mut ModelList {
        &mut self.sessions_models
    }

    /// None is chosen for its sessions.
    fn no_models(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let alone = ModelPick::default();
        self.sessions_models
            .open(Some(&[]), false, alone, None, window, cx);
    }

    /// Takes the picture at `path` for the look: what the picker does with the file chosen.
    pub fn take_picture(&mut self, path: &std::path::Path, cx: &mut Context<Self>) {
        self.picked(path.to_owned(), cx);
    }

    pub fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.form.open(());
        self.error = None;
        self.look = LookChoice::new();
        self.machine = None;
        self.there = ReadThere::default();
        self.scope_all = true;
        self.scope.clear();
        self.mode = None;
        self.bot_model = ModelPick::default();
        self.no_models(window, cx);
        self.account = None;
        self.name
            .update(cx, |field, cx| field.set_value("", window, cx));
        self.role
            .update(cx, |field, cx| field.set_value("", window, cx));
        self.opens(cx);
        let focus = self.name.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.form.close();
        self.closes(Self::is_open, cx);
        cx.notify();
    }

    /// Its look a face and its role written, as the user does it: for a capture.
    pub fn make_a_face(&mut self, role: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.look.choose_kind(LookKind::Face);
        self.role
            .update(cx, |field, cx| field.set_value(role.to_owned(), window, cx));
        self.suggest(cx);
        cx.notify();
    }

    /// What `bot.create` is asked, once the name is there.
    pub fn params(&self, cx: &App) -> Result<Value, &'static str> {
        let name = self.name.read(cx).value().trim().to_owned();
        if name.is_empty() {
            return Err("Give the bot a name.");
        }
        let (look, picture) = self.look.params();
        let role = self.role.read(cx).value().to_string();
        let bot_model = self.bot_model_asked(&self.there.providers(&self.shell, cx));
        let mut params = json!({
            "name": name,
            "look": look,
            "role": role,
            "mode": MODE_CHOICES[self.mode_shown(cx)].0,
            "scope": match self.scope_all {
                true => json!("all"),
                false => json!(self.scope),
            },
            "models": {
                "bot": bot_model.model,
                "bot_effort": bot_model.effort,
                "bot_provider": bot_model.provider,
            },
        });
        self.sessions_models
            .put(&mut params["models"], "sessions", cx);
        if let Some(picture) = picture {
            params["picture"] = picture.into();
        }
        Ok(params)
    }

    pub fn create(&mut self, cx: &mut Context<Self>) {
        if !self.form.is_open() || self.form.is_waiting() {
            return;
        }
        // No project to pick (none is registered): said before anything is asked.
        if !self.scope_all && kept_scope(self.scope.clone(), cx).is_none() {
            return;
        }
        match self.params(cx) {
            Err(why) => {
                self.error = Some(why.into());
                cx.notify();
            }
            Ok(params) => {
                let sent = params["look"]["face"].clone();
                let shell = self.shell.clone();
                let machine = self.machine.clone();
                let then = Then::Created {
                    sent,
                    provider: params["models"]["bot_provider"].as_str().map(str::to_owned),
                    account: self.account.clone(),
                    models: params["models"]["sessions_models"].clone(),
                    machine: machine.clone(),
                    asked: self.form.ask(()),
                };
                cx.defer(move |cx| {
                    shell
                        .update(cx, |shell, cx| {
                            shell.ask_bot("bot.create", params, then, machine, cx)
                        })
                        .ok();
                });
                cx.notify();
            }
        }
    }

    /// The daemon answered the `bot.create` that `asked` came from. Whether that opening is still
    /// open: the answer is for no other, whose fields are not lost for it.
    pub fn answered(
        &mut self,
        asked: &For,
        refused: Option<String>,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.form.answered(asked, refused.is_none()) {
            return false;
        }
        match refused {
            Some(why) => self.error = Some(why.into()),
            None => self.closes(Self::is_open, cx),
        }
        cx.notify();
        true
    }
}

impl Render for NewBot {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        let look = match self.maker.drawn {
            true => look_row("new-bot", self, window, cx),
            false => div().into_any_element(),
        };
        let providers = self.there.providers(&self.shell, cx);
        let choices = self
            .shell
            .upgrade()
            .and_then(|shell| shell.read(cx).machines().read(cx).machines().cloned())
            .map(|read| crate::machines::choices(&read))
            .unwrap_or_default();
        let mut offered = self
            .shell
            .upgrade()
            .map(|shell| shell.read(cx).project_names())
            .unwrap_or_default();
        for name in &self.added {
            if !offered.contains(name) {
                offered.push(name.clone());
            }
        }
        // Switched off before the projects were read: the first is ticked once they are.
        if !self.scope_all && self.scope.is_empty() {
            self.scope.extend(offered.first().cloned());
        }
        let machine = (choices.len() > 1).then(|| {
            let chosen = choices
                .iter()
                .position(|choice| choice.name == self.machine)
                .unwrap_or(0);
            let names: Vec<Option<String>> =
                choices.iter().map(|choice| choice.name.clone()).collect();
            let chooses = cx.entity().downgrade();
            section(
                "new-bot-machine-section".into(),
                "Machine",
                "Where it runs, its conversation and its memory with it.",
                vec![crate::machines::machine_choice(
                    "new-bot-machine",
                    "Machine",
                    &choices,
                    chosen,
                    Some(Box::new(move |at, window, cx| {
                        let name = names.get(at).cloned().flatten();
                        chooses
                            .update(cx, |this, cx| this.set_machine(name, window, cx))
                            .ok();
                    })),
                )],
                cx,
            )
        });
        // One under the other: side by side, a model's name would be cut.
        let bot_model = self.bot_model_shown(&providers);
        let to_providers = opens_providers(self.there.shell_of(&self.shell, cx));
        let closes = cx.entity().downgrade();
        let leaves = move |window: &mut Window, cx: &mut App| {
            closes.update(cx, |this, cx| this.close(cx)).ok();
            to_providers(window, cx);
        };
        let see: See = Rc::new(leaves.clone());
        let first = model_field(
            "new-bot-bot-model".into(),
            "Model of the bot",
            &bot_model,
            ModelOffer {
                providers: &providers,
                own: None,
                only: None,
                see: see.clone(),
            },
            Self::set_bot_model,
            Some((self.account.clone(), Self::set_account)),
            cx,
        );
        let models = vec![
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .child(first)
                .child(not_ready("new-bot", &providers, leaves, cx))
                .into_any_element(),
            self.sessions_models.field(
                ModelOffer {
                    providers: &providers,
                    own: bot_model.provider.clone(),
                    only: None,
                    see,
                },
                Self::sessions_list,
                cx,
            ),
        ];
        let sections_of = vec![
            section(
                "new-bot-name-look-section".into(),
                "Name and look",
                "How it shows in the sidebar.",
                vec![
                    Field::new(
                        "new-bot-name-field",
                        "Name",
                        boxed("new-bot-name", Input::new(&self.name), cx),
                    )
                    .into_any_element(),
                    look,
                ],
                cx,
            ),
            section(
                "new-bot-role-section".into(),
                "Role",
                "In your own words.",
                vec![role_field("new-bot", self.role.clone(), cx)],
                cx,
            ),
            section(
                "new-bot-scope-section".into(),
                "Scope",
                "The projects it may act in.",
                vec![scope_fields(
                    "new-bot",
                    self.scope_all,
                    &self.scope,
                    &offered,
                    &self.scope_search,
                    Self::set_all,
                    Self::set_scope,
                    Self::new_project,
                    cx,
                )],
                cx,
            ),
            section(
                "new-bot-mode-section".into(),
                "Mode",
                "Applied to the bot and to the sessions it launches.",
                vec![mode_radios(
                    "new-bot",
                    self.mode_shown(cx),
                    Self::set_mode,
                    cx,
                )],
                cx,
            ),
            section(
                "new-bot-models-section".into(),
                "Models",
                "Left alone, each uses the provider's recommended model.",
                models,
                cx,
            ),
        ];
        crate::dialogs::modal("new-bot-dialog", NEW_BOT, self.form.is_open(), cx)
            .sentence(
                "Someone you talk to: it launches sessions in its scope, follows them and reports \
                 to you.",
            )
            .wide()
            .scroll(&self.maker.scroll)
            .takes_focus()
            .on_close(move |_, cx| {
                this.update(cx, |this, cx| this.close(cx)).ok();
            })
            .child(
                sections(sections_of.into_iter().chain(machine), cx).child(problem_line(
                    "new-bot-error",
                    self.error.clone(),
                    space::SM,
                    cx,
                )),
            )
            .action(
                Button::primary("new-bot-create", "Create")
                    .disabled(self.form.is_waiting())
                    .on_click(cx.listener(|this, _, _, cx| this.create(cx))),
            )
    }
}

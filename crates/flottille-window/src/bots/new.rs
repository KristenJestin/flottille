//! The form that makes a bot ([`form`](super::form)), as New bot opens it: with a face and a name
//! already drawn, and what it holds kept when it is closed, until the application closes.

use std::rc::Rc;

use gpui_design_system::{Button, space};
use gpui_kit::base::input::{InputEvent, InputState, TextareaState};
use gpui_kit::{
    App, Bounds, Context, Entity, Focusable as _, IntoElement, ParentElement, Pixels, Render,
    SharedString, Styled as _, Subscription, WeakEntity, Window, div,
};
use serde_json::{Value, json};

use super::Then;
use super::form::{
    Fields, Form, MODES, ModelPick, Proposes, ReadThere, Runs, See, ask_providers, covers_some,
    names_taken, parts, providers_of, starts_on,
};
use super::look::{LookChoice, LookKind, Looks, faces_of};
use crate::commands::problem_line;
use crate::design;
use crate::face::Look;
use crate::face_maker::{Act, Maker};
use crate::not_ready::opens_providers;
use crate::opening::{For, Opened};
use crate::sentences::say;
use crate::shell::Shell;

const ID: &str = "new-bot";

/// The dialog that makes a bot. Its face and its name are drawn as it opens: an example of what it does
/// pressed, it can be made.
pub struct NewBot {
    shell: WeakEntity<Shell>,
    form: Opened,
    fields: Fields,
    /// What it holds was written or chosen before it was closed: it opens on it again.
    kept: bool,
    /// The machine chosen, by its name; `None` for this one.
    machine: Option<String>,
    there: ReadThere,
    error: Option<SharedString>,
    _enter: Subscription,
}

impl Looks for NewBot {
    fn look(&mut self) -> &mut LookChoice {
        &mut self.fields.look
    }
    fn maker(&mut self) -> (&mut LookChoice, &mut Maker) {
        (&mut self.fields.look, &mut self.fields.maker)
    }
    fn others(&self, cx: &App) -> Vec<Look> {
        faces_of(&self.shell, None, cx)
    }
    fn role(&self, cx: &App) -> String {
        self.fields.role_said(cx)
    }
    fn said_picture(&mut self, why: Option<String>, _: &mut Context<Self>) {
        self.error = why.map(SharedString::from);
    }
    fn surprised(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let taken = names_taken(&self.shell, cx);
        self.fields.draw_name(&taken, window, cx);
    }
}

impl Proposes for NewBot {
    fn reached(&mut self, at: Bounds<Pixels>, cx: &mut Context<Self>) {
        self.act(Act::Show(at), cx);
    }
    fn ask_models(&mut self, sessions: bool, cx: &mut Context<Self>) {
        let then = Then::Proposed {
            bot: None,
            machine: self.machine.clone(),
            sessions,
        };
        super::ask(
            &self.shell,
            "bot.suggest_models",
            json!({}),
            then,
            self.machine.clone(),
            cx,
        );
    }
}

impl Form for NewBot {
    fn fields(&mut self) -> &mut Fields {
        &mut self.fields
    }
    fn shell(&self) -> &WeakEntity<Shell> {
        &self.shell
    }
    fn machine_of(&self) -> Option<String> {
        self.machine.clone()
    }
}

impl NewBot {
    pub fn new(shell: WeakEntity<Shell>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let fields = Fields::new::<Self>(ID, design::maker::PREVIEW, window, cx);
        let enter = cx.subscribe_in(&fields.name, window, |this, _, event, _, cx| {
            if let InputEvent::PressEnter { .. } = event {
                this.create(cx);
            }
        });
        Self {
            shell,
            form: Opened::default(),
            fields,
            kept: false,
            machine: None,
            there: ReadThere::default(),
            error: None,
            _enter: enter,
        }
    }

    pub fn is_open(&self) -> bool {
        self.form.is_open()
    }

    pub fn name_field(&self) -> &Entity<InputState> {
        &self.fields.name
    }

    pub fn role_field(&self) -> &Entity<TextareaState> {
        &self.fields.role
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// The machines a bot can be made on: this one (`None`) first, then the user's other runners,
    /// by their names.
    pub fn machines(&self, cx: &App) -> Vec<(Option<String>, String)> {
        let mut machines = vec![(None, say!("bot_form.runs_on.here").to_owned())];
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
    pub fn choose_machine(&mut self, name: &str, _: &mut Window, cx: &mut Context<Self>) {
        self.set_machine(Some(name.to_owned()), cx);
    }

    /// Its providers are that machine's, and so are its models: none stays chosen.
    fn set_machine(&mut self, machine: Option<String>, cx: &mut Context<Self>) {
        if self.machine != machine {
            self.fields.no_models(cx);
            self.ask_starts(machine.clone(), cx);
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

    /// Asks `machine` what the user chose there for a new bot. One of before knows no such thing.
    fn ask_starts(&self, machine: Option<String>, cx: &mut Context<Self>) {
        let (params, then) = (json!({"usable": true}), Then::Starts(machine.clone()));
        super::ask(&self.shell, "bot.starts", params, then, machine, cx);
    }

    /// `machine` answered what the user chose there for a new bot: it opens on it.
    pub fn starts_read(
        &mut self,
        machine: &Option<String>,
        answer: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if *machine == self.machine {
            self.fields.start_on(&answer["models"], window, cx);
            cx.notify();
        }
    }

    /// `machine` answered the models it proposes.
    pub fn proposed(
        &mut self,
        (machine, sessions): (&Option<String>, bool),
        answer: Result<&Value, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if *machine != self.machine {
            return;
        }
        let providers = self.there.providers(&self.shell, cx);
        let own = self.bot_model_shown(&providers).provider;
        let list = self.fields.list(sessions);
        list.propose(answer, &own.unwrap_or_default(), &providers, window, cx);
        cx.notify();
    }

    /// The model it starts on: what is set for new sessions until another is chosen.
    fn bot_model_shown(&self, providers: &crate::providers::Providers) -> ModelPick {
        if self.fields.bot_model != ModelPick::default() {
            return self.fields.bot_model.clone();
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
        let mut pick = self.fields.bot_model.clone();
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

    /// Its mode as chosen, else the one a session the user starts is in.
    fn mode_shown(&self, cx: &App) -> usize {
        self.fields.mode.unwrap_or_else(|| {
            let mode = providers_of(&self.shell, cx).new_session_mode;
            MODES
                .iter()
                .position(|key| Some(*key) == mode.as_deref())
                .unwrap_or(1)
        })
    }

    fn set_bot_model(&mut self, model: ModelPick, cx: &mut Context<Self>) {
        // An account is its provider's: another one starts on its default one.
        let providers = self.there.providers(&self.shell, cx);
        if self.bot_model_shown(&providers).provider != model.provider {
            self.fields.account = None;
        }
        self.fields.bot_model = model;
        cx.notify();
    }

    /// Takes the picture at `path` for the look: what the picker does with the file chosen.
    pub fn take_picture(&mut self, path: &std::path::Path, cx: &mut Context<Self>) {
        self.picked(path.to_owned(), cx);
    }

    /// Opens it, on what it held when it was closed, else afresh.
    pub fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.kept {
            // The names and the faces of the other bots are the shell's, which opens this form.
            self.empty(window, cx);
            cx.defer_in(window, |this, window, cx| this.draw(window, cx));
        }
        self.form.open(());
        self.error = None;
        self.fields.maker.drawn = true;
        let focus = self.fields.role.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    /// A bot nobody wrote anything of: another face, another name.
    fn start_over(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.empty(window, cx);
        self.draw(window, cx);
    }

    /// Draws its face, and its name unless one was written since.
    fn draw(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.surprise(cx);
        self.surprised(window, cx);
    }

    /// Nothing written, nothing chosen.
    fn empty(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.kept = false;
        self.error = None;
        self.machine = None;
        self.there = ReadThere::default();
        self.fields.no_models(cx);
        self.ask_starts(None, cx);
        let fields = &mut self.fields;
        fields.scope_all = true;
        fields.scope.clear();
        fields.mode = None;
        fields.look = LookChoice::new();
        fields.look.mouth = true;
        fields
            .role
            .update(cx, |field, cx| field.set_value("", window, cx));
        fields
            .name
            .update(cx, |field, cx| field.set_value("", window, cx));
        self.opens(cx);
        cx.notify();
    }

    /// Closes it: what the user wrote or chose is kept, unless it is on its way to be made.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        let touched = self.fields.is_touched(cx) || self.machine.is_some();
        self.kept = touched && !self.form.is_waiting();
        self.form.close();
        self.closes(Self::is_open, cx);
        cx.notify();
    }

    /// Its role written and its face being changed, as the user does it: for a capture.
    pub fn make_a_face(&mut self, role: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.fields.look.choose_kind(LookKind::Face);
        self.fields.maker.unfolded = true;
        self.fields
            .role
            .update(cx, |field, cx| field.set_value(role.to_owned(), window, cx));
        self.suggest(cx);
        cx.notify();
    }

    /// What `bot.create` is asked, once the name is there.
    pub fn params(&self, cx: &App) -> Result<Value, &'static str> {
        let name = self.fields.name_said(cx);
        if name.is_empty() {
            return Err(say!("bot_form.no_name"));
        }
        let (look, picture) = self.fields.look.params();
        let bot_model = self.bot_model_asked(&self.there.providers(&self.shell, cx));
        let mut params = json!({
            "name": name,
            "look": look,
            "role": self.fields.role_said(cx),
            "mode": MODES[self.mode_shown(cx)],
            "scope": self.fields.scope_asked(),
            "models": self.fields.models(&bot_model, cx),
        });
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
        if !covers_some(&self.fields, cx) {
            return;
        }
        match self.params(cx) {
            Err(why) => {
                self.error = Some(why.into());
                cx.notify();
            }
            Ok(params) => {
                let then = Then::Created {
                    sent: params["look"]["face"].clone(),
                    provider: params["models"]["bot_provider"].as_str().map(str::to_owned),
                    account: self.fields.account.clone(),
                    models: params["models"]["sessions_models"].clone(),
                    machine: self.machine.clone(),
                    asked: self.form.ask(()),
                };
                let machine = self.machine.clone();
                super::ask(&self.shell, "bot.create", params, then, machine, cx);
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
            // Closed while it was asked, and refused: what it held is still there to go on with.
            self.kept |= refused.is_some() && !self.form.is_open();
            return false;
        }
        match refused {
            Some(why) => self.error = Some(why.into()),
            None => {
                self.kept = false;
                self.closes(Self::is_open, cx);
            }
        }
        cx.notify();
        true
    }
}

impl Render for NewBot {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        let providers = self.there.providers(&self.shell, cx);
        let choices = self
            .shell
            .upgrade()
            .and_then(|shell| shell.read(cx).machines().read(cx).machines().cloned())
            .map(|read| crate::machines::choices(&read))
            .unwrap_or_default();
        let machine = (choices.len() > 1).then(|| {
            let chosen = choices
                .iter()
                .position(|choice| choice.name == self.machine)
                .unwrap_or(0);
            let names: Vec<Option<String>> =
                choices.iter().map(|choice| choice.name.clone()).collect();
            let chooses = cx.entity().downgrade();
            crate::machines::machine_choice(
                "new-bot-machine",
                say!("bot_form.runs_on.title"),
                &choices,
                chosen,
                Some(Box::new(move |at, _, cx| {
                    let name = names.get(at).cloned().flatten();
                    chooses
                        .update(cx, |this, cx| this.set_machine(name, cx))
                        .ok();
                })),
            )
        });
        let to_providers = opens_providers(self.there.shell_of(&self.shell, cx));
        let closes = cx.entity().downgrade();
        let see: See = Rc::new(move |window, cx| {
            closes.update(cx, |this, cx| this.close(cx)).ok();
            to_providers(window, cx);
        });
        let runs = Runs {
            bot_model: self.bot_model_shown(&providers),
            providers,
            only: None,
            accounts: true,
            see,
            set_model: Self::set_bot_model,
            said: None,
            mode: self.mode_shown(cx),
            machine,
        };
        let body = match self.fields.maker.drawn {
            true => parts(self, runs, window, cx),
            false => Vec::new(),
        };
        let error = problem_line("new-bot-error", self.error.clone(), space::SM, cx);
        let dialog = crate::dialogs::modal(
            "new-bot-dialog",
            say!("bot_form.new"),
            self.form.is_open(),
            cx,
        )
        .wide()
        .crossed()
        .scroll(&self.fields.maker.scroll)
        .takes_focus()
        .on_close(move |_, cx| {
            this.update(cx, |this, cx| this.close(cx)).ok();
        })
        .child(div().flex().flex_col().gap(space::XL).children(body))
        .kept(error);
        // What it holds is of before: one may want a new one.
        let dialog = match self.kept {
            true => dialog.action(
                Button::quiet("new-bot-start-over", say!("bot_form.start_over"))
                    .on_click(cx.listener(|this, _, window, cx| this.start_over(window, cx))),
            ),
            false => dialog,
        };
        dialog.action(
            Button::primary("new-bot-create", say!("bot_form.create"))
                .disabled(self.form.is_waiting())
                .on_click(cx.listener(|this, _, _, cx| this.create(cx))),
        )
    }
}

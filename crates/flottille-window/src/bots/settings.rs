//! The form that changes a bot ([`form`](super::form)), from its page's "⋯" or its row's: with, folded
//! under "More", what only a bot that lives has; and the confirmation of its removal.

use std::rc::Rc;
use std::sync::Arc;

use gpui_design_system::{
    Button, ListCard, ListRow, Listing, Select, SelectOption, Switch, Toast, changing, icon,
    palette, presence, presence_of, space,
};
use gpui_kit::base::input::{InputState, TextareaState};
use gpui_kit::{
    AnyElement, App, Bounds, Context, ElementId, Entity, InteractiveElement, IntoElement,
    ParentElement, Pixels, Render, ScrollAnchor, SharedString, StatefulInteractiveElement as _,
    Styled, TestSupportExt as _, WeakEntity, Window, div, px,
};
use serde_json::{Value, json};

use super::Then;
use super::form::{
    Fields, Form, MODES, ModelPick, Proposes, ReadThere, Runs, See, ask_providers, covers_some,
    moves_to, parts, starts_on,
};
use super::look::{LookChoice, Looks, faces_of};
use crate::a11y::Told as _;
use crate::commands::problem_line;
use crate::design::{self, Scale as _};
use crate::face::{Look, Style};
use crate::face_maker::{Act, Maker};
use crate::machines::shade;
use crate::model::Bot;
use crate::not_ready::opens_providers;
use crate::opening::{For, Opened};
use crate::sentences::{say, say_count};
use crate::settings::card::{folded, line, setting};
use crate::shell::Shell;

const ID: &str = "bot-settings";

/// The settings of a bot being changed, with what it was when they were read: one that is closed with
/// changes is kept until the application closes.
struct Draft {
    /// The bot as its machine said it, which the changes are told from.
    bot: Bot,
    fields: Fields,
    /// What its machine was told of its models then.
    models_had: Value,
    /// The days after which a task that has not moved wakes the bot.
    stale_days: u32,
    /// The size of its context, in tokens, past which it compacts at rest.
    ceiling: u64,
    /// It is set apart from the user's other bots.
    apart: bool,
    /// The bot as it is now, once it was changed elsewhere since.
    newer: Option<Bot>,
    /// It was saved: nothing of it is a change any more.
    saved: bool,
}

/// A bot's settings. Filled from `bot.show` on the bot's machine, and only what changed is sent.
pub struct BotSettings {
    shell: WeakEntity<Shell>,
    /// The settings open, or the last that were, which fade out.
    now: Option<Draft>,
    /// Those of other bots, closed with changes not saved.
    kept: Vec<Draft>,
    /// The bot whose removal is asked.
    removing: Option<Bot>,
    /// Which opening of its two dialogs is open: what an answer is told from another's by, which
    /// comes once they closed and another bot's opened, or the same one's again.
    form: Opened,
    error: Option<SharedString>,
    /// "More" is unfolded.
    more: bool,
    /// The providers of its machine.
    there: ReadThere,
    /// The bot whose settings are asked for its account, and where it is in the dialog: it opens
    /// there.
    leads_to_account: Option<String>,
    account_at: ScrollAnchor,
    /// The routines it owns, read from its machine once the dialog opened.
    routines: Vec<crate::routines::Routine>,
    routine_rows: Listing<()>,
    /// What [`Looks`] and [`Form`] are given while no settings are open.
    none: Fields,
}

/// The days a task may go without movement, as the select offers them: a short list, not every
/// day up to the most.
const STALE_DAYS: [u32; 7] = [1, 2, 3, 5, 7, 14, 30];

/// The days the select offers: the short list, and `kept` in its place when it is another (a
/// value set elsewhere is shown as itself).
fn stale_days_offered(kept: u32) -> Vec<u32> {
    let mut offered = STALE_DAYS.to_vec();
    if !offered.contains(&kept) {
        offered.push(kept);
        offered.sort_unstable();
    }
    offered
}

/// The ceilings the select offers, in tokens: a short list, from the smallest the daemon takes.
const CEILINGS: [u64; 6] = [20_000, 60_000, 80_000, 120_000, 200_000, 400_000];

/// The ceilings the select offers: the short list, and `kept` in its place when it is another.
fn ceilings_offered(kept: u64) -> Vec<u64> {
    let mut offered = CEILINGS.to_vec();
    if !offered.contains(&kept) {
        offered.push(kept);
        offered.sort_unstable();
    }
    offered
}

/// What a form changes of a bot: two of the same are told apart by nothing it shows.
fn settings_of(bot: &Bot) -> impl PartialEq + use<> {
    let scope = bot.scope.clone().map(|mut scope| {
        scope.sort();
        scope
    });
    (
        (bot.name.clone(), bot.role.clone(), bot.look.clone()),
        (bot.mode.clone(), scope, bot.account.clone()),
        (bot.stale_days, bot.ceiling, bot.apart),
        (
            ModelPick::of_bot(bot),
            ModelPick::of_sessions(bot),
            ModelPick::of_helpers(bot),
        ),
        (
            bot.sessions_models.clone(),
            bot.helpers_models.clone(),
            bot.helpers_as_sessions,
        ),
    )
}

impl Draft {
    /// The settings of `bot`, as its machine says them, and the projects of that machine.
    fn new(
        bot: Bot,
        projects: Vec<String>,
        window: &mut Window,
        cx: &mut Context<BotSettings>,
    ) -> Self {
        let mut fields = Fields::new::<BotSettings>(ID, design::maker::PREVIEW_CHANGED, window, cx);
        fields.name.update(cx, |field, cx| {
            field.set_value(bot.name.clone(), window, cx)
        });
        fields.role.update(cx, |field, cx| {
            field.set_value(bot.role.clone(), window, cx)
        });
        fields.look = LookChoice::of_bot(&bot);
        fields.mode = MODES.iter().position(|key| *key == bot.mode).or(Some(1));
        fields.account = bot.account.clone();
        fields.scope_all = bot.scope.is_none();
        fields.scope = bot.scope.clone().unwrap_or_default();
        fields.more_projects = projects;
        for project in &fields.scope {
            if !fields.more_projects.contains(project) {
                fields.more_projects.push(project.clone());
            }
        }
        fields.bot_model = ModelPick::of_bot(&bot);
        let own = bot.bot_provider.as_deref();
        let sessions = ModelPick::of_sessions(&bot);
        fields.sessions_models.open(
            bot.sessions_models.as_deref(),
            false,
            sessions,
            own,
            window,
            cx,
        );
        // What a machine of before runs them on while they follow its sessions is no choice.
        let alone = match bot.helpers_as_sessions {
            true => ModelPick::default(),
            false => ModelPick::of_helpers(&bot),
        };
        fields.helpers_models.open(
            bot.helpers_models.as_deref(),
            bot.helpers_as_sessions,
            alone,
            own,
            window,
            cx,
        );
        Self {
            models_had: fields.models(&fields.bot_model, cx),
            stale_days: bot.stale_days,
            ceiling: bot.ceiling,
            apart: bot.apart,
            newer: None,
            saved: false,
            fields,
            bot,
        }
    }

    /// Whether it is of `bot`, wherever it runs.
    fn is_of(&self, bot: &Bot) -> bool {
        (&self.bot.id, &self.bot.machine) == (&bot.id, &bot.machine)
    }

    /// Takes the bot as its machine says it now: changed elsewhere since, it is said.
    fn said_now(&mut self, bot: Bot) {
        let same = settings_of(&bot) == settings_of(&self.bot);
        match same {
            true => (self.bot, self.newer) = (bot, None),
            false => self.newer = Some(bot),
        }
    }

    /// What `bot.set` is asked: what differs from what the bot had, nothing else, so that its
    /// process is let go only for a new role.
    fn changes(&self, cx: &App) -> serde_json::Map<String, Value> {
        let (bot, fields) = (&self.bot, &self.fields);
        let mut changes = serde_json::Map::new();
        if self.saved {
            return changes;
        }
        let name = fields.name_said(cx);
        if name != bot.name {
            changes.insert("name".into(), name.into());
        }
        let role = fields.role_said(cx);
        if role != bot.role {
            changes.insert("role".into(), role.into());
        }
        let mode = MODES[fields.mode.unwrap_or(1)];
        if mode != bot.mode {
            changes.insert("mode".into(), mode.into());
        }
        let models = fields.models(&fields.bot_model, cx);
        if models != self.models_had {
            changes.insert("models".into(), models);
        }
        if self.stale_days != bot.stale_days {
            changes.insert("stale_days".into(), self.stale_days.into());
        }
        if self.ceiling != bot.ceiling {
            changes.insert("ceiling".into(), self.ceiling.into());
        }
        if self.apart != bot.apart {
            changes.insert("apart".into(), self.apart.into());
        }
        // The account named for the provider it leaves goes with it, unsaid.
        let had = (fields.bot_model.provider == bot.bot_provider)
            .then(|| bot.account.clone())
            .flatten();
        if fields.account != had {
            changes.insert("account".into(), json!(fields.account));
        }
        // The scope, as a set: the order of its projects changes nothing.
        let sorted = |scope: Option<Vec<String>>| {
            scope.map(|mut scope| {
                scope.sort();
                scope
            })
        };
        let wanted = (!fields.scope_all).then(|| fields.scope.clone());
        if sorted(wanted) != sorted(bot.scope.clone()) {
            changes.insert("scope".into(), fields.scope_asked());
        }
        // A picture already there stays unless a colour, an icon or another picture is chosen.
        if !fields.look.keeps_its_picture() {
            let (mut look, picture) = fields.look.params();
            let had = LookChoice::of(&bot.look).params().0;
            if had != look || picture.is_some() {
                // What changed is said alone, so that nothing changed elsewhere meanwhile is taken
                // back, and a name of a later version, which draws nothing here, is kept. A machine
                // of before is told the head, the colour and the mouth whatever changed.
                if let (Some(face), Some(had)) = (
                    look.get_mut("face").and_then(Value::as_object_mut),
                    had.get("face"),
                ) {
                    // What was taken off is said: left out, it would be kept.
                    let plain = Style::default();
                    for key in had.as_object().into_iter().flat_map(|had| had.keys()) {
                        if let (false, Some(none)) = (face.contains_key(key), plain.worn(key)) {
                            face.insert(key.clone(), none.into());
                        }
                    }
                    let whole =
                        |key: &str| !bot.takes_parts && ["head", "colour", "mouth"].contains(&key);
                    face.retain(|key, name| whole(key) || had[key] != *name);
                    if bot.takes_parts {
                        // No mouth is said, and one that did not change is null: left out beside a
                        // head and a colour, it would be none.
                        if had["mouth"].as_bool().unwrap_or(false) != fields.look.mouth {
                            face.insert("mouth".to_owned(), fields.look.mouth.into());
                        } else if face.contains_key("head") && face.contains_key("colour") {
                            face.insert("mouth".to_owned(), Value::Null);
                        }
                    }
                }
                changes.insert("look".into(), look);
                if let Some(picture) = picture {
                    changes.insert("picture".into(), picture.into());
                }
            }
        }
        changes
    }
}

impl Looks for BotSettings {
    fn look(&mut self) -> &mut LookChoice {
        &mut self.fields().look
    }
    fn maker(&mut self) -> (&mut LookChoice, &mut Maker) {
        let fields = self.fields();
        (&mut fields.look, &mut fields.maker)
    }
    fn others(&self, cx: &App) -> Vec<Look> {
        faces_of(&self.shell, self.now.as_ref().map(|now| &now.bot), cx)
    }
    fn role(&self, cx: &App) -> String {
        self.held().role_said(cx)
    }
    fn said_picture(&mut self, why: Option<String>, _: &mut Context<Self>) {
        self.error = why.map(SharedString::from);
    }
}

impl Proposes for BotSettings {
    fn reached(&mut self, at: Bounds<Pixels>, cx: &mut Context<Self>) {
        self.act(Act::Show(at), cx);
    }
    fn ask_models(&mut self, sessions: bool, cx: &mut Context<Self>) {
        let Some(now) = &self.now else { return };
        let (bot, machine) = (now.bot.id.clone(), now.bot.machine.clone());
        let then = Then::Proposed {
            bot: Some(bot.clone()),
            machine: machine.clone(),
            sessions,
        };
        let params = json!({ "bot": bot });
        super::ask(&self.shell, "bot.suggest_models", params, then, machine, cx);
    }
}

impl Form for BotSettings {
    fn fields(&mut self) -> &mut Fields {
        match &mut self.now {
            Some(now) => &mut now.fields,
            None => &mut self.none,
        }
    }
    fn shell(&self) -> &WeakEntity<Shell> {
        &self.shell
    }
    fn machine_of(&self) -> Option<String> {
        self.now.as_ref().and_then(|now| now.bot.machine.clone())
    }
}

impl BotSettings {
    pub fn new(shell: WeakEntity<Shell>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let none = Fields::new::<Self>(ID, design::maker::PREVIEW_CHANGED, window, cx);
        Self {
            shell,
            now: None,
            kept: Vec::new(),
            removing: None,
            form: Opened::default(),
            error: None,
            more: false,
            there: ReadThere::default(),
            leads_to_account: None,
            account_at: ScrollAnchor::for_handle(none.maker.scroll.clone()),
            routines: Vec::new(),
            routine_rows: Listing::default(),
            none,
        }
    }

    fn held(&self) -> &Fields {
        self.now.as_ref().map_or(&self.none, |now| &now.fields)
    }

    pub fn is_open(&self) -> bool {
        self.form.is_open() && self.removing.is_none()
    }

    /// Whether one of its two dialogs is open: the settings, or the removal's confirmation.
    pub fn is_shown(&self) -> bool {
        self.form.is_open()
    }

    /// The bot whose settings are open.
    fn bot(&self) -> Option<&Bot> {
        self.now
            .as_ref()
            .filter(|_| self.is_open())
            .map(|now| &now.bot)
    }

    /// The id of the bot whose settings are open.
    pub fn bot_id(&self) -> Option<&str> {
        self.bot().map(|bot| bot.id.as_str())
    }

    /// Takes what `routine.list` answered on the bot's machine: the routines it owns.
    pub fn set_routines(&mut self, listed: &Value, cx: &mut Context<Self>) {
        let Some(bot) = self.bot().map(|bot| bot.id.clone()) else {
            return;
        };
        self.routines = listed["routines"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|routine| routine["bot"]["id"] == bot.as_str())
            .filter_map(crate::routines::Routine::of)
            .collect();
        cx.notify();
    }

    /// The scope as the dialog says it: `None` for all projects, else the projects chosen.
    pub fn chosen_scope(&self) -> Option<Vec<String>> {
        let fields = self.held();
        (!fields.scope_all).then(|| fields.scope.clone())
    }

    /// The settings of `bot`, opened next, open on its account.
    pub fn lead_to_account(&mut self, bot: &str) {
        self.leads_to_account = Some(bot.to_owned());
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

    /// The machine of the bot `bot` answered the models it proposes.
    pub fn proposed(
        &mut self,
        (bot, machine, sessions): (&str, &Option<String>, bool),
        answer: Result<&Value, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let providers = self.there.providers(&self.shell, cx);
        let now = self.now.as_mut();
        let Some(now) = now.filter(|now| now.bot.id == bot && now.bot.machine == *machine) else {
            return;
        };
        let own = now.fields.bot_model.provider.clone().unwrap_or_default();
        let list = now.fields.list(sessions);
        list.propose(answer, &own, &providers, window, cx);
        cx.notify();
    }

    /// Whether its machine lets its account be chosen: one of before says none.
    fn chooses_account(&self) -> bool {
        self.now.as_ref().map(|now| &now.bot).is_some_and(|bot| {
            !bot.accounts.is_empty() || bot.accounts_on.values().any(|on| !on.is_empty())
        })
    }

    /// What the change chosen does, while it differs from what the bot runs on.
    fn change_said(&self, providers: &crate::providers::Providers) -> Option<SharedString> {
        let bot = &self.now.as_ref()?.bot;
        let runs = bot.runs_on.as_ref()?;
        let pick = &self.held().bot_model;
        let provider = pick.provider.as_ref()?;
        let known = providers.get(provider);
        if *provider != runs.provider {
            let title = known.map_or(provider.as_str(), |known| known.title.as_str());
            return Some(moves_to(title).into());
        }
        if self.held().account != bot.account {
            return Some(say!("models.account.taken_next").into());
        }
        // Each by the model it stands for: one left alone is the recommended one.
        let model = match &pick.model {
            Some(model) => known
                .and_then(|known| known.model(model))
                .map_or_else(|| Some(model.clone()), |known| Some(known.id.clone())),
            None => known.and_then(|known| Some(known.default_model()?.id.clone())),
        };
        let (Some(model), Some(on)) = (model, &runs.model) else {
            // What one of them stands for is not known: what is chosen is a change, or not.
            return (*pick != ModelPick::of_bot(bot)).then(|| say!("bot_form.taken_next").into());
        };
        let effort = pick.effort.clone().or_else(|| {
            known
                .and_then(|known| known.model(&model))
                .and_then(|model| model.default_effort.clone())
        });
        let differs = |chosen: &Option<String>, on: &Option<String>| {
            chosen.is_some() && on.is_some() && chosen != on
        };
        (model != *on || differs(&effort, &runs.effort)).then(|| say!("bot_form.taken_next").into())
    }

    /// The providers its models are chosen from, with the account it is on when its machine no longer
    /// has it.
    fn providers_offered(&self, cx: &App) -> crate::providers::Providers {
        let mut providers = self.there.providers(&self.shell, cx);
        let kept = self
            .now
            .as_ref()
            .map(|now| &now.bot)
            .and_then(|bot| bot.account.clone());
        let its = self
            .now
            .as_ref()
            .map(|now| &now.bot)
            .and_then(|bot| bot.bot_provider.clone());
        let its = providers
            .list
            .iter_mut()
            .find(|p| Some(&p.name) == its.as_ref());
        if let (Some(kept), Some(accounts)) = (kept, its.and_then(|its| its.accounts.as_mut()))
            && !accounts.iter().any(|one| one.name == kept)
        {
            accounts.push(crate::accounts::Account::removed(kept));
        }
        providers
    }

    fn set_bot_model(&mut self, model: ModelPick, cx: &mut Context<Self>) {
        let Some(now) = &mut self.now else { return };
        // An account is its provider's: another one starts on its active one.
        if model.provider != now.fields.bot_model.provider {
            let back = now.bot.bot_provider == model.provider;
            now.fields.account = now.bot.account.clone().filter(|_| back);
        }
        now.fields.bot_model = model;
        cx.notify();
    }

    /// Shows `picture` as the bot's own in the look's preview, while its look is one.
    pub fn show_picture(&mut self, picture: Option<Arc<gpui_kit::Image>>, cx: &mut Context<Self>) {
        let look = self.look();
        // One chosen since stays.
        if look.has_picture && look.picture.is_none() {
            look.image = picture;
            cx.notify();
        }
    }

    pub fn is_removing(&self) -> bool {
        self.form.is_open() && self.removing.is_some()
    }

    pub fn name_field(&self) -> &Entity<InputState> {
        &self.held().name
    }

    pub fn role_field(&self) -> &Entity<TextareaState> {
        &self.held().role
    }

    /// The projects of the bot's machine, and those its scope names.
    pub fn projects(&self) -> &[String] {
        &self.held().more_projects
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Takes the picture at `path` for the look.
    pub fn take_picture(&mut self, path: &std::path::Path, cx: &mut Context<Self>) {
        self.picked(path.to_owned(), cx);
    }

    /// Opens the settings of `bot`, as its machine said it with its projects: on what was being changed
    /// when they were closed, else on what it has.
    pub fn open(
        &mut self,
        bot: Bot,
        projects: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(was) = self.now.take()
            && !was.changes(cx).is_empty()
        {
            self.kept.push(was);
        }
        let kept = self.kept.iter().position(|kept| kept.is_of(&bot));
        if self.there.on(bot.machine.as_deref())
            && let Some(machine) = &bot.machine
        {
            ask_providers(&self.shell, machine.clone(), cx);
        }
        let leads = self.leads_to_account.take().as_ref() == Some(&bot.id);
        let leads = leads && !bot.accounts.is_empty();
        self.now = Some(match kept {
            Some(at) => {
                let mut kept = self.kept.remove(at);
                kept.said_now(bot);
                kept
            }
            None => Draft::new(bot, projects, window, cx),
        });
        // Its routines are read from its machine now: their rows unfold as they come.
        self.routines.clear();
        self.routine_rows = Listing::default();
        self.error = None;
        self.more = false;
        self.removing = None;
        self.form.open(());
        self.opens(cx);
        self.account_at = ScrollAnchor::for_handle(self.fields().maker.scroll.clone());
        if leads {
            // Where it is is known once the dialog was drawn.
            let (at, this) = (self.account_at.clone(), cx.entity().downgrade());
            window.on_next_frame(move |window, _| {
                window.on_next_frame(move |window, cx| {
                    at.scroll_to(window, cx);
                    window.on_next_frame(move |_, cx| {
                        this.update(cx, |_, cx| cx.notify()).ok();
                    });
                });
            });
        }
        cx.notify();
    }

    /// The machine of `bot` says it as it is now, while its settings may be open: changed elsewhere, it
    /// is said, what is being changed left as it is.
    pub fn said_now(&mut self, bot: Bot, cx: &mut Context<Self>) {
        // What is being saved from here is no change of elsewhere.
        if !self.is_open() || self.form.is_waiting() {
            return;
        }
        if let Some(now) = self.now.as_mut().filter(|now| now.is_of(&bot)) {
            now.said_now(bot);
            cx.notify();
        }
    }

    /// Reads the bot again: what it is now, in the place of what was being changed.
    fn read_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(now) = self.now.take() else { return };
        let image = now.fields.look.image.clone();
        let bot = now.newer.unwrap_or(now.bot);
        self.now = Some(Draft::new(bot, now.fields.more_projects, window, cx));
        self.error = None;
        self.opens(cx);
        self.show_picture(image, cx);
        cx.notify();
    }

    /// Opens the confirmation of removing `bot`.
    pub fn open_removal(&mut self, bot: Bot, cx: &mut Context<Self>) {
        self.removing = Some(bot);
        self.error = None;
        self.form.open(());
        cx.notify();
    }

    /// Closes it. What was being changed is kept, and said with the way back to it.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        if self.is_open()
            && !self.form.is_waiting()
            && let Some(now) = &self.now
            && !now.changes(cx).is_empty()
        {
            let (shell, id) = (self.shell.clone(), now.bot.id.clone());
            let said = say!("bot_form.not_saved", name = now.bot.name);
            let toast = Toast::notice(said)
                .keyed(format!("bot-not-saved-{id}"))
                .action(say!("bot_form.go_on"), move |window, cx| {
                    shell
                        .update(cx, |shell, cx| shell.open_bot_settings(&id, window, cx))
                        .ok();
                });
            gpui_design_system::toast(toast, cx);
        }
        self.form.close();
        self.closes(Self::is_open, cx);
        cx.notify();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        if self.form.is_waiting() || !covers_some(self.held(), cx) {
            return;
        }
        let Some(now) = &self.now else { return };
        let bot = now.bot.clone();
        let mut params = Value::Object(now.changes(cx));
        params["bot"] = bot.id.clone().into();
        let sent = params["look"]["face"].clone();
        let then = Then::Set(bot.id, sent, self.form.ask(()));
        super::ask(&self.shell, "bot.set", params, then, bot.machine, cx);
        cx.notify();
    }

    fn remove(&mut self, cx: &mut Context<Self>) {
        let Some(bot) = self.removing.clone() else {
            return;
        };
        let (shell, asked) = (self.shell.clone(), self.form.ask(()));
        cx.defer(move |cx| {
            shell
                .update(cx, |shell, cx| shell.remove_bot(&bot, asked, cx))
                .ok();
        });
        cx.notify();
    }

    /// The bot `id` is saved since its settings closed, or gone: nothing of what was being changed of it
    /// is kept.
    pub fn forget(&mut self, id: &str) {
        self.kept.retain(|kept| kept.bot.id != id);
        if !self.is_open() && self.now.as_ref().is_some_and(|now| now.bot.id == id) {
            self.now = None;
        }
    }

    /// The daemon answered the set or the removal that `asked` came from. Whether that opening is
    /// still open: the answer is for no other, whose changes are not lost for it.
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
            None => {
                // Saved: it fades out as it is, and is read afresh the next time.
                if self.removing.is_none()
                    && let Some(now) = &mut self.now
                {
                    now.saved = true;
                }
                self.closes(Self::is_open, cx);
            }
        }
        cx.notify();
        true
    }

    /// The parts only a bot that lives has, folded.
    fn more_part(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(now) = &self.now else {
            return div().into_any_element();
        };
        let select = |id: &'static str, options: Vec<(String, String)>, chosen: usize| {
            let options = options.into_iter();
            let options = options.map(|(key, said)| SelectOption::new(key, said));
            Select::new(id, options, chosen).width(design::WIDE_SELECT)
        };
        let offered = stale_days_offered(now.stale_days);
        let chosen = offered.iter().position(|days| *days == now.stale_days);
        let said = offered.iter().map(|days| {
            let said = say_count!("bot_form.more.days", u64::from(*days));
            (days.to_string(), said)
        });
        let days_of = cx.entity().downgrade();
        let days = select(
            "bot-settings-stale-days",
            said.collect(),
            chosen.unwrap_or_default(),
        )
        .on_choose(move |at, _, cx| {
            let days = offered[at];
            days_of
                .update(cx, |this, cx| {
                    if let Some(now) = &mut this.now {
                        now.stale_days = days;
                    }
                    cx.notify();
                })
                .ok();
        });
        let ceilings = ceilings_offered(now.ceiling);
        let chosen = ceilings.iter().position(|tokens| *tokens == now.ceiling);
        let said = ceilings.iter().map(|tokens| {
            let count = crate::settings::grouped(*tokens as usize);
            (
                tokens.to_string(),
                say!("bot_form.more.tokens", count = count),
            )
        });
        let ceiling_of = cx.entity().downgrade();
        let ceiling = select(
            "bot-settings-ceiling",
            said.collect(),
            chosen.unwrap_or_default(),
        )
        .on_choose(move |at, _, cx| {
            let tokens = ceilings[at];
            ceiling_of
                .update(cx, |this, cx| {
                    if let Some(now) = &mut this.now {
                        now.ceiling = tokens;
                    }
                    cx.notify();
                })
                .ok();
        });
        let talks_of = cx.entity().downgrade();
        let talks = Switch::new(
            "bot-settings-talks",
            !now.apart,
            say!("bot_form.more.talks"),
        )
        .hint(say!("bot_form.more.talks_line"))
        .on_click(move |_, _, cx| {
            talks_of
                .update(cx, |this, cx| {
                    if let Some(now) = &mut this.now {
                        now.apart = !now.apart;
                    }
                    cx.notify();
                })
                .ok();
        });
        let machine = self.machine_said(cx);
        let routines = routines_field(self, cx);
        let p = palette(cx);
        let rule = || div().border_t_1().border_color(p.line);
        let body = div()
            .flex()
            .flex_col()
            .child(line().child(talks))
            .child(rule().child(setting(
                "bot-settings-stale-days-field",
                say!("bot_form.more.stuck"),
                Some(say!("bot_form.more.stuck_line").into()),
                days,
                cx,
            )))
            .child(rule().child(setting(
                "bot-settings-ceiling-field",
                say!("bot_form.more.sums_up"),
                Some(say!("bot_form.more.sums_up_line").into()),
                ceiling,
                cx,
            )))
            .child(rule().child(setting(
                "bot-settings-routines-line",
                say!("bot_form.more.routines"),
                Some(say!("bot_form.more.routines_line").into()),
                div(),
                cx,
            )))
            .child(routines)
            .child(rule().mt(space::SM).child(setting(
                "bot-settings-machine-field",
                say!("bot_form.runs_on.title"),
                Some(say!("bot_form.runs_on.sentence").into()),
                machine,
                cx,
            )));
        let folds = cx.entity().downgrade();
        folded(
            "bot-settings-more",
            say!("bot_form.more.title"),
            self.more,
            body,
            move |open, _, cx| {
                folds
                    .update(cx, |this, cx| {
                        this.more = open;
                        cx.notify();
                    })
                    .ok();
            },
            window,
            cx,
        )
    }

    /// Its machine, which it never leaves: said, not chosen, its icon in its colour as the picker draws
    /// it.
    fn machine_said(&self, cx: &App) -> AnyElement {
        let choices = self
            .shell
            .upgrade()
            .and_then(|shell| shell.read(cx).machines().read(cx).machines().cloned())
            .map(|read| crate::machines::choices(&read))
            .unwrap_or_default();
        let its = self.machine_of();
        let shown = choices
            .iter()
            .find(|choice| choice.name == its)
            .cloned()
            .unwrap_or_else(|| crate::machines::Choice {
                name: its.clone(),
                title: its.unwrap_or_else(|| say!("bot_form.runs_on.here").to_owned()),
                role: None,
                state: String::new(),
                icon: "desktop".to_owned(),
                colour: "grey".to_owned(),
                online: true,
            });
        let tint = shade(&shown.colour);
        #[cfg(feature = "test-support")]
        crate::face::seen::note_colour(
            &ElementId::Name("bot-settings-machine-leading".into()),
            tint,
        );
        div()
            .id("bot-settings-machine")
            .reads(shown.title.clone())
            .flex()
            .items_center()
            .gap(space::SM)
            .child(
                icon(crate::glyphs::device(&shown.icon))
                    .size(px(16.))
                    .text_color(tint),
            )
            .child(div().text_interface().child(shown.title.clone()))
            .child(
                div()
                    .text_detail()
                    .text_color(palette(cx).mute)
                    .child(shown.detail()),
            )
            .test_support()
            .into_any_element()
    }

    /// That the bot was changed elsewhere meanwhile, and the way to read it again.
    fn elsewhere(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let newer = self.now.as_ref().is_some_and(|now| now.newer.is_some());
        let (p, said) = (palette(cx), say!("bot_form.elsewhere"));
        presence(
            "bot-settings-elsewhere-block",
            newer,
            div()
                .py(space::SM)
                .flex()
                .items_center()
                .gap(space::MD)
                .child(
                    div()
                        .id("bot-settings-elsewhere")
                        .reads(said)
                        .flex_1()
                        .min_w_0()
                        .text_detail()
                        .text_color(p.mute)
                        .child(said)
                        .test_support(),
                )
                .child(
                    Button::secondary("bot-settings-read-again", say!("bot_form.read_again"))
                        .on_click(cx.listener(|this, _, window, cx| this.read_again(window, cx))),
                ),
        )
    }

    /// What its parts are drawn from.
    fn runs(&self, cx: &mut Context<Self>) -> Runs<Self> {
        let providers = self.providers_offered(cx);
        let fields = self.held();
        // A machine of before says no provider of a bot, and takes none.
        let before = (self.now.as_ref())
            .filter(|now| now.bot.bot_provider.is_none())
            .and_then(|_| starts_on(&providers));
        let to_providers = opens_providers(self.there.shell_of(&self.shell, cx));
        let dialog = cx.entity().downgrade();
        let see: See = Rc::new(move |window, cx| {
            dialog.update(cx, |this, cx| this.close(cx)).ok();
            to_providers(window, cx);
        });
        let ink = palette(cx).mute;
        // What the change does, under the choice, only while there is one.
        let said = presence_of(
            "bot-settings-change-block",
            self.change_said(&providers),
            move |said| {
                changing("bot-settings-change-text", said, move |said| {
                    div()
                        .id("bot-settings-change")
                        .reads(said.clone())
                        .text_detail()
                        .text_color(ink)
                        .child(said)
                        .test_support()
                        .into_any_element()
                })
                .into_any_element()
            },
        )
        .space(space::SM);
        Runs {
            bot_model: fields.bot_model.clone(),
            only: before,
            accounts: self.chooses_account(),
            see,
            set_model: Self::set_bot_model,
            said: Some(said.into_any_element()),
            mode: fields.mode.unwrap_or(1),
            machine: None,
            providers,
        }
    }
}

/// The routines the bot owns (`docs/bots.md`, "Its routines"): one row each, its name, its
/// schedule or event and its last result, unfolding and fading in as it is read, opening the
/// routine's page; a quiet sentence while it owns none.
fn routines_field(this: &mut BotSettings, cx: &mut Context<BotSettings>) -> AnyElement {
    let (now, reduce) = (cx.background_executor().now(), cx.reduce_motion());
    let routines = this.routines.clone();
    this.routine_rows
        .sync(routines.iter().map(|r| (r.id.clone(), ())), now, reduce);
    let drawn: Vec<_> = this
        .routine_rows
        .rows()
        .map(|row| (row.key.to_owned(), row.placement))
        .collect();
    let p = palette(cx);
    let mut card = ListCard::new("bot-settings-routines");
    for (key, placement) in drawn {
        let Some(routine) = routines.iter().find(|r| r.id == key) else {
            continue;
        };
        let row_id = format!("bot-routine-{}", routine.name);
        let last = match &routine.last {
            Some(last) => format!(
                "{} · {}",
                crate::session::said_at(last.started_at),
                last.said()
            ),
            None => say!("bot_form.more.not_run").to_owned(),
        };
        let meta = div()
            .id(ElementId::Name(format!("{row_id}-meta").into()))
            .reads(SharedString::from(last.clone()))
            .mono_small()
            .text_color(p.faint)
            .whitespace_nowrap()
            .overflow_hidden()
            .text_ellipsis()
            .child(SharedString::from(last))
            .test_support();
        let (shell, closes) = (this.shell.clone(), cx.entity().downgrade());
        let (project, id) = (routine.project.clone(), routine.id.clone());
        let row = ListRow::new(ElementId::Name(row_id.into()), routine.name.clone())
            .line(routine.trigger())
            .trailing(meta)
            .on_click(move |_, window, cx| {
                closes.update(cx, |this, cx| this.close(cx)).ok();
                shell
                    .update(cx, |shell, cx| {
                        shell.open_routine(&project, &id, window, cx)
                    })
                    .ok();
            });
        card = card.item(
            ElementId::Name(format!("bot-routine-item-{}", routine.name).into()),
            placement,
            row,
        );
    }
    let none = div()
        .id("bot-settings-routines-none")
        .text_detail()
        .text_color(p.mute)
        .reads(say!("bot_form.more.no_routine"))
        .child(say!("bot_form.more.no_routine"))
        .test_support();
    div()
        .id("bot-settings-routines-field")
        .reads(say!("bot_form.more.routines"))
        .flex()
        .flex_col()
        .child(presence(
            "bot-settings-routines-none-block",
            routines.is_empty(),
            none,
        ))
        .child(presence(
            "bot-settings-routines-block",
            !routines.is_empty(),
            card,
        ))
        .test_support()
        .into_any_element()
}

impl Render for BotSettings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (closes, undoes) = (cx.entity().downgrade(), cx.entity().downgrade());
        let named = |bot: Option<&Bot>| bot.map(|bot| bot.name.clone()).unwrap_or_default();
        let name = named(self.now.as_ref().map(|now| &now.bot));
        let mut body = Vec::new();
        if self.held().maker.drawn && self.now.is_some() {
            let runs = self.runs(cx);
            body = parts(self, runs, window, cx);
            // The last of the parts is its models': the bar of a usage limit leads there.
            if let Some(models) = body.pop() {
                body.push(
                    div()
                        .id("bot-settings-models-line")
                        .anchor_scroll(Some(self.account_at.clone()))
                        .child(models)
                        .into_any_element(),
                );
            }
            body.push(self.more_part(window, cx));
        }
        let changed = (self.now.as_ref()).is_some_and(|now| !now.changes(cx).is_empty());
        let settings = crate::dialogs::modal(
            "bot-settings",
            say!("bot_form.settings", name = name),
            self.is_open(),
            cx,
        )
        .sentence(say!("bot_form.settings_line"))
        .wide()
        .crossed()
        .scroll(&self.held().maker.scroll)
        .takes_focus()
        .on_close(move |_, cx| {
            closes.update(cx, |this, cx| this.close(cx)).ok();
        })
        .child(div().flex().flex_col().gap(space::XL).children(body))
        .kept(self.elsewhere(cx))
        .kept(problem_line(
            "bot-settings-error",
            self.error.clone().filter(|_| self.removing.is_none()),
            space::SM,
            cx,
        ))
        .action(
            Button::quiet("bot-settings-undo", say!("bot_form.undo"))
                .disabled(!changed || self.form.is_waiting())
                .on_click(move |_, window, cx| {
                    undoes
                        .update(cx, |this, cx| this.read_again(window, cx))
                        .ok();
                }),
        )
        .action(
            Button::primary("bot-settings-save", say!("bot_form.save"))
                .disabled(!changed || self.form.is_waiting())
                .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
        );
        let confirms = cx.entity().downgrade();
        let cancels = cx.entity().downgrade();
        let removal = crate::dialogs::confirm(
            "bot-removal",
            say!(
                "bot_form.removal.title",
                name = named(self.removing.as_ref())
            ),
            self.is_removing(),
            cx,
        )
        .sentence(say!("bot_form.removal.line"))
        .action(say!("bot_form.removal.action"))
        .refused(self.error.clone().filter(|_| self.removing.is_some()))
        .on_confirm(move |_, cx| {
            confirms.update(cx, |this, cx| this.remove(cx)).ok();
        })
        .on_cancel(move |_, cx| {
            cancels.update(cx, |this, cx| this.close(cx)).ok();
        });
        div().child(settings).child(removal)
    }
}

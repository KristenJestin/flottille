//! The settings of a bot: what it does, its account, its models, its scope, its look, Remove bot….

use std::sync::Arc;

use gpui_design_system::{
    Button, Field, ListCard, ListRow, Listing, Select, SelectOption, Switch, changing, icon,
    palette, presence, presence_of, space,
};
use gpui_kit::base::input::{Input, InputState, TextareaState};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, InteractiveElement, IntoElement,
    ParentElement, Render, ScrollAnchor, SharedString, StatefulInteractiveElement as _, Styled,
    Subscription, TestSupportExt as _, WeakEntity, Window, div, px,
};
use serde_json::{Value, json};

use super::form::{
    MODE_CHOICES, ModelOffer, ModelPick, ReadThere, TAKEN_NEXT, ask_providers, kept_scope,
    mode_radios, model_field, moves_to, role_field, scope_fields, starts_on, suggests,
};
use super::look::{LookChoice, Looks, faces_of, look_row, section, sections};
use super::{ROLE_PLACEHOLDER, Then};
use crate::a11y::Told as _;
use crate::commands::{boxed, line_field, problem_line};
use crate::design::Scale as _;
use crate::face::Look;
use crate::face_maker::Maker;
use crate::machines::shade;
use crate::model::Bot;
use crate::not_ready::{not_ready, opens_providers};
use crate::opening::{For, Opened};
use crate::shell::Shell;

/// A bot's settings, from its page's "⋯": its name, role, mode, models, scope and look, and
/// the machine it runs on; Mark as default and Remove bot… are the menu's own entries. Filled from
/// `bot.show` on the bot's machine, and only what changed is sent.
pub struct BotSettings {
    shell: WeakEntity<Shell>,
    /// The bot as its machine said it when the dialog opened.
    bot: Option<Bot>,
    projects: Vec<String>,
    name: Entity<InputState>,
    role: Entity<TextareaState>,
    /// The model it runs on, and those of its sessions and its helpers.
    bot_model: ModelPick,
    sessions_model: ModelPick,
    helpers_model: ModelPick,
    /// Its mode, by its place in [`MODE_CHOICES`].
    mode: usize,
    /// The days after which a task that has not moved wakes the bot.
    stale_days: u32,
    /// The size of its context, in tokens, past which it compacts at rest.
    ceiling: u64,
    /// It is set apart from the user's other bots.
    apart: bool,
    /// "All projects" is ticked: the scope follows the projects as they are registered.
    scope_all: bool,
    /// The projects of its scope while it is not all.
    scope: Vec<String>,
    /// The projects the scope's list offers: those of the bot's machine, those of every machine
    /// the window shows, and those its scope names (machines are one).
    scope_projects: Vec<String>,
    scope_search: Entity<InputState>,
    look: LookChoice,
    maker: Maker,
    _suggests: Subscription,
    error: Option<SharedString>,
    /// Which opening of its two dialogs is open: what an answer is told from another's by, which
    /// comes once they closed and another bot's opened, or the same one's again.
    form: Opened,
    /// The removal's confirmation is open.
    removing: bool,
    /// The providers of its machine.
    there: ReadThere,
    /// The account chosen, `None` for the active one.
    account: Option<String>,
    /// The accounts offered last, still drawn while their field folds away.
    accounts: Vec<flottille_protocol::accounts::Offered>,
    /// The bot whose settings are asked for its account, and where it is in the dialog: it opens
    /// there.
    leads_to_account: Option<String>,
    account_at: ScrollAnchor,
    /// The routines it owns, read from its machine once the dialog opened.
    routines: Vec<crate::routines::Routine>,
    routine_rows: Listing<()>,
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

/// A count of days as the select says it.
fn days_said(days: u32) -> String {
    match days {
        1 => "1 day".to_owned(),
        days => format!("{days} days"),
    }
}

impl Looks for BotSettings {
    fn look(&mut self) -> &mut LookChoice {
        &mut self.look
    }
    fn maker(&mut self) -> (&mut LookChoice, &mut Maker) {
        (&mut self.look, &mut self.maker)
    }
    fn others(&self, cx: &App) -> Vec<Look> {
        faces_of(&self.shell, self.bot.as_ref(), cx)
    }
    fn role(&self, cx: &App) -> String {
        self.role.read(cx).value().to_string()
    }
    fn said_picture(&mut self, why: Option<String>, _: &mut Context<Self>) {
        self.error = why.map(SharedString::from);
    }
}

impl BotSettings {
    pub fn new(shell: WeakEntity<Shell>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let role = cx.new(|cx| {
            let mut field = TextareaState::new(window, cx)
                .auto_grow(4, 12)
                .placeholder(ROLE_PLACEHOLDER);
            gpui_design_system::follow_theme(&mut field, cx);
            field
        });
        let maker = Maker::new();
        Self {
            _suggests: suggests(&role, cx),
            there: ReadThere::default(),
            account: None,
            accounts: Vec::new(),
            leads_to_account: None,
            account_at: ScrollAnchor::for_handle(maker.scroll.clone()),
            maker,
            shell,
            bot: None,
            projects: Vec::new(),
            name: line_field("for example Ada", window, cx),
            role,
            bot_model: ModelPick::default(),
            sessions_model: ModelPick::default(),
            helpers_model: ModelPick::default(),
            mode: 1,
            stale_days: flottille_core::bot::STALE_DAYS,
            ceiling: flottille_core::bot::CEILING,
            apart: false,
            scope_all: false,
            scope: Vec::new(),
            scope_projects: Vec::new(),
            scope_search: line_field("Add a project…", window, cx),
            look: LookChoice::new(),
            error: None,
            form: Opened::default(),
            removing: false,
            routines: Vec::new(),
            routine_rows: Listing::default(),
        }
    }

    pub fn is_open(&self) -> bool {
        self.bot.is_some() && !self.removing
    }

    /// Whether one of its two dialogs is open: the settings, or the removal's confirmation.
    pub fn is_shown(&self) -> bool {
        self.bot.is_some()
    }

    /// The id of the bot whose settings are open.
    pub fn bot_id(&self) -> Option<&str> {
        self.bot
            .as_ref()
            .filter(|_| !self.removing)
            .map(|bot| bot.id.as_str())
    }

    /// Takes what `routine.list` answered on the bot's machine: the routines it owns.
    pub fn set_routines(&mut self, listed: &Value, cx: &mut Context<Self>) {
        let Some(bot) = &self.bot else {
            return;
        };
        self.routines = listed["routines"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|routine| routine["bot"]["id"] == bot.id.as_str())
            .filter_map(crate::routines::Routine::of)
            .collect();
        cx.notify();
    }

    /// The scope as the dialog says it: `None` for all projects, else the projects chosen, in
    /// the list's order.
    pub fn chosen_scope(&self) -> Option<Vec<String>> {
        if self.scope_all {
            return None;
        }
        Some(
            self.scope_projects
                .iter()
                .filter(|project| self.scope.contains(project))
                .cloned()
                .collect(),
        )
    }

    /// Offers `projects` in the scope's list too, each once: those of the other machines.
    pub fn offer_in_scope(&mut self, projects: Vec<String>) {
        for project in projects {
            if !self.scope_projects.contains(&project) {
                self.scope_projects.push(project);
            }
        }
    }

    fn set_all(&mut self, all: bool, cx: &mut Context<Self>) {
        self.scope_all = all;
        // Switched off with none chosen, it covers the first project of its machine: never none.
        if !all && self.scope.is_empty() {
            self.scope.extend(self.scope_projects.first().cloned());
        }
        cx.notify();
    }

    /// A project that is missing, made over these settings, on the bot's machine.
    fn new_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        let added = move |name: String, cx: &mut App| {
            this.update(cx, |this, cx| {
                this.offer_in_scope(vec![name.clone()]);
                // While it covers them all, it covers this one.
                if !this.scope_all && !this.scope.contains(&name) {
                    this.scope.push(name);
                }
                cx.notify();
            })
            .ok();
        };
        let machine = self.bot.as_ref().and_then(|bot| bot.machine.clone());
        crate::add_project::asked_from(self.shell.clone(), machine, added, window, cx);
    }

    fn set_scope(&mut self, projects: Vec<String>, cx: &mut Context<Self>) {
        let Some(projects) = kept_scope(projects, cx) else {
            cx.notify();
            return;
        };
        // The order the chips were added in is the list's.
        for project in &projects {
            if !self.scope_projects.contains(project) {
                self.scope_projects.push(project.clone());
            }
        }
        self.scope = projects;
        cx.notify();
    }

    fn set_mode(&mut self, at: usize, cx: &mut Context<Self>) {
        self.mode = at;
        cx.notify();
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

    /// The accounts of the provider chosen, the active one first; none while there is nothing to
    /// choose.
    fn accounts_offered(&self) -> Vec<flottille_protocol::accounts::Offered> {
        let Some(bot) = &self.bot else {
            return Vec::new();
        };
        match self.bot_model.provider == bot.bot_provider {
            true => bot.accounts.clone(),
            false => self
                .bot_model
                .provider
                .as_ref()
                .and_then(|provider| bot.accounts_on.get(provider).cloned())
                .unwrap_or_default(),
        }
    }

    /// What the change chosen does, while it differs from what the bot runs on.
    fn change_said(&self, providers: &crate::providers::Providers) -> Option<SharedString> {
        let bot = self.bot.as_ref()?;
        let runs = bot.runs_on.as_ref()?;
        let pick = &self.bot_model;
        let provider = pick.provider.as_ref()?;
        let known = providers.get(provider);
        if *provider != runs.provider {
            let title = known.map_or(provider.as_str(), |known| known.title.as_str());
            return Some(moves_to(title).into());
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
            return (*pick != ModelPick::of_bot(bot)).then(|| TAKEN_NEXT.into());
        };
        let effort = pick.effort.clone().or_else(|| {
            known
                .and_then(|known| known.model(&model))
                .and_then(|model| model.default_effort.clone())
        });
        let differs = |chosen: &Option<String>, on: &Option<String>| {
            chosen.is_some() && on.is_some() && chosen != on
        };
        (model != *on || differs(&effort, &runs.effort)).then(|| TAKEN_NEXT.into())
    }

    /// Its account, beside its model: the active one, or one of its machine's, each with how much of
    /// it is used.
    fn account_field(
        &self,
        offered: Vec<flottille_protocol::accounts::Offered>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        // The active one, first, while those of another provider fold away.
        offered.first()?;
        let chosen = offered
            .iter()
            .position(|one| one.name == self.account)
            .unwrap_or(0);
        let detail = SharedString::from(offered[chosen].detail.clone());
        let options = offered.iter().map(|one| {
            let key = one.name.clone().unwrap_or_else(|| "active-one".to_owned());
            SelectOption::new(key, one.title.clone()).line(one.detail.clone())
        });
        let this = cx.entity().downgrade();
        let names: Vec<Option<String>> = offered.iter().map(|one| one.name.clone()).collect();
        let select =
            Select::new("bot-settings-account", options, chosen).on_choose(move |at, _, cx| {
                let account = names[at].clone();
                this.update(cx, |this, cx| {
                    this.account = account;
                    cx.notify();
                })
                .ok();
            });
        let ink = palette(cx).mute;
        // How much of it is used: another account's fades in where it was.
        let used = changing("bot-settings-account-detail", detail, move |said| {
            div()
                .id("bot-settings-account-used")
                .reads(said.clone())
                .text_detail()
                .text_color(ink)
                .child(said)
                .test_support()
                .into_any_element()
        });
        Some(
            Field::new("bot-settings-account-field", "Account", select)
                .trailing(used)
                .hint("It goes on there with its next turn, at once when something waits.")
                .into_any_element(),
        )
    }

    fn set_bot_model(&mut self, model: ModelPick, cx: &mut Context<Self>) {
        // An account is its provider's: another one starts on its active one.
        if model.provider != self.bot_model.provider {
            self.account = self
                .bot
                .as_ref()
                .filter(|bot| bot.bot_provider == model.provider)
                .and_then(|bot| bot.account.clone());
        }
        self.bot_model = model;
        cx.notify();
    }

    fn set_sessions_model(&mut self, model: ModelPick, cx: &mut Context<Self>) {
        self.sessions_model = model;
        cx.notify();
    }

    fn set_helpers_model(&mut self, model: ModelPick, cx: &mut Context<Self>) {
        self.helpers_model = model;
        cx.notify();
    }

    /// The field that adds a project to its scope.
    pub fn scope_search(&self) -> &Entity<InputState> {
        &self.scope_search
    }

    /// Shows `picture` as the bot's own in the look's preview, while its look is one.
    pub fn show_picture(&mut self, picture: Option<Arc<gpui_kit::Image>>, cx: &mut Context<Self>) {
        if self.look.has_picture {
            self.look.image = picture;
            cx.notify();
        }
    }

    pub fn is_removing(&self) -> bool {
        self.removing
    }

    pub fn name_field(&self) -> &Entity<InputState> {
        &self.name
    }

    pub fn role_field(&self) -> &Entity<TextareaState> {
        &self.role
    }

    /// The projects of the bot's machine, which its scope offers.
    pub fn projects(&self) -> &[String] {
        &self.projects
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Takes the picture at `path` for the look.
    pub fn take_picture(&mut self, path: &std::path::Path, cx: &mut Context<Self>) {
        self.picked(path.to_owned(), cx);
    }

    /// Opens the settings of `bot`, as its machine said it, its fields holding what it has.
    pub fn open(
        &mut self,
        bot: Bot,
        projects: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.name.update(cx, |field, cx| {
            field.set_value(bot.name.clone(), window, cx)
        });
        self.role.update(cx, |field, cx| {
            field.set_value(bot.role.clone(), window, cx)
        });
        self.bot_model = ModelPick::of_bot(&bot);
        self.sessions_model = ModelPick::of_sessions(&bot);
        self.helpers_model = ModelPick::of_helpers(&bot);
        if self.there.on(bot.machine.as_deref())
            && let Some(machine) = &bot.machine
        {
            ask_providers(&self.shell, machine.clone(), cx);
        }
        self.mode = MODE_CHOICES
            .iter()
            .position(|(key, _, _)| *key == bot.mode)
            .unwrap_or(1);
        self.look = LookChoice::of_bot(&bot);
        self.stale_days = bot.stale_days;
        self.ceiling = bot.ceiling;
        self.account = bot.account.clone();
        let leads = self.leads_to_account.take().as_ref() == Some(&bot.id);
        let leads = leads && !bot.accounts.is_empty();
        self.apart = bot.apart;
        self.scope_all = bot.scope.is_none();
        self.scope = bot.scope.clone().unwrap_or_default();
        self.scope_projects = projects.clone();
        self.offer_in_scope(self.scope.clone());
        self.projects = projects;
        // Its routines are read from its machine now: their rows unfold as they come.
        self.routines.clear();
        self.routine_rows = Listing::default();
        self.bot = Some(bot);
        self.error = None;
        self.form.open(());
        self.removing = false;
        self.opens(cx);
        self.account_at = ScrollAnchor::for_handle(self.maker.scroll.clone());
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

    /// Opens the confirmation of removing `bot`.
    pub fn open_removal(&mut self, bot: Bot, cx: &mut Context<Self>) {
        self.bot = Some(bot);
        self.error = None;
        self.form.open(());
        self.removing = true;
        cx.notify();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.form.close();
        self.closed(cx);
    }

    /// What a dialog closed lets go of.
    fn closed(&mut self, cx: &mut Context<Self>) {
        self.bot = None;
        self.removing = false;
        self.closes(Self::is_open, cx);
        cx.notify();
    }

    /// What `bot.set` is asked: what differs from what the bot had, nothing else, so that its
    /// process is let go only for a new role.
    fn changes(&self, bot: &Bot, cx: &App) -> serde_json::Map<String, Value> {
        let mut changes = serde_json::Map::new();
        let name = self.name.read(cx).value().trim().to_owned();
        if name != bot.name {
            changes.insert("name".into(), name.into());
        }
        let role = self.role.read(cx).value().to_string();
        if role != bot.role {
            changes.insert("role".into(), role.into());
        }
        if MODE_CHOICES[self.mode].0 != bot.mode {
            changes.insert("mode".into(), MODE_CHOICES[self.mode].0.into());
        }
        let models = [&self.bot_model, &self.sessions_model, &self.helpers_model];
        let had = [
            &ModelPick::of_bot(bot),
            &ModelPick::of_sessions(bot),
            &ModelPick::of_helpers(bot),
        ];
        if models != had {
            let [own, sessions, helpers] = models;
            changes.insert(
                "models".into(),
                json!({
                    "bot": own.model,
                    "bot_effort": own.effort,
                    "bot_provider": own.provider,
                    "sessions": sessions.model,
                    "sessions_effort": sessions.effort,
                    "sessions_provider": sessions.provider,
                    "helpers": helpers.model,
                    "helpers_effort": helpers.effort,
                    "helpers_provider": helpers.provider,
                }),
            );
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
        let had = (self.bot_model.provider == bot.bot_provider)
            .then(|| bot.account.clone())
            .flatten();
        if self.account != had {
            changes.insert("account".into(), json!(self.account));
        }
        // The scope, as a set: the order of its projects changes nothing.
        let scope = self.chosen_scope();
        let had = bot.scope.clone().map(|mut had| {
            had.sort();
            had
        });
        let mut wanted = scope.clone();
        if let Some(wanted) = &mut wanted {
            wanted.sort();
        }
        if wanted != had {
            changes.insert(
                "scope".into(),
                match scope {
                    None => "all".into(),
                    Some(projects) => json!(projects),
                },
            );
        }
        // A picture already there stays unless a colour, an icon or another picture is chosen.
        if !self.look.keeps_its_picture() {
            let (mut look, picture) = self.look.params();
            let had = LookChoice::of(&bot.look).params().0;
            if had != look || picture.is_some() {
                // What changed is said alone, so that nothing changed elsewhere meanwhile is taken
                // back, and a name of a later version, which draws nothing here, is kept. A machine
                // of before is told the head, the colour and the mouth whatever changed.
                if let (Some(face), Some(had)) = (
                    look.get_mut("face").and_then(Value::as_object_mut),
                    had.get("face"),
                ) {
                    let whole =
                        |key: &str| !bot.takes_parts && ["head", "colour", "mouth"].contains(&key);
                    face.retain(|key, name| whole(key) || had[key] != *name);
                    if bot.takes_parts {
                        // No mouth is said, and one that did not change is null: left out beside a
                        // head and a colour, it would be none.
                        if had["mouth"].as_bool().unwrap_or(false) != self.look.mouth {
                            face.insert("mouth".to_owned(), self.look.mouth.into());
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

    fn save(&mut self, cx: &mut Context<Self>) {
        let Some(bot) = self.bot.clone() else { return };
        if self.form.is_waiting() {
            return;
        }
        if !self.scope_all && kept_scope(self.scope.clone(), cx).is_none() {
            return;
        }
        let changes = self.changes(&bot, cx);
        if changes.is_empty() {
            self.close(cx);
            return;
        }
        let mut params = Value::Object(changes);
        params["bot"] = bot.id.clone().into();
        let sent = params["look"]["face"].clone();
        let (shell, asked) = (self.shell.clone(), self.form.ask(()));
        let machine = bot.machine.clone();
        cx.defer(move |cx| {
            shell
                .update(cx, |shell, cx| {
                    shell.ask_bot(
                        "bot.set",
                        params,
                        Then::Set(bot.id.clone(), sent, asked),
                        machine,
                        cx,
                    )
                })
                .ok();
        });
        cx.notify();
    }

    fn remove(&mut self, cx: &mut Context<Self>) {
        let Some(bot) = self.bot.clone() else { return };
        let (shell, asked) = (self.shell.clone(), self.form.ask(()));
        cx.defer(move |cx| {
            shell
                .update(cx, |shell, cx| shell.remove_bot(&bot, asked, cx))
                .ok();
        });
        cx.notify();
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
            None => self.closed(cx),
        }
        cx.notify();
        true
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
            None => "Not run yet".to_owned(),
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
        .reads(NO_ROUTINES)
        .child(NO_ROUTINES)
        .test_support();
    // Under its section's title, which names it once.
    div()
        .id("bot-settings-routines-field")
        .reads("Routines")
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

/// What a bot's settings say while it owns no routine.
pub const NO_ROUTINES: &str =
    "None yet: ask the bot for one, and each run's result comes back to it.";

impl Render for BotSettings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let name = self
            .bot
            .as_ref()
            .map(|bot| bot.name.clone())
            .unwrap_or_default();
        let closes = cx.entity().downgrade();
        let look = match self.maker.drawn {
            true => look_row("bot-settings", self, window, cx),
            false => div().into_any_element(),
        };
        let providers = self.there.providers(&self.shell, cx);
        let days_of = cx.entity().downgrade();
        let offered = stale_days_offered(self.stale_days);
        let chosen = offered
            .iter()
            .position(|days| *days == self.stale_days)
            .unwrap_or_default();
        let days = Select::new(
            "bot-settings-stale-days",
            offered
                .iter()
                .map(|days| SelectOption::new(days.to_string(), days_said(*days))),
            chosen,
        )
        .on_choose(move |at, _, cx| {
            let days = offered[at];
            days_of
                .update(cx, |this, cx| {
                    this.stale_days = days;
                    cx.notify();
                })
                .ok();
        });
        let ceiling_of = cx.entity().downgrade();
        let ceilings = ceilings_offered(self.ceiling);
        let chosen = ceilings
            .iter()
            .position(|tokens| *tokens == self.ceiling)
            .unwrap_or_default();
        let ceiling = Select::new(
            "bot-settings-ceiling",
            ceilings.iter().map(|tokens| {
                SelectOption::new(
                    tokens.to_string(),
                    format!("{} tokens", crate::settings::grouped(*tokens as usize)),
                )
            }),
            chosen,
        )
        .on_choose(move |at, _, cx| {
            let tokens = ceilings[at];
            ceiling_of
                .update(cx, |this, cx| {
                    this.ceiling = tokens;
                    cx.notify();
                })
                .ok();
        });
        let talks_of = cx.entity().downgrade();
        let talks = Switch::new(
            "bot-settings-talks",
            !self.apart,
            "Talks with your other bots",
        )
        .on_click(move |_, _, cx| {
            talks_of
                .update(cx, |this, cx| {
                    this.apart = !this.apart;
                    cx.notify();
                })
                .ok();
        });
        let scope = scope_fields(
            "bot-settings",
            self.scope_all,
            &self.scope,
            &self.scope_projects,
            &self.scope_search,
            Self::set_all,
            Self::set_scope,
            Self::new_project,
            cx,
        );
        let routines = routines_field(self, cx);
        // Its machine, which it never leaves: said as the picker says a machine, its icon in its
        // colour.
        let choices = self
            .shell
            .upgrade()
            .and_then(|shell| shell.read(cx).machines().read(cx).machines().cloned())
            .map(|read| crate::machines::choices(&read))
            .unwrap_or_default();
        let its = self.bot.as_ref().and_then(|bot| bot.machine.clone());
        // Its machine, which it never leaves: said, not chosen, its icon in its colour as the
        // picker draws it, then its role and state.
        let shown = choices
            .iter()
            .find(|choice| choice.name == its)
            .cloned()
            .unwrap_or_else(|| crate::machines::Choice {
                name: its.clone(),
                title: its.clone().unwrap_or_else(|| "This machine".to_owned()),
                role: None,
                state: String::new(),
                icon: "desktop".to_owned(),
                colour: "grey".to_owned(),
                online: true,
            });
        let tint = shade(&shown.colour);
        let p = palette(cx);
        #[cfg(feature = "test-support")]
        crate::face::seen::note_colour(
            &ElementId::Name("bot-settings-machine-leading".into()),
            tint,
        );
        // Under its section's title, which names it once.
        let machine = div()
            .id("bot-settings-machine-field")
            .child(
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
                    .child(
                        div()
                            .text_interface()
                            .text_color(p.text)
                            .child(shown.title.clone()),
                    )
                    .child(div().text_detail().text_color(p.mute).child(shown.detail()))
                    .test_support(),
            )
            .into_any_element();
        // One under the other: side by side, a model's name would be cut.
        // A machine of before says no provider of a bot, and takes none.
        let before = self
            .bot
            .as_ref()
            .filter(|bot| bot.bot_provider.is_none())
            .and_then(|_| starts_on(&providers));
        let own = self.bot_model.provider.clone().or_else(|| before.clone());
        let offer = |follows| ModelOffer {
            providers: &providers,
            own: own.clone(),
            follows,
            only: before.clone(),
        };
        let ink = p.mute;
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
        let accounts = self.accounts_offered();
        let several = !accounts.is_empty();
        if several {
            self.accounts = accounts;
        }
        let account = self
            .account_field(self.accounts.clone(), cx)
            .unwrap_or_else(|| div().into_any_element());
        let bot_model = model_field(
            "bot-settings-bot-model".into(),
            "Model of the bot",
            &self.bot_model,
            offer(false),
            Self::set_bot_model,
            cx,
        );
        let to_providers = opens_providers(self.there.shell_of(&self.shell, cx));
        let dialog = cx.entity().downgrade();
        let leaves = move |window: &mut Window, cx: &mut App| {
            dialog.update(cx, |this, cx| this.close(cx)).ok();
            to_providers(window, cx);
        };
        let models = vec![
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .child(bot_model)
                .child(not_ready("bot-settings", &providers, leaves, cx))
                .child(said)
                .child(presence("bot-settings-account-block", several, account).space(space::LG))
                .into_any_element(),
            model_field(
                "bot-settings-sessions-model".into(),
                "Model of its sessions",
                &self.sessions_model,
                offer(true),
                Self::set_sessions_model,
                cx,
            ),
            model_field(
                "bot-settings-helpers-model".into(),
                "Model of its helpers",
                &self.helpers_model,
                offer(true),
                Self::set_helpers_model,
                cx,
            ),
        ];
        let sections_of = vec![
            section(
                "bot-settings-name-look-section".into(),
                "Name and look",
                "How it shows in the sidebar.",
                vec![
                    Field::new(
                        "bot-settings-name-field",
                        "Name",
                        boxed("bot-settings-name", Input::new(&self.name), cx),
                    )
                    .into_any_element(),
                    look,
                ],
                cx,
            ),
            section(
                "bot-settings-role-section".into(),
                "Role",
                "In your own words.",
                vec![role_field("bot-settings", self.role.clone(), cx)],
                cx,
            ),
            section(
                "bot-settings-scope-section".into(),
                "Scope",
                "The projects it may act in.",
                vec![scope],
                cx,
            ),
            section(
                "bot-settings-mode-section".into(),
                "Mode",
                "Applied to the bot and to the sessions it launches.",
                vec![mode_radios("bot-settings", self.mode, Self::set_mode, cx)],
                cx,
            ),
            div()
                .id("bot-settings-models-line")
                .anchor_scroll(Some(self.account_at.clone()))
                .child(section(
                    "bot-settings-models-section".into(),
                    "Models",
                    "Left alone, each uses the provider's recommended model.",
                    models,
                    cx,
                ))
                .into_any_element(),
            section(
                "bot-settings-tasks-section".into(),
                "Tasks",
                "A task that does not move wakes it.",
                vec![
                    Field::new(
                        "bot-settings-stale-days-field",
                        "A task counts as not moving after",
                        days,
                    )
                    .into_any_element(),
                ],
                cx,
            ),
            section(
                "bot-settings-compaction-section".into(),
                "Compaction",
                "Past this size, at rest, it files what lasts and starts afresh.",
                vec![
                    Field::new("bot-settings-ceiling-field", "Compacts past", ceiling)
                        .into_any_element(),
                ],
                cx,
            ),
            section(
                "bot-settings-others-section".into(),
                "Other bots",
                "Off, it writes to none of them and takes no message of theirs.",
                vec![talks.into_any_element()],
                cx,
            ),
            section(
                "bot-settings-routines-section".into(),
                "Routines",
                "What it runs on its own.",
                vec![routines],
                cx,
            ),
            section(
                "bot-settings-machine-section".into(),
                "Machine",
                "Where it runs, its conversation and its memory with it.",
                vec![machine],
                cx,
            ),
        ];
        let settings = crate::dialogs::modal(
            "bot-settings",
            format!("{name}'s settings"),
            self.bot.is_some() && !self.removing,
            cx,
        )
        .sentence("Changes apply from its next message.")
        .wide()
        .scroll(&self.maker.scroll)
        .takes_focus()
        .on_close(move |_, cx| {
            closes.update(cx, |this, cx| this.close(cx)).ok();
        })
        .child(sections(sections_of, cx).child(problem_line(
            "bot-settings-error",
            self.error.clone().filter(|_| !self.removing),
            space::SM,
            cx,
        )))
        .action(
            Button::primary("bot-settings-save", "Save")
                .disabled(self.form.is_waiting())
                .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
        );
        let confirms = cx.entity().downgrade();
        let cancels = cx.entity().downgrade();
        let removal = crate::dialogs::confirm(
            "bot-removal",
            format!("Remove the bot {name}?"),
            self.removing,
            cx,
        )
        .sentence(
            "Its conversation, its settings and its own memory go with it. What it noted in a \
             project's memory stays there, and the sessions it launched stay yours.",
        )
        .action("Remove bot")
        .refused(self.error.clone().filter(|_| self.removing))
        .on_confirm(move |_, cx| {
            confirms.update(cx, |this, cx| this.remove(cx)).ok();
        })
        .on_cancel(move |_, cx| {
            cancels.update(cx, |this, cx| this.close(cx)).ok();
        });
        div().child(settings).child(removal)
    }
}

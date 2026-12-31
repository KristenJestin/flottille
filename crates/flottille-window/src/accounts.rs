//! The accounts of each program, in Settings, Agents (#1772, #2652, `docs/agents.md`, "Accounts"):
//! each a folder where the program keeps its sign-in, by a name. The section holds one list for each
//! program that is on and has accounts: whether each is signed in (its presence only, as the daemon
//! of the machine shown checks it), the command that signs one in, in a terminal, how much of each
//! of its limits is used, and which one new sessions start on, marked `Default`. What a program does
//! its own way is what the daemon says of it ([`SignIn`]): nothing here knows one by its name.
//! The window writes nothing itself: an add, a removal and the choice are the daemon's
//! (`provider.add_account`, `provider.remove_account`, `provider.set_account`), and the section
//! shows the lists `provider.list` gives next.

use std::collections::HashMap;

use flottille_protocol::accounts::said;
use gpui_design_system::{
    Button, EmptyLine, Field, Icon, Item, ListCard, ListRow, Listing, Menu, Modal, Section, Toast,
    changing, palette, presence, presence_of, space, toast,
};
use gpui_kit::base::input::{Input, InputEvent, InputState};
use gpui_kit::{
    AnyElement, App, Context, ElementId, Entity, FocusHandle, Focusable as _,
    InteractiveElement as _, IntoElement, ParentElement, Render, SharedString, Styled,
    Subscription, TestSupportExt as _, Window, div, px,
};
use serde_json::{Value, json};

use crate::a11y::Told as _;
use crate::actions::{AccountWrite, Command};
use crate::commands::{
    ShellOf, boxed, boxed_short, line_field, menu_of, perform_later, problem_line, spaced, stack,
};
use crate::design::Scale as _;
use crate::modals::Modals;
use crate::opening::{For, Opened};
use crate::providers::Providers;

/// The id of the dialog an account is added in, the one the window's host holds.
pub const MODAL: &str = "account-modal";

/// What the section says under its title.
pub const SENTENCE: &str = "Each account is a folder where its program keeps a sign-in. New \
                            sessions of a program start on its default account; a running session \
                            keeps its own.";

/// The mark of the account new sessions start on.
pub const DEFAULT_MARK: &str = "Default";

/// What the dialog says under its title, for the program `title`.
pub fn dialog_sentence(title: &str) -> String {
    format!(
        "A folder of its own where {title} keeps this account's sign-in. Flottille only checks \
         that it is signed in."
    )
}

/// What a program's list says while a sign-in variable is set where the daemon runs: the program
/// signs in with it, whatever the account (`docs/agents.md`, "Accounts").
pub fn api_key_line(name: &str, title: &str) -> String {
    format!(
        "{name} is set where Flottille runs: every {title} session signs in with it, whichever \
         account it starts on."
    )
}

/// The same for a program whose accounts go over the variable, which serves one model provider.
pub fn api_key_beside_line(name: &str, title: &str) -> String {
    format!(
        "{name} is set where Flottille runs: each {title} account uses it for what it is not signed \
         in to."
    )
}

/// How the user signs in to a program, as `provider.list` says it (`sign_in`).
#[derive(Clone, Debug, PartialEq)]
pub struct SignIn {
    /// The variable that names its folder.
    variable: String,
    /// The command to run in a terminal.
    command: String,
    /// What they do then, after the sentence that gives the command.
    then: String,
    /// A key in the environment goes over every account: so it is of the programs a daemon that does
    /// not say it has accounts for.
    key_overrides: bool,
}

impl SignIn {
    /// A daemon of 0.7.8 or before says none: it has accounts for Claude alone.
    pub fn of(value: &Value) -> SignIn {
        let text = |key: &str, before: &str| value[key].as_str().unwrap_or(before).to_owned();
        SignIn {
            variable: text("variable", "CLAUDE_CONFIG_DIR"),
            command: text("command", "claude"),
            then: text("then", ", then /login"),
            key_overrides: value["key_overrides"] != false,
        }
    }

    /// The command that signs in the account kept in `folder`; the first one's names none.
    fn line(&self, folder: Option<&str>) -> String {
        match folder {
            Some(folder) => format!("{}={} {}", self.variable, in_a_shell(folder), self.command),
            None => self.command.clone(),
        }
    }
}

/// `folder` as it is typed in a terminal: quoted when it has to be, its `~` left out of the quotes.
fn in_a_shell(folder: &str) -> String {
    let plain = |c: char| c.is_alphanumeric() || "/._-~+@%:,".contains(c);
    if folder.chars().all(plain) {
        return folder.to_owned();
    }
    let (home, rest) = match folder.strip_prefix("~/") {
        Some(rest) => ("~/", rest),
        None => ("", folder),
    };
    format!("{home}'{}'", rest.replace('\'', r"'\''"))
}

/// An account as `provider.list` gives it.
#[derive(Clone, Debug, PartialEq)]
pub struct Account {
    pub name: String,
    /// The folder the program keeps its sign-in in, on the machine shown.
    pub folder: Option<String>,
    pub signed_in: bool,
    pub active: bool,
    /// The windows of its usage limits, those its plan has; empty until a session on it said them,
    /// and from a daemon of before, which says the active account's alone.
    pub limits: Vec<Value>,
}

impl Account {
    pub fn of(value: &Value) -> Account {
        Account {
            name: value["name"].as_str().unwrap_or_default().to_owned(),
            folder: value["folder"].as_str().map(str::to_owned),
            signed_in: value["signed_in"] == true,
            active: value["active"] == true,
            limits: value["limits"].as_array().cloned().unwrap_or_default(),
        }
    }

    /// One a machine no longer has, which something still names.
    pub(crate) fn removed(name: String) -> Account {
        Account {
            name,
            folder: None,
            signed_in: false,
            active: false,
            limits: Vec::new(),
        }
    }

    /// The first account: the folder the program uses on its own, which stays.
    pub fn first(&self) -> bool {
        self.name == flottille_core::provider::DEFAULT_ACCOUNT
    }

    /// Its folder as the page shows it, from `~`.
    pub fn place(&self) -> String {
        self.folder
            .as_deref()
            .map(crate::project::home_relative)
            .unwrap_or_default()
    }

    /// What its row says of it, once.
    fn said(&self, sign_in: &SignIn) -> String {
        match self.signed_in {
            true => "Signed in".to_owned(),
            false => format!("Not signed in: run this in a terminal{}", sign_in.then),
        }
    }

    /// The command that signs it in, in a terminal: its program in its folder.
    pub fn sign_in_command(&self, sign_in: &SignIn) -> String {
        sign_in.line((!self.first()).then(|| self.place()).as_deref())
    }
}

/// A program that is on, with its accounts.
#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    /// Its provider, as the daemon names it.
    pub provider: String,
    pub title: String,
    pub accounts: Vec<Account>,
    /// The sign-in variable set where the daemon runs, by its name.
    pub api_key: Option<String>,
    pub sign_in: SignIn,
}

impl Program {
    /// The programs of `providers` that are on and have accounts; `None` when none of them has any,
    /// on or not: a daemon of before the accounts.
    pub fn list(providers: &Providers) -> Option<Vec<Program>> {
        let with = || providers.list.iter().filter(|one| one.accounts.is_some());
        with().next()?;
        let on = with().filter(|one| one.enabled);
        Some(
            on.map(|provider| Program {
                provider: provider.name.clone(),
                title: provider.title.clone(),
                accounts: provider.accounts.clone().unwrap_or_default(),
                api_key: provider.api_key.clone(),
                sign_in: provider.sign_in.clone(),
            })
            .collect(),
        )
    }

    /// The example of a folder for one more: beside the first one's.
    fn example(&self) -> String {
        let first = self.accounts.first().map(Account::place);
        let first = first.filter(|place| !place.is_empty());
        format!("{}-work", first.as_deref().unwrap_or("~/account"))
    }
}

/// What a write was, for the toast its answer says.
#[derive(Clone, Debug, PartialEq)]
pub enum Writing {
    Added(String),
    Removed(String),
    /// Of the program by its title.
    Chosen {
        title: String,
        name: String,
    },
}

/// An account of the list: its program's provider and its name.
type Of = (String, String);

struct Fields {
    name: Entity<InputState>,
    folder: Entity<InputState>,
}

pub struct AccountsSection {
    shell: ShellOf,
    /// The window's host, which draws the dialog.
    modals: Entity<Modals>,
    /// The programs and their accounts as the daemon listed them; `None` for a daemon that lists
    /// none.
    listed: Option<Vec<Program>>,
    /// The programs as drawn, and the accounts of each: one turned off, or an account removed, folds
    /// away before it is gone.
    programs: Listing<Program>,
    rows: HashMap<String, Listing<Account>>,
    menus: HashMap<String, Entity<Menu>>,
    /// Open on the program the account is added to.
    form: Opened<Program>,
    /// What the dialog was last opened on, which its title still names while it fades away.
    adding: String,
    fields: Option<Fields>,
    /// A choice or a removal the daemon has not answered yet.
    changing: bool,
    form_error: Option<SharedString>,
    /// The account whose removal is asked.
    confirming: Option<Of>,
    /// What the confirmation names, kept while it fades away.
    asked: Of,
    _subscriptions: Vec<Subscription>,
}

impl AccountsSection {
    pub fn new(shell: ShellOf, modals: Entity<Modals>) -> Self {
        Self {
            shell,
            modals,
            listed: None,
            programs: Listing::default(),
            rows: HashMap::new(),
            menus: HashMap::new(),
            form: Opened::default(),
            adding: String::new(),
            fields: None,
            changing: false,
            form_error: None,
            confirming: None,
            asked: Of::default(),
            _subscriptions: Vec::new(),
        }
    }

    /// The programs listed, each with its accounts.
    pub fn programs(&self) -> Option<&[Program]> {
        self.listed.as_deref()
    }

    pub fn is_open(&self) -> bool {
        self.form.is_open()
    }

    pub fn is_confirming(&self) -> bool {
        self.confirming.is_some()
    }

    pub fn form_error(&self) -> Option<&str> {
        self.form_error.as_deref()
    }

    pub fn name_field(&self) -> Option<&Entity<InputState>> {
        self.fields.as_ref().map(|f| &f.name)
    }

    pub fn folder_field(&self) -> Option<&Entity<InputState>> {
        self.fields.as_ref().map(|f| &f.folder)
    }

    /// The name field takes the focus when the dialog is on top.
    pub fn focus_handle(&self, cx: &App) -> Option<FocusHandle> {
        self.fields
            .as_ref()
            .map(|fields| fields.name.read(cx).focus_handle(cx))
    }

    /// The programs as `provider.list` gave them; nothing is drawn again when they are what was
    /// drawn.
    pub fn set(&mut self, listed: Option<Vec<Program>>, cx: &mut Context<Self>) {
        if self.listed != listed {
            self.listed = listed;
            cx.notify();
        }
    }

    fn fields(&mut self, window: &mut Window, cx: &mut Context<Self>) -> &Fields {
        if self.fields.is_none() {
            let name = line_field("Work", window, cx);
            let folder = line_field("", window, cx);
            for input in [&name, &folder] {
                self._subscriptions
                    .push(cx.subscribe(input, |this, _, event, cx| match event {
                        // A refusal goes once what it was about changes, and the command to sign
                        // in follows the folder.
                        InputEvent::Change => {
                            this.form_error = None;
                            cx.notify();
                        }
                        InputEvent::PressEnter { .. } => this.save(cx),
                        _ => {}
                    }));
            }
            self.fields = Some(Fields { name, folder });
        }
        self.fields.as_ref().expect("made above")
    }

    /// Opens the dialog on the program of `provider`, empty, the caret in the name.
    pub fn add(&mut self, provider: &str, window: &mut Window, cx: &mut Context<Self>) {
        let listed = self.listed.iter().flatten();
        let Some(program) = listed.into_iter().find(|one| one.provider == provider) else {
            return;
        };
        let program = program.clone();
        let fields = self.fields(window, cx);
        let (name, folder) = (fields.name.clone(), fields.folder.clone());
        name.update(cx, |f, cx| f.set_value("", window, cx));
        folder.update(cx, |f, cx| {
            f.set_value("", window, cx);
            f.set_placeholder(program.example(), window, cx);
        });
        let focus = name.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        self.adding = program.title.clone();
        self.form.open(program);
        self.form_error = None;
        self.modals.update(cx, |modals, cx| modals.open(MODAL, cx));
        cx.notify();
    }

    /// The dialog closed by Cancel, Escape or its scrim: what was typed is dropped.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.form.close();
        self.form_error = None;
        cx.notify();
    }

    /// A choice or a removal, asked from the list: one at a time.
    fn write(
        &mut self,
        provider: String,
        write: AccountWrite,
        writing: Writing,
        cx: &mut Context<Self>,
    ) {
        if self.changing {
            return;
        }
        self.changing = true;
        let asked = For::no_form(writing);
        let command = Command::AccountWrite {
            provider,
            write,
            asked,
        };
        perform_later(&self.shell, command, cx);
        cx.notify();
    }

    /// Adds the account typed in the dialog.
    pub fn save(&mut self, cx: &mut Context<Self>) {
        let Some(fields) = self.fields.as_ref().filter(|_| !self.form.is_waiting()) else {
            return;
        };
        let Some(provider) = self.form.on().map(|program| program.provider.clone()) else {
            return;
        };
        let name = fields.name.read(cx).value().trim().to_owned();
        let folder = fields.folder.read(cx).value().trim().to_owned();
        self.form_error = None;
        let write = AccountWrite::Add {
            name: name.clone(),
            folder,
        };
        let asked = self.form.ask(Writing::Added(name));
        let command = Command::AccountWrite {
            provider,
            write,
            asked,
        };
        perform_later(&self.shell, command, cx);
        cx.notify();
    }

    /// Chooses the account new sessions of `provider` start on.
    pub fn choose(&mut self, provider: &str, name: &str, cx: &mut Context<Self>) {
        let mut listed = self.listed.iter().flatten();
        let Some(program) = listed.find(|program| program.provider == provider) else {
            return;
        };
        let active = program.accounts.iter().find(|account| account.active);
        if active.is_some_and(|account| account.name == name) {
            return;
        }
        let write = AccountWrite::Choose {
            name: name.to_owned(),
        };
        let writing = Writing::Chosen {
            title: program.title.clone(),
            name: name.to_owned(),
        };
        self.write(provider.to_owned(), write, writing, cx);
    }

    /// Asks to remove, in a confirmation; called again from it, removes.
    pub fn remove(&mut self, provider: &str, name: &str, cx: &mut Context<Self>) {
        let of = (provider.to_owned(), name.to_owned());
        if self.confirming.as_ref() != Some(&of) {
            self.confirming = Some(of.clone());
            self.asked = of;
            cx.notify();
            return;
        }
        self.confirming = None;
        let (provider, name) = of;
        let write = AccountWrite::Remove { name: name.clone() };
        self.write(provider, write, Writing::Removed(name), cx);
    }

    /// The daemon's answer to an add, a removal or a choice: a toast says it; a refusal of the
    /// dialog it was asked from stays under its fields, and another opened since is left as it is.
    /// Taken, it says how many bots follow the active account to another one.
    pub fn written(
        &mut self,
        asked: For<Writing>,
        written: Result<u64, String>,
        cx: &mut Context<Self>,
    ) {
        let its = self.form.answered(&asked, written.is_ok());
        if !matches!(asked.what, Writing::Added(_)) {
            self.changing = false;
        }
        match (written, asked.what) {
            (Ok(bots), writing) => {
                let toasted = match writing {
                    Writing::Added(name) => Toast::success(format!("Account {name} added"))
                        .detail("Sign it in in a terminal: new sessions can then start on it."),
                    Writing::Removed(name) => Toast::success(format!("Account {name} removed"))
                        .detail("Its folder and its sign-in stay where they are."),
                    Writing::Chosen { title, name } => {
                        Toast::success(format!("New {title} sessions start on {}", said(&name)))
                            .detail(match bots {
                                0 => "Running sessions keep their own account.",
                                _ => {
                                    "Running sessions keep theirs, bots on the default one follow."
                                }
                            })
                    }
                };
                toast(toasted, cx);
            }
            (Err(why), _) if its => self.form_error = Some(why.into()),
            (Err(why), Writing::Added(name)) => toast(
                Toast::failure(format!("The account {name} was not added")).detail(why),
                cx,
            ),
            (Err(why), Writing::Removed(name)) => toast(
                Toast::failure(format!("The account {name} was not removed")).detail(why),
                cx,
            ),
            (Err(why), Writing::Chosen { title, .. }) => toast(
                Toast::failure(format!("The default account of {title} did not change"))
                    .detail(why),
                cx,
            ),
        }
        cx.notify();
    }

    fn menu(&mut self, provider: &str, name: &str, cx: &mut Context<Self>) -> Entity<Menu> {
        let this = cx.entity().downgrade();
        let of: Of = (provider.to_owned(), name.to_owned());
        let key = format!("{provider}-{name}");
        menu_of(&mut self.menus, "account", &key, cx, move |key, menu| {
            menu.danger(
                format!("remove-account-{key}"),
                "Remove…",
                move |_, cx| {
                    this.update(cx, |this, cx| this.remove(&of.0, &of.1, cx))
                        .ok();
                },
            )
        })
    }

    fn row(&mut self, program: &Program, account: &Account, cx: &mut Context<Self>) -> ListRow {
        let p = palette(cx);
        let key = format!("{}-{}", program.provider, account.name);
        let id = |part: &str| ElementId::Name(format!("account-{part}-{key}").into());
        let mut row = ListRow::new(
            ElementId::Name(format!("account-{key}").into()),
            SharedString::from(said(&account.name)),
        )
        .tag(SharedString::from(account.place()))
        .line(account.said(&program.sign_in));
        // With one account there is nothing to choose. The mark comes last: it unfolds beside the
        // folder, and the button of the one that had it fades in as the mark leaves.
        let several = program.accounts.len() > 1;
        if several && account.active {
            row = row.tag(DEFAULT_MARK);
        }
        let of: Of = (program.provider.clone(), account.name.clone());
        row = row.trailing(presence(
            id("default-block"),
            several && !account.active,
            Button::quiet(id("default"), "Make default")
                .disabled(self.changing)
                .on_click(cx.listener(move |this, _, _, cx| this.choose(&of.0, &of.1, cx))),
        ));
        // The command unfolds under the row while it is not signed in, and folds away once it is.
        let sign_in = presence(
            id("sign-in-block"),
            !account.signed_in,
            crate::programs::command_row(
                format!("account-sign-in-{key}"),
                SharedString::from(account.sign_in_command(&program.sign_in)),
                p,
            ),
        )
        .space(space::SM);
        // Told as a text: the bars that fold away are the last ones there were.
        let windows = (!account.limits.is_empty()).then(|| json!(account.limits).to_string());
        let limits = presence_of(id("limits-block"), windows.map(SharedString::from), {
            let key = format!("account-limit-{key}");
            move |windows| limits(&key, &windows, p)
        })
        .space(space::SM);
        row = row.below(div().flex().flex_col().child(sign_in).child(limits));
        if !account.first() {
            row = row.more(self.menu(&program.provider, &account.name, cx));
        }
        row
    }

    /// The list of a program: its name, one more account, what overrides them and each of them.
    fn program(&mut self, program: &Program, cx: &mut Context<Self>) -> Section {
        let p = palette(cx);
        let now = cx.background_executor().now();
        let reduce = cx.reduce_motion();
        let provider = program.provider.clone();
        let rows = self.rows.entry(provider.clone()).or_default();
        rows.sync(
            program
                .accounts
                .iter()
                .map(|account| (account.name.clone(), account.clone())),
            now,
            reduce,
        );
        let count = rows.len();
        let drawn: Vec<_> = rows
            .rows()
            .map(|row| (row.key.to_owned(), row.placement, row.value.clone()))
            .collect();
        let mut list = ListCard::new(ElementId::Name(format!("account-list-{provider}").into()));
        for (key, placement, account) in drawn {
            let row = self.row(program, &account, cx);
            let item = ElementId::Name(format!("account-item-{provider}-{key}").into());
            list = list.item(item, placement, row);
        }
        let key_id = format!("accounts-api-key-{provider}");
        let api_key = presence_of(
            ElementId::Name(format!("{key_id}-block").into()),
            (program.api_key.as_deref()).map(|name| {
                let line = match program.sign_in.key_overrides {
                    true => api_key_line(name, &program.title),
                    false => api_key_beside_line(name, &program.title),
                };
                SharedString::from(line)
            }),
            move |said| {
                div()
                    .id(ElementId::Name(key_id.into()))
                    .reads(said.clone())
                    .text_detail()
                    .text_color(p.wait_ink())
                    .child(said)
                    .test_support()
                    .into_any_element()
            },
        )
        .space(space::MD);
        let new = ElementId::Name(format!("account-new-{provider}").into());
        Section::new(
            ElementId::Name(format!("accounts-{provider}").into()),
            SharedString::from(program.title.clone()),
        )
        .count(count.to_string())
        .action(
            Button::secondary(new, "Add an account")
                .leading(Icon::Plus)
                .on_click(cx.listener(move |this, _, window, cx| this.add(&provider, window, cx))),
        )
        .child(
            stack(space::MD)
                .child(api_key)
                .child(spaced(space::MD, list)),
        )
    }

    /// The confirmation of a removal.
    fn confirm(&self, cx: &mut Context<Self>) -> gpui_design_system::Confirm {
        let (provider, name) = self.asked.clone();
        let (this, again) = (cx.entity().downgrade(), cx.entity().downgrade());
        crate::dialogs::confirm(
            "account-removal",
            format!("Remove the account {name}?"),
            self.confirming.is_some(),
            cx,
        )
        .sentence(
            "New sessions can no longer start on it; sessions running on it keep it. Its folder \
             and its sign-in stay.",
        )
        .action("Remove account")
        .on_confirm(move |_, cx| {
            let name = name.clone();
            this.update(cx, |this, cx| this.remove(&provider, &name, cx))
                .ok();
        })
        .on_cancel(move |_, cx| {
            again
                .update(cx, |this, cx| {
                    this.confirming = None;
                    cx.notify();
                })
                .ok();
        })
    }

    /// The dialog an account is added in, drawn by the window's host: open while adding. A
    /// refusal is said under its fields, and the dialog stays.
    pub fn dialog(this: &Entity<Self>, window: &mut Window, cx: &mut App) -> Modal {
        let open = this.read(cx).form.is_open();
        let closed = this.downgrade();
        let program = this.read(cx).form.on().cloned();
        let adding = this.read(cx).adding.clone();
        let title = format!("New {adding} account");
        let modal = crate::dialogs::modal_of(MODAL, title, open, this, cx)
            .sentence(dialog_sentence(&adding))
            .on_close(move |_, cx| {
                closed.update(cx, |this, cx| this.close(cx)).ok();
            });
        let s = this.read(cx);
        // Made as it opens (`add`).
        let Some((fields, program)) = s.fields.as_ref().zip(program) else {
            return modal;
        };
        let (name, folder) = (fields.name.clone(), fields.folder.clone());
        // The command to sign in, once it can name the folder: it unfolds, and follows what is typed.
        let typed = folder.read(cx).value().trim().to_owned();
        let command = (!typed.is_empty()).then(|| program.sign_in.line(Some(&typed)));
        let p = palette(cx);
        let label = format!(
            "Once it is added, run this in a terminal{}",
            program.sign_in.then
        );
        let command = presence_of(
            "account-new-sign-in-block",
            command.map(SharedString::from),
            move |command| {
                let row =
                    crate::programs::command_row("account-new-sign-in".to_owned(), command, p);
                Field::new("account-new-sign-in-field", label, row).into_any_element()
            },
        )
        .space(space::LG);
        modal
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(space::LG)
                            .child(Field::new(
                                "account-name-field",
                                "Name",
                                boxed_short("account-name", Input::new(&name), cx),
                            ))
                            .child(
                                Field::new(
                                    "account-folder-field",
                                    "Folder",
                                    boxed("account-folder", Input::new(&folder), cx),
                                )
                                .hint("A folder of this machine, kept for this account alone."),
                            ),
                    )
                    .child(command)
                    .child(problem_line(
                        "account-error",
                        s.form_error.clone(),
                        space::LG,
                        cx,
                    )),
            )
            .action(
                Button::primary("account-add", "Add")
                    .disabled(s.form.is_waiting())
                    .on_click(window.listener_for(this, |this, _, _, cx| this.save(cx))),
            )
    }
}

/// How much of each limit of an account is used, and when it resets, each with its bar: those the
/// account has and no other, some plans having the week alone. `windows` as the daemon gave them.
fn limits(id: &str, windows: &str, p: gpui_design_system::Palette) -> AnyElement {
    let windows: Vec<Value> = serde_json::from_str(windows).unwrap_or_default();
    let bars = windows.iter().enumerate().filter_map(|(at, window)| {
        let used = window["used_percent"].as_u64()?;
        let words =
            flottille_core::provider::limits_said(&json!([window]), crate::shell::now_ms())?;
        let id = format!("{id}-{at}");
        let ink = if used >= 100 { p.wait_ink() } else { p.mute };
        let named = ElementId::Name(id.clone().into());
        // Its numbers move while it stays: they fade.
        let words = changing(
            ElementId::Name(format!("{id}-change").into()),
            words,
            move |words| {
                div()
                    .id(named)
                    .reads(words.clone())
                    .text_detail()
                    .text_color(ink)
                    .child(words)
                    .test_support()
                    .into_any_element()
            },
        );
        let share = used.min(100) as f64 / 100.;
        Some(
            div()
                .flex_1()
                .min_w(px(240.))
                .flex()
                .flex_col()
                .gap(space::XS)
                .child(words)
                .child(crate::usage::meter(&id, share)),
        )
    });
    div()
        .flex()
        .flex_wrap()
        .gap(space::MD)
        .children(bars)
        .into_any_element()
}

impl Render for AccountsSection {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let now = cx.background_executor().now();
        let reduce = cx.reduce_motion();
        let listed = self.listed.clone().unwrap_or_default();
        let none = listed.is_empty();
        self.programs.sync(
            listed
                .into_iter()
                .map(|program| (program.provider.clone(), program)),
            now,
            reduce,
        );
        let drawn: Vec<_> = self
            .programs
            .rows()
            .map(|row| (row.key.to_owned(), row.placement, row.value.clone()))
            .collect();
        let mut programs = stack(space::LG).child(
            presence(
                "accounts-empty-block",
                none,
                EmptyLine::new(
                    "accounts-empty",
                    crate::glyphs::PROGRAM,
                    "No program is on: turn one on above to have its accounts here.",
                ),
            )
            .space(space::LG),
        );
        for (key, placement, program) in drawn {
            // The space above it is its own: it folds away with it.
            let list = spaced(space::LG, self.program(&program, cx));
            let item = ElementId::Name(format!("accounts-item-{key}").into());
            programs = programs.child(Item::new(item, placement, list));
        }
        let section = Section::new("accounts", "Accounts")
            .sentence(SENTENCE)
            .child(programs);
        div()
            .text_color(p.text)
            .child(section)
            .child(self.confirm(cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_with_a_space_is_quoted_in_the_command_that_signs_in() {
        let codex = json!({"variable": "CODEX_HOME", "command": "codex login", "then": ""});
        let line = |folder: &str| SignIn::of(&codex).line(Some(folder));
        assert_eq!(
            line("~/.codex-work"),
            "CODEX_HOME=~/.codex-work codex login"
        );
        assert_eq!(line("~/my work"), "CODEX_HOME=~/'my work' codex login");
        assert_eq!(
            line("/srv/sam's"),
            r"CODEX_HOME='/srv/sam'\''s' codex login"
        );
    }

    #[test]
    fn a_daemon_of_before_gives_the_accounts_of_one_program_and_its_command() {
        let of = |name: &str, accounts: Value| json!({"name": name, "title": name, "enabled": true, "accounts": accounts});
        let account =
            json!({"name": "Work", "folder": "/srv/work", "signed_in": false, "active": true});
        let providers = |list: Value| Providers::of(Ok(&json!({"providers": list})));
        let listed = Program::list(&providers(json!([
            of("claude", json!([account])),
            of("codex", Value::Null)
        ])))
        .unwrap();
        let named: Vec<_> = listed.iter().map(|one| one.provider.as_str()).collect();
        assert_eq!(named, ["claude"]);
        let account = &listed[0].accounts[0];
        assert_eq!(
            account.sign_in_command(&listed[0].sign_in),
            "CLAUDE_CONFIG_DIR=/srv/work claude"
        );
        assert_eq!(account.limits, Vec::<Value>::new());
        // One of before the accounts has no section at all; one whose programs are off, an empty one.
        assert_eq!(
            Program::list(&providers(json!([of("claude", Value::Null)]))),
            None
        );
        let mut off = of("claude", json!([account.name]));
        off["enabled"] = false.into();
        assert_eq!(Program::list(&providers(json!([off]))), Some(Vec::new()));
    }
}

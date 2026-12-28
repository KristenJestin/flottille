//! Claude's accounts, in Settings, Agents (#1772, `docs/agents.md`, "Accounts"): each a folder
//! where Claude Code keeps its sign-in, by a name. The section lists them with whether each is
//! signed in (its presence only, as the daemon of the machine shown checks it), offers the
//! command that signs one in, in a terminal, and the choice of the account new sessions start on.
//! The window writes nothing itself: an add, a removal and the choice are the daemon's
//! (`provider.add_account`, `provider.remove_account`, `provider.set_account`), and the section
//! shows the list `provider.list` gives next.

use std::collections::HashMap;

use gpui_design_system::{
    Button, Field, Icon, ListCard, ListRow, Listing, Menu, Modal, Section, Select, SelectOption,
    Toast, icon, palette, presence, presence_of, space, toast,
};
use gpui_kit::base::input::{Input, InputEvent, InputState};
use gpui_kit::{
    App, Context, ElementId, Entity, FocusHandle, Focusable as _, InteractiveElement as _,
    IntoElement, ParentElement, Render, SharedString, Styled, Subscription, TestSupportExt as _,
    Window, div, px,
};
use serde_json::Value;

use crate::a11y::Told as _;
use crate::actions::{AccountWrite, Command};
use crate::commands::{
    ShellOf, boxed, boxed_short, line_field, menu_of, perform_later, problem_line, section_blocks,
    stack,
};
use crate::modals::Modals;
use crate::opening::{For, Opened};

/// The id of the dialog an account is added in, the one the window's host holds.
pub const MODAL: &str = "account-modal";

/// What the section says under its title.
pub const SENTENCE: &str = "Each account is a folder where Claude Code keeps its sign-in. New \
                            sessions start on the one you choose; a running session keeps its own.";

/// What the dialog says under its title.
pub const DIALOG_SENTENCE: &str = "A folder of its own where Claude Code keeps this account's \
                                   sign-in. Sign it in in a terminal: Flottille only checks that \
                                   it is signed in.";

/// The label of the choice of the active account.
pub const ACTIVE_LABEL: &str = "New sessions start on";

/// What the section says while a sign-in variable is set where the daemon runs: Claude Code signs
/// in with it, whatever the account (`docs/agents.md`, "Accounts").
pub fn api_key_line(name: &str) -> String {
    format!(
        "{name} is set where Flottille runs: every session signs in with it, whichever account \
         it starts on."
    )
}

/// An account as `provider.list` gives it.
#[derive(Clone, Debug, PartialEq)]
pub struct Account {
    pub name: String,
    /// The folder Claude Code keeps its sign-in in, on the machine shown.
    pub folder: Option<String>,
    pub signed_in: bool,
    pub active: bool,
}

impl Account {
    pub fn of(value: &Value) -> Account {
        Account {
            name: value["name"].as_str().unwrap_or_default().to_owned(),
            folder: value["folder"].as_str().map(str::to_owned),
            signed_in: value["signed_in"] == true,
            active: value["active"] == true,
        }
    }

    /// The first account: the folder Claude Code uses on its own, which stays.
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
    pub fn said(&self) -> &'static str {
        match self.signed_in {
            true => "Signed in",
            false => "Not signed in: run this in a terminal, then /login",
        }
    }

    /// The command that signs it in, in a terminal: Claude Code in its folder.
    pub fn sign_in_command(&self) -> String {
        match self.first() {
            true => "claude".to_owned(),
            false => format!("CLAUDE_CONFIG_DIR={} claude", self.place()),
        }
    }
}

/// What a write was, for the toast its answer says.
#[derive(Clone, Debug, PartialEq)]
pub enum Writing {
    Added(String),
    Removed(String),
    Chosen(String),
}

struct Fields {
    name: Entity<InputState>,
    folder: Entity<InputState>,
}

pub struct AccountsSection {
    shell: ShellOf,
    /// The window's host, which draws the dialog.
    modals: Entity<Modals>,
    /// The accounts as the daemon listed them; `None` for a daemon that lists none.
    listed: Option<Vec<Account>>,
    /// The sign-in variable set where the daemon runs, by its name: it overrides every account.
    api_key: Option<String>,
    /// The rows as drawn: a removed account folds away before it is gone.
    rows: Listing<Account>,
    menus: HashMap<String, Entity<Menu>>,
    form: Opened,
    fields: Option<Fields>,
    /// A choice or a removal the daemon has not answered yet.
    changing: bool,
    form_error: Option<SharedString>,
    /// The account whose removal is asked.
    confirming: Option<String>,
    /// What the confirmation names, kept while it fades away.
    asked: String,
    _subscriptions: Vec<Subscription>,
}

impl AccountsSection {
    pub fn new(shell: ShellOf, modals: Entity<Modals>) -> Self {
        Self {
            shell,
            modals,
            listed: None,
            api_key: None,
            rows: Listing::default(),
            menus: HashMap::new(),
            form: Opened::default(),
            fields: None,
            changing: false,
            form_error: None,
            confirming: None,
            asked: String::new(),
            _subscriptions: Vec::new(),
        }
    }

    pub fn accounts(&self) -> Option<&[Account]> {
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

    /// Claude's accounts as `provider.list` gave them; nothing is drawn again when they are what
    /// was drawn.
    pub fn set(
        &mut self,
        listed: Option<Vec<Account>>,
        api_key: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.listed != listed || self.api_key != api_key {
            self.listed = listed;
            self.api_key = api_key;
            cx.notify();
        }
    }

    fn fields(&mut self, window: &mut Window, cx: &mut Context<Self>) -> &Fields {
        if self.fields.is_none() {
            let name = line_field("Work", window, cx);
            let folder = line_field("~/.claude-work", window, cx);
            for input in [&name, &folder] {
                self._subscriptions
                    .push(cx.subscribe(input, |this, _, event, cx| match event {
                        // A refusal goes once what it was about changes.
                        InputEvent::Change => {
                            if this.form_error.take().is_some() {
                                cx.notify();
                            }
                        }
                        InputEvent::PressEnter { .. } => this.save(cx),
                        _ => {}
                    }));
            }
            self.fields = Some(Fields { name, folder });
        }
        self.fields.as_ref().expect("made above")
    }

    /// Opens the dialog, empty, the caret in the name.
    pub fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let fields = self.fields(window, cx);
        let (name, folder) = (fields.name.clone(), fields.folder.clone());
        name.update(cx, |f, cx| f.set_value("", window, cx));
        folder.update(cx, |f, cx| f.set_value("", window, cx));
        let focus = name.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        self.form.open(());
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
    fn write(&mut self, write: AccountWrite, writing: Writing, cx: &mut Context<Self>) {
        if self.changing {
            return;
        }
        self.changing = true;
        let asked = For::no_form(writing);
        perform_later(&self.shell, Command::AccountWrite { write, asked }, cx);
        cx.notify();
    }

    /// Adds the account typed in the dialog.
    pub fn save(&mut self, cx: &mut Context<Self>) {
        let Some(fields) = self.fields.as_ref().filter(|_| !self.form.is_waiting()) else {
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
        perform_later(&self.shell, Command::AccountWrite { write, asked }, cx);
        cx.notify();
    }

    /// Chooses the account new sessions start on.
    pub fn choose(&mut self, name: &str, cx: &mut Context<Self>) {
        let active = self.listed.iter().flatten().find(|account| account.active);
        if active.is_some_and(|account| account.name == name) {
            return;
        }
        let write = AccountWrite::Choose {
            name: name.to_owned(),
        };
        self.write(write, Writing::Chosen(name.to_owned()), cx);
    }

    /// Asks to remove, in a confirmation; called again from it, removes.
    pub fn remove(&mut self, name: &str, cx: &mut Context<Self>) {
        if self.confirming.as_deref() != Some(name) {
            self.confirming = Some(name.to_owned());
            self.asked = name.to_owned();
            cx.notify();
            return;
        }
        self.confirming = None;
        let write = AccountWrite::Remove {
            name: name.to_owned(),
        };
        self.write(write, Writing::Removed(name.to_owned()), cx);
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
                let said = match writing {
                    Writing::Added(name) => Toast::success(format!("Account {name} added"))
                        .detail("Sign it in in a terminal: new sessions can then start on it."),
                    Writing::Removed(name) => Toast::success(format!("Account {name} removed"))
                        .detail("Its folder and its sign-in stay where they are."),
                    Writing::Chosen(name) => {
                        Toast::success(format!("New sessions start on {name}")).detail(match bots {
                            0 => "Running sessions keep their own account.",
                            _ => "Running sessions keep theirs, bots on the active one follow.",
                        })
                    }
                };
                toast(said, cx);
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
            (Err(why), Writing::Chosen(_)) => toast(
                Toast::failure("The account new sessions start on did not change").detail(why),
                cx,
            ),
        }
        cx.notify();
    }

    fn menu(&mut self, name: &str, cx: &mut Context<Self>) -> Entity<Menu> {
        let this = cx.entity().downgrade();
        menu_of(&mut self.menus, "account", name, cx, move |name, menu| {
            let to_remove = name.to_owned();
            menu.danger(
                format!("remove-account-{name}"),
                "Remove…",
                move |_, cx| {
                    this.update(cx, |this, cx| this.remove(&to_remove, cx)).ok();
                },
            )
        })
    }

    fn row(&mut self, account: &Account, cx: &mut Context<Self>) -> ListRow {
        let p = palette(cx);
        let key = account.name.clone();
        let mut row = ListRow::new(
            ElementId::Name(format!("account-{key}").into()),
            SharedString::from(account.name.clone()),
        )
        .leading(
            icon(crate::glyphs::PERSON)
                .size(px(15.))
                .text_color(if account.signed_in { p.ok } else { p.wait }),
        )
        .tag(SharedString::from(account.place()))
        .line(account.said());
        // The command unfolds under the row while it is not signed in, and folds away once it is.
        row = row.below(
            presence(
                ElementId::Name(format!("account-sign-in-{key}-block").into()),
                !account.signed_in,
                crate::programs::command_row(
                    format!("account-sign-in-{key}"),
                    SharedString::from(account.sign_in_command()),
                    p,
                ),
            )
            .space(space::SM),
        );
        if !account.first() {
            row = row.more(self.menu(&key, cx));
        }
        row
    }

    /// The confirmation of a removal.
    fn confirm(&self, cx: &mut Context<Self>) -> gpui_design_system::Confirm {
        let name = self.asked.clone();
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
            this.update(cx, |this, cx| this.remove(&name, cx)).ok();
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
        let modal = crate::dialogs::modal_of(MODAL, "New account", open, this, cx)
            .sentence(DIALOG_SENTENCE)
            .on_close(move |_, cx| {
                closed.update(cx, |this, cx| this.close(cx)).ok();
            });
        let s = this.read(cx);
        // Made as it opens (`add`).
        let Some(fields) = s.fields.as_ref().filter(|_| s.form.is_open()) else {
            return modal;
        };
        let (name, folder) = (fields.name.clone(), fields.folder.clone());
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

impl Render for AccountsSection {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let now = cx.background_executor().now();
        let reduce = cx.reduce_motion();
        let listed = self.listed.clone().unwrap_or_default();
        self.rows.sync(
            listed
                .iter()
                .map(|account| (account.name.clone(), account.clone())),
            now,
            reduce,
        );
        let drawn: Vec<_> = self
            .rows
            .rows()
            .map(|row| (row.key.to_owned(), row.placement, row.value.clone()))
            .collect();
        let mut list = ListCard::new("account-list");
        for (key, placement, account) in drawn {
            let row = self.row(&account, cx);
            list = list.item(
                ElementId::Name(format!("account-item-{key}").into()),
                placement,
                row,
            );
        }
        // The choice is there once there is one to make: it unfolds with the second account.
        let chosen = listed
            .iter()
            .position(|account| account.active)
            .unwrap_or_default();
        let names: Vec<String> = listed.iter().map(|a| a.name.clone()).collect();
        let select = {
            let this = cx.entity().downgrade();
            let names = names.clone();
            Select::new(
                "account-active",
                listed
                    .iter()
                    .map(|account| SelectOption::new(account.name.clone(), account.name.clone())),
                chosen,
            )
            .fit()
            .disabled(self.changing)
            .on_choose(move |at, _, cx| {
                if let Some(name) = names.get(at).cloned() {
                    this.update(cx, |this, cx| this.choose(&name, cx)).ok();
                }
            })
        };
        let count = listed.len();
        let section = Section::new("accounts", "Claude accounts")
            .count(count.to_string())
            .sentence(SENTENCE)
            .action(
                Button::secondary("account-new", "New account")
                    .leading(Icon::Plus)
                    .on_click(cx.listener(|this, _, window, cx| this.add(window, cx))),
            )
            .child(section_blocks(
                "accounts-blocks",
                self.listed.is_some(),
                space::MD,
                stack(space::MD)
                    .child(
                        presence_of(
                            "accounts-api-key-block",
                            self.api_key
                                .as_deref()
                                .map(api_key_line)
                                .map(SharedString::from),
                            move |said| {
                                div()
                                    .id("accounts-api-key")
                                    .reads(said.clone())
                                    .text_size(px(12.5))
                                    .text_color(p.wait)
                                    .child(said)
                                    .test_support()
                                    .into_any_element()
                            },
                        )
                        .space(space::MD),
                    )
                    .child(
                        presence(
                            "account-active-block",
                            count > 1,
                            Field::new("account-active-field", ACTIVE_LABEL, select),
                        )
                        .space(space::MD),
                    )
                    .child(presence("account-list-block", count > 0, list).space(space::MD)),
            ));
        div()
            .text_color(p.text)
            .child(section)
            .child(self.confirm(cx))
    }
}

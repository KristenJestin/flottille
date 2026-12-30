//! What an agent asks of the vault or of a connection, opened where the user answers it.

use gpui_kit::{Context, Entity, Window};

use super::Shell;
use crate::actions::Command;
use crate::extensions::connection_request::ConnectionRequest;
use crate::vault::VaultSection;

impl Shell {
    /// "New entry", the vault's dialog prefilled with `prefill` (a project's Tracker, a project's
    /// Vault tab), `why` the agent's reason when it is one. It opens over the page the user is
    /// on, and closing it leaves them there.
    pub fn add_vault_entry(
        &mut self,
        prefill: &crate::vault::VaultEntry,
        why: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let vault = self.vault(cx);
        vault.update(cx, |vault, cx| {
            vault.add_prefilled(prefill, why, window, cx)
        });
    }

    /// A row of a project's Vault tab: the entry in its own dialog, over the tab. An entry gone
    /// since the row was drawn leaves nothing to open.
    pub fn replace_vault_entry_for(
        &mut self,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let vault = self.vault(cx);
        vault.update(cx, |vault, cx| vault.replace_of_project(name, window, cx));
    }

    /// An agent's request for a vault entry, from its card: a new entry prefilled with it, over
    /// the session.
    pub fn add_asked_vault_entry(
        &mut self,
        entry: crate::vault::VaultEntry,
        why: String,
        host: Option<String>,
        connection: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let machine = self.pages_machine();
        self.add_asked_vault_entry_on(machine, entry, why, host, connection, window, cx);
    }

    /// The same for a request of `machine` (`None`: this one), whichever machine is in front: the
    /// form is that machine's vault's, and the secret is kept there (`docs/vault.md`).
    #[allow(clippy::too_many_arguments)]
    pub fn add_asked_vault_entry_on(
        &mut self,
        machine: Option<String>,
        entry: crate::vault::VaultEntry,
        why: String,
        host: Option<String>,
        connection: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(vault) = self.vault_reached(machine, window, cx) else {
            return;
        };
        vault.update(cx, |vault, cx| {
            vault.add_asked(&entry, why, host, connection, window, cx)
        });
    }

    /// The vault's section of `machine` (`None`: this one), its pages made the first time.
    fn vault_reached(
        &mut self,
        machine: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<VaultSection>> {
        self.ensure_pages(machine.as_deref(), window, cx);
        self.vault_on(machine.as_deref(), cx)
    }

    /// "New entry…" on the dialog of an agent's request to write a connection, which names the
    /// entry `name` that is not made: a new entry named so, its address the `host` the request
    /// sends it to, stacked over the request's dialog, which reads the request again once it is
    /// saved.
    pub fn add_vault_entry_for_request(
        &mut self,
        number: u64,
        machine: Option<String>,
        name: &str,
        host: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The vault of the request's machine, whichever machine is in front (#1271).
        let Some(vault) = self
            .settings_on(&machine)
            .map(|page| page.read(cx).vault().clone())
        else {
            return;
        };
        vault.update(cx, |vault, cx| {
            vault.add_for_request(number, name, host, window, cx)
        });
    }

    /// An agent's proposed edit of a vault entry, from its card's Edit: the entry's own form with
    /// it, over the session.
    pub fn edit_proposed_vault_entry(
        &mut self,
        entry: crate::vault::VaultEntry,
        why: String,
        host: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let machine = self.pages_machine();
        self.edit_proposed_vault_entry_on(machine, entry, why, host, None, window, cx);
    }

    /// The same for a proposal of `machine` (`None`: this one): the form of that machine's vault.
    /// `rename`, the new name it proposes, if it renames the entry.
    #[allow(clippy::too_many_arguments)]
    pub fn edit_proposed_vault_entry_on(
        &mut self,
        machine: Option<String>,
        entry: crate::vault::VaultEntry,
        why: String,
        host: Option<String>,
        rename: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(vault) = self.vault_reached(machine, window, cx) else {
            return;
        };
        vault.update(cx, |vault, cx| {
            vault.edit_proposed(&entry, why, host, rename, window, cx)
        });
    }

    /// Accept of the card of the proposal `ask` of `machine` (`None`: this one), `done` the toast
    /// once it is taken: sent once to that machine, its buttons disabled until it answers.
    pub fn accept_vault_ask_on(
        &mut self,
        machine: Option<String>,
        ask: u64,
        done: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ensure_pages(machine.as_deref(), window, cx);
        if self.dismissing.insert((machine.clone(), ask)) {
            self.perform_on(machine.as_deref(), Command::VaultAccept { ask, done });
            cx.notify();
        }
    }

    /// Whether an answer to the request `ask` of the pages' machine (Accept or Dismiss) was sent
    /// and not refused.
    pub fn is_answering(&self, ask: u64) -> bool {
        self.is_answering_on(&self.pages_machine(), ask)
    }

    /// Whether an answer to the request `ask` of `machine` (`None`: this one) was sent and not
    /// refused.
    pub fn is_answering_on(&self, machine: &Option<String>, ask: u64) -> bool {
        self.dismissing.contains(&(machine.clone(), ask))
    }

    /// Dismiss of the card of the request `ask` of `machine` (`None`: this one) for a vault
    /// entry: sent once to that machine, Dismiss disabled until it answers.
    pub fn dismiss_vault_ask_on(
        &mut self,
        machine: Option<String>,
        ask: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ensure_pages(machine.as_deref(), window, cx);
        if self.dismissing.insert((machine.clone(), ask)) {
            self.perform_on(machine.as_deref(), Command::VaultDismiss { ask });
            cx.notify();
        }
    }

    /// Whether the dismissal of the request `ask` of the pages' machine was sent and not refused.
    pub fn is_dismissing(&self, ask: u64) -> bool {
        self.is_answering(ask)
    }

    /// Opens the dialog of an agent's request to write a connection.
    /// It reads and answers the request on the machine of the pages that open it.
    pub fn open_connection_request(&mut self, number: u64, cx: &mut Context<Self>) {
        let machine = self.pages_machine();
        self.open_connection_request_on(number, machine, cx);
    }

    /// Opens the dialog of the request `number` of `machine` (`None`: this one).
    pub(crate) fn open_connection_request_on(
        &mut self,
        number: u64,
        machine: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.connection_request
            .update(cx, |dialog, cx| dialog.open(number, machine, cx));
    }

    /// The review of the connection `name`, over the page the user is on (the kit's modal, as
    /// the form's Save leads to it).
    pub fn review_connection(&mut self, name: &str, cx: &mut Context<Self>) {
        let section = self.connections(cx);
        section.update(cx, |section, cx| {
            section.open_review_after_request(name, cx)
        });
    }

    /// "Review" on a request's dialog: the review of the connection `name` of the request's
    /// `machine`, whichever machine is in front.
    pub fn review_connection_on(
        &mut self,
        machine: Option<String>,
        name: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(section) = self
            .settings_on(&machine)
            .map(|page| page.read(cx).connections().clone())
        else {
            return;
        };
        section.update(cx, |section, cx| {
            section.open_review_after_request(name, cx)
        });
    }

    /// The dialog of an agent's request to write a connection.
    pub fn connection_request(&self) -> &Entity<ConnectionRequest> {
        &self.connection_request
    }

    /// "Edit" on a request's dialog: the server's form filled with the agent's values, over the
    /// page the user is on, whose Save answers the request `number`.
    pub fn answer_connection_request(
        &mut self,
        number: u64,
        machine: Option<String>,
        server: &crate::extensions::connections::Server,
        adding: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The form of the request's machine (`None`: this one), whichever machine is in front:
        // the dialog says which, as it is being updated.
        let Some(section) = self
            .settings_on(&machine)
            .map(|page| page.read(cx).connections().clone())
        else {
            return;
        };
        section.update(cx, |section, cx| {
            section.answer_request(number, server, adding, window, cx)
        });
    }
}

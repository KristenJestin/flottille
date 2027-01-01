//! A request for a vault entry (`docs/vault.md`, "Asking the user for an entry"): an agent needs
//! an entry the vault lacks and asked the user to add it. It waits on the user, so its card is in
//! the stack above the field (`waiting.rs`), the one place that says the user is needed; the
//! conversation only records it, in one quiet line (`line`) that says it was asked and, later, how
//! it ended.
//!
//! The card says what was prefilled (by the agent, or by the feature that names the entry), the
//! host the secret will go to on its own line (the daemon's reading of the URL, a login's, never
//! the window's), the project and the agent's reason. It holds no field: "New entry" opens
//! Settings, Vault's own form of a new entry, prefilled, where the user changes what they want and
//! types the secret; Dismiss closes the request. It folds away once the daemon says the request
//! was answered.
//!
//! An agent's proposed edit of an entry that exists is the same request and the same card
//! (`docs/vault.md`, "Proposing an edit of an entry"): each field changed on a line of its own,
//! before → after, then Dismiss, Edit (the entry's own form, prefilled with the proposal) and
//! Accept (the daemon applies it as the user's Save would, the secret kept).
//!
//! A proposal to remove an entry, or to merge one into another, is the same card again, with only
//! Dismiss and Accept: the entry and what uses it, or what the entry kept becomes and whether the
//! two secrets are the same (the daemon's word, said to the user alone).

use gpui_design_system::{Button, Palette, presence, space};
use gpui_kit::{
    AnyElement, ElementId, InteractiveElement, IntoElement, ParentElement, SharedString, Styled,
    TestSupportExt as _, WeakEntity, div,
};

use crate::a11y::Told as _;
use crate::conversation::{VaultAsk, VaultChange, VaultProposal};
use crate::design::Scale as _;
use crate::sentences::say;
use crate::session::RequestKey;
use crate::shell::Shell;
use crate::vault::{EVERY_PROJECT, VaultEntry};

/// The entry the form opens with: what the request prefilled, the user's to change.
fn prefilled(ask: &VaultAsk) -> VaultEntry {
    // A group the proposal clears is an empty one: the form keeps the entry's own otherwise.
    let group = match ask.edit.iter().find(|change| change.field == "group") {
        Some(change) => Some(change.after.clone().unwrap_or_default()),
        None => ask.group.clone(),
    };
    VaultEntry {
        name: ask.name.clone(),
        description: ask.description.clone(),
        url: ask.url.clone(),
        more_urls: ask.more_urls.clone(),
        username: ask.username.clone(),
        project: (!ask.every).then(|| ask.project.clone()),
        bound: ask.bound.clone(),
        // The form is told by `connection`, which `add_asked` hands it.
        every_project_only: false,
        shared_from: None,
        group,
    }
}

/// The new name a proposed edit gives the entry, if it renames it.
fn renamed(ask: &VaultAsk) -> Option<String> {
    ask.edit
        .iter()
        .find(|change| change.field == "name")
        .and_then(|change| change.after.clone())
}

/// The conversation's record of a request: one quiet line, with no button, that fades in. While
/// the request waits it says so, the card being above the field; once answered, how it ended.
pub fn line(at: usize, ask: &VaultAsk, p: Palette) -> AnyElement {
    let said = SharedString::from(ask.said());
    let id = |part: &str| ElementId::Name(format!("row-{at}-vault-ask-{part}").into());
    // Cut at the card's edge when the entry's name is long: the whole line is its label.
    let line = div()
        .id(id("line"))
        .flex()
        .mono_code()
        .text_color(p.faint)
        .reads(said.clone())
        .child(
            div()
                .id(id("line-text"))
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(said)
                .test_support(),
        )
        .test_support();
    div()
        .id(id("record"))
        .child(presence(id("line-shown"), true, line))
        .into_any_element()
}

/// How a line of the card is named: `vault-ask-<key>-<part>`: its number for the page's machine.
pub fn part(key: &RequestKey, part: &str) -> ElementId {
    ElementId::Name(format!("vault-ask-{key}-{part}").into())
}

/// A labelled line of the card, its visible words said as its label. The label stands beside
/// its value, or above it when the value is a sentence the card's narrow width would wrap into
/// a tall column, which pushes the buttons out of the rail's sight.
fn labelled(
    key: &RequestKey,
    name: &str,
    label: &str,
    value: &str,
    stacked: bool,
    p: Palette,
) -> AnyElement {
    let said = format!("{label}: {value}");
    let line = div()
        .id(part(key, name))
        .flex()
        .text_detail()
        .reads(SharedString::from(said));
    match stacked {
        true => line.flex_col().gap(space::XS),
        false => line.gap(space::SM),
    }
    .child(
        div()
            .flex_none()
            .text_color(p.mute)
            .child(SharedString::from(label.to_owned())),
    )
    .child(div().min_w_0().child(SharedString::from(value.to_owned())))
    .test_support()
    .into_any_element()
}

/// Whose entry it will be, as the form saves it: an entry a connection's server is given is every
/// project's, and the card says why; a login's keeps the project asked.
fn project_said(ask: &VaultAsk) -> String {
    match (&ask.connection, ask.every) {
        (Some(connection), _) => format!("For the connection {connection} (every project)"),
        (None, true) => EVERY_PROJECT.to_owned(),
        (None, false) => ask.project.clone(),
    }
}

/// A field changed, as its line says it: its label and before → after, an empty side said so.
fn change_said(change: &VaultChange) -> (&'static str, String) {
    let label = match change.field.as_str() {
        "name" => "Name",
        "group" => "Group",
        "url" => "URL",
        "username" => "Username",
        "description" => "What it is for",
        "project" => "Project",
        _ => "For",
    };
    let side = |side: &Option<String>| match (change.field.as_str(), side.as_deref()) {
        ("project", None) => EVERY_PROJECT.to_owned(),
        (_, None) => "(empty)".to_owned(),
        ("for", Some(bound)) => {
            flottille_core::vault::use_said(bound).unwrap_or_else(|| bound.to_owned())
        }
        (_, Some(value)) => value.to_owned(),
    };
    (
        label,
        say!(
            "vault_ask.changed",
            from = side(&change.before),
            to = side(&change.after)
        ),
    )
}

/// What the card of a proposed merge says of the two secrets, compared by the daemon.
pub fn secrets_said(keep: &str, same: Option<bool>) -> String {
    match same {
        Some(true) => "Same secret".to_owned(),
        Some(false) => format!("The secrets differ: {keep}'s is kept"),
        None => {
            "Whether the secrets are the same cannot be told now: your computer's password store is locked".to_owned()
        }
    }
}

/// The lines the compact card shows: the entry, where its secret goes, the project, the reason.
/// A proposed edit shows each field changed, before → after, instead of the project; a proposed
/// removal, the entry and what uses it; a proposed merge, what the entry kept becomes and whether
/// the two secrets are the same.
pub fn lines(key: &RequestKey, ask: &VaultAsk, p: Palette) -> Vec<AnyElement> {
    let mut lines = match &ask.proposal {
        Some(VaultProposal::Merge { remove, .. }) => vec![
            labelled(key, "name", "Keep", &ask.name, false, p),
            labelled(key, "remove", "Remove", remove, false, p),
        ],
        _ => vec![labelled(key, "name", "Entry", &ask.name, false, p)],
    };
    if let Some(VaultProposal::Remove { used_by }) = &ask.proposal {
        if let Some(group) = ask.group.as_deref() {
            lines.push(labelled(key, "group", "Group", group, false, p));
        }
        let urls: Vec<&String> = ask.url.iter().chain(&ask.more_urls).collect();
        if !urls.is_empty() {
            let urls = urls
                .iter()
                .map(|url| url.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            lines.push(labelled(key, "urls", "URL", &urls, true, p));
        }
        if let Some(username) = ask.username.as_deref() {
            lines.push(labelled(key, "username", "Username", username, false, p));
        }
        let used = match used_by.is_empty() {
            true => "Nothing".to_owned(),
            false => used_by.join(", "),
        };
        lines.push(labelled(key, "used-by", "Used by", &used, false, p));
        lines.push(labelled(key, "why", "Why", &ask.why, false, p));
        return lines;
    }
    for change in &ask.edit {
        let (label, said) = change_said(change);
        // An address or a sentence is too long to stand beside its label.
        let stacked = matches!(change.field.as_str(), "url" | "description");
        let name = format!("change-{}", change.field);
        lines.push(labelled(key, &name, label, &said, stacked, p));
    }
    // Each host a new address sends the secret to; a request of before names the first alone.
    let hosts = match ask.hosts.is_empty() {
        true => ask.host.iter().cloned().collect(),
        false => ask.hosts.clone(),
    };
    for (at, host) in hosts.iter().enumerate() {
        let name = match at {
            0 => "host".to_owned(),
            at => format!("host-{at}"),
        };
        lines.push(labelled(key, &name, "Goes to", host, false, p));
    }
    if let Some(VaultProposal::Merge { same_secret, .. }) = &ask.proposal {
        let said = secrets_said(&ask.name, *same_secret);
        lines.push(labelled(key, "secret", "Secret", &said, false, p));
    }
    if ask.proposes() {
        lines.push(labelled(key, "why", "Why", &ask.why, false, p));
        return lines;
    }
    lines.push(labelled(
        key,
        "project",
        "Project",
        &project_said(ask),
        false,
        p,
    ));
    lines.push(labelled(key, "why", "Why", &ask.why, false, p));
    lines
}

/// What "Details" unfolds: what the entry is for, the use it is bound to, who asked.
pub fn details(key: &RequestKey, ask: &VaultAsk, source: String, p: Palette) -> Vec<AnyElement> {
    let used = Some(flottille_core::vault::uses_said(&ask.bound)).filter(|used| !used.is_empty());
    let mut lines = Vec::new();
    if let Some(what) = ask.description.as_deref() {
        lines.push(labelled(key, "what", "What it is for", what, true, p));
    }
    if let Some(used) = used {
        lines.push(labelled(key, "for", "For", &used, false, p));
    }
    lines.push(
        div()
            .id(part(key, "source"))
            .mono_small()
            .text_color(p.faint)
            .reads(SharedString::from(source.clone()))
            .child(SharedString::from(source))
            .test_support()
            .into_any_element(),
    );
    lines
}

/// Dismiss and New entry, or for a proposed edit Dismiss, Edit and Accept: the card's buttons,
/// in the place and kind the other cards have theirs. New entry and Edit open the vault's form
/// over the page; Dismiss and Accept are sent once, every button disabled while one runs, and
/// while its machine is `off`. Each
/// goes to the ask's own `machine` (`None`: this one), whose vault keeps the secret
/// (`docs/vault.md`), as a request of the page's own machine does ("Machines are one").
pub fn buttons(
    key: &RequestKey,
    machine: Option<String>,
    ask: &VaultAsk,
    off: bool,
    shell: WeakEntity<Shell>,
    cx: &gpui_kit::App,
) -> Vec<Button> {
    let number = ask.seq;
    let entry = prefilled(ask);
    let rename = renamed(ask);
    let (why, host, connection) = (ask.why.clone(), ask.host.clone(), ask.connection.clone());
    let answering = off
        || shell
            .upgrade()
            .is_some_and(|shell| shell.read(cx).is_answering_on(&machine, number));
    let dismiss = Button::quiet(part(key, "dismiss"), "Dismiss")
        .disabled(answering)
        .on_click({
            let (shell, machine) = (shell.clone(), machine.clone());
            move |_, window, cx| {
                let machine = machine.clone();
                shell
                    .update(cx, |shell, cx| {
                        shell.dismiss_vault_ask_on(machine, number, window, cx)
                    })
                    .ok();
            }
        });
    // What the toast says once Accept is taken.
    let done = match (&ask.proposal, &rename) {
        (Some(VaultProposal::Remove { .. }), _) => format!("Entry {} removed", ask.name),
        (Some(VaultProposal::Merge { remove, .. }), _) => {
            format!("Entry {remove} merged into {}", ask.name)
        }
        (None, Some(new)) => format!("Entry {new} saved"),
        (None, None) => format!("Entry {} saved", ask.name),
    };
    let accept = |shell: WeakEntity<Shell>, machine: Option<String>| {
        Button::primary(part(key, "accept"), "Accept")
            .disabled(answering)
            .on_click(move |_, window, cx| {
                let (machine, done) = (machine.clone(), done.clone());
                shell
                    .update(cx, |shell, cx| {
                        shell.accept_vault_ask_on(machine, number, done, window, cx)
                    })
                    .ok();
            })
    };
    // A removal or a merge has nothing to edit: it is accepted or dismissed.
    if ask.proposal.is_some() {
        return vec![dismiss, accept(shell, machine)];
    }
    if ask.proposes() {
        let edit = Button::secondary(part(key, "edit"), "Edit")
            .disabled(answering)
            .on_click({
                let (shell, machine) = (shell.clone(), machine.clone());
                move |_, window, cx| {
                    let (entry, why, host) = (entry.clone(), why.clone(), host.clone());
                    let (machine, rename) = (machine.clone(), rename.clone());
                    shell
                        .update(cx, |shell, cx| {
                            shell.edit_proposed_vault_entry_on(
                                machine, entry, why, host, rename, window, cx,
                            )
                        })
                        .ok();
                }
            });
        return vec![dismiss, edit, accept(shell, machine)];
    }
    let add = Button::primary(part(key, "add"), "New entry")
        .disabled(off)
        .on_click(move |_, window, cx| {
            let (entry, why, host) = (entry.clone(), why.clone(), host.clone());
            let (machine, connection) = (machine.clone(), connection.clone());
            shell
                .update(cx, |shell, cx| {
                    shell
                        .add_asked_vault_entry_on(machine, entry, why, host, connection, window, cx)
                })
                .ok();
        });
    vec![dismiss, add]
}

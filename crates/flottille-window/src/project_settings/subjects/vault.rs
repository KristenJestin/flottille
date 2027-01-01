//! Vault: the keys the project's sessions may use, its own, then those of every project. A row opens
//! the vault's own form, as it does in Settings; a key is never shown.

use gpui_design_system::{
    Button, EmptyLine, Icon, ListCard, ListRow, Skeleton, awaiting, presence, space,
};
use gpui_kit::{AnyElement, Context, IntoElement, ParentElement, Styled, Window, div};

use super::super::ProjectSettingsPage;
use super::groups;
use crate::design::HEADER;
use crate::glyphs;
use crate::opening::said_opening;
use crate::sentences::say;
use crate::settings::card::part;
use crate::settings::subject::{Line, Subject, place};
use crate::vault::VaultEntry;
use crate::vault::page::{headed, line_of};

pub static SUBJECT: Subject<ProjectSettingsPage> = Subject::new(
    "vault",
    groups::uses,
    glyphs::LOCK,
    || say!("settings.subjects.vault.title"),
    LINES,
)
.draw(draw);

const LINES: &[Line<ProjectSettingsPage>] = &[
    Line::new("vault", || say!("project_settings.vault.own"))
        .also(|| say!("project_settings.words.vault")),
    Line::new("vault-every", || say!("project_settings.vault.every"))
        .also(|| say!("project_settings.words.vault")),
];

fn draw(
    page: &mut ProjectSettingsPage,
    _: &mut Window,
    cx: &mut Context<ProjectSettingsPage>,
) -> Vec<AnyElement> {
    page.sync_vault(cx);
    let (own, held) = keys(page, true, cx);
    let (every, shared) = keys(page, false, cx);
    let (shell, project) = (page.shell.clone(), page.name.clone());
    let add = Button::secondary("project-vault-add", say!("project_settings.add"))
        .leading(Icon::Plus)
        .on_click(move |_, window, cx| {
            let prefill = VaultEntry {
                project: Some(project.clone()),
                ..VaultEntry::default()
            };
            shell
                .update(cx, |shell, cx| {
                    shell.add_vault_entry(&prefill, None, window, cx)
                })
                .ok();
        });
    let own = div()
        .flex()
        .flex_col()
        .child(presence("project-vault-list-block", held > 0, own))
        .child(presence(
            "no-project-vault-block",
            page.vault_read && held == 0,
            EmptyLine::new(
                "no-project-vault",
                glyphs::LOCK,
                say!("project_settings.vault.none"),
            ),
        ));
    let own = headed(
        "project-vault",
        Some(say!("project_settings.vault.own")),
        Some(say!("project_settings.vault.own_line")),
        Some(add),
        own,
        cx,
    );
    let every = headed(
        "project-vault-every",
        Some(say!("project_settings.vault.every")),
        Some(say!("project_settings.vault.every_line")),
        None,
        every,
        cx,
    );
    let every = presence(
        "project-vault-every-block",
        shared > 0,
        place("vault-every", every),
    );
    let all = div()
        .flex()
        .flex_col()
        .child(place("vault", own))
        .child(every.space(space::XXL));
    vec![
        awaiting(
            "project-vault-waiting",
            !page.vault_read && page.vault_rows.is_empty(),
            Skeleton::new("project-vault-skeleton").h(HEADER),
            all,
        )
        .into_any_element(),
    ]
}

/// The rows of the project's own keys, or of every project's, and how many there are.
fn keys(
    page: &ProjectSettingsPage,
    own: bool,
    cx: &mut Context<ProjectSettingsPage>,
) -> (ListCard, usize) {
    let vault = page.shell.upgrade().map(|shell| shell.read(cx).vault(cx));
    let mut list = ListCard::new(match own {
        true => "project-vault-list",
        false => "project-vault-every-list",
    });
    let mut held = 0;
    let rows = page.vault_rows.rows();
    for row in rows.filter(|row| row.value.project.is_some() == own) {
        held += usize::from(!row.placement.is_gone());
        let waits = (vault.as_ref()).is_some_and(|vault| vault.read(cx).is_opening(row.key, cx));
        let id = part("project-vault", row.key);
        let drawn = ListRow::new(id, row.key.to_owned()).line(line_of(row.value));
        list = list.item(
            part("project-vault-item", row.key),
            row.placement,
            said_opening(page.opens_key(row.key, drawn), waits),
        );
    }
    (list, held)
}

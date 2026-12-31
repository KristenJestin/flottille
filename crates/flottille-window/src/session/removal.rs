//! The workspace of a session removed: what is lost, asked, then done; its menu.

use crate::glyphs;
use crate::sentences::say;

use gpui_design_system::{Button, Icon, Menu, Toast, palette, presence, space};
use gpui_kit::{App, Context, ElementId, ParentElement, SharedString, Styled, div, px};

use super::SessionPage;
use super::row::ApprovalCard;
use super::waiting::RequestKey;

/// Why the confirmation of a removal is not answered yet.
const REMOVAL_REWORDED: &str = "The request says something else now: read it before you answer.";
const REMOVAL_EMPTY: &str = "It says nothing it would lose: answer its card.";
const REMOVAL_UNREAD: &str = "Not all of it is here: open the rest first.";

/// The confirmation of a removal that would lose something: what the card said when it opened.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Removal {
    key: RequestKey,
    card: ApprovalCard,
    open: bool,
}

impl SessionPage {
    /// What the daemon answered to a workspace's removal: the rail says it when the workspace is
    /// this session's.
    pub fn removal_answered(
        &mut self,
        project: &str,
        name: &str,
        refused: Option<&str>,
        done: Removed<'_>,
        cx: &mut Context<Self>,
    ) {
        if self.opened.project == project && self.opened.place.as_deref() == Some(name) {
            self.rail
                .update(cx, |rail, cx| rail.removal_answered(refused, done, cx));
        }
    }

    /// "Remove…" on the card of a removal that would lose something: its confirmation opens on
    /// what the card says.
    pub fn ask_removal(&mut self, key: RequestKey, cx: &mut Context<Self>) {
        if let Some(card) = self.card(&key) {
            self.removal = Some(Removal {
                key,
                card,
                open: true,
            });
            cx.notify();
        }
    }

    /// The confirmation closes with its request, answered or gone.
    pub(super) fn follow_removal(&mut self, cx: &mut Context<Self>) {
        let waits = self.removal.as_ref().is_some_and(|removal| {
            self.card(&removal.key)
                .is_some_and(|card| card.decision.is_none())
        });
        if let Some(removal) = self
            .removal
            .as_mut()
            .filter(|removal| removal.open && !waits)
        {
            removal.open = false;
            cx.notify();
        }
    }

    /// Why the confirmation's action waits: the card says something else since it opened, or the
    /// rest of its list was not opened yet.
    fn removal_held(&self, removal: &Removal) -> Option<&'static str> {
        let now = self.card(&removal.key).and_then(|card| card.words);
        if now != removal.card.words {
            return Some(REMOVAL_REWORDED);
        }
        if flottille_protocol::words::loss_groups(removal.card.losses()).is_empty() {
            return Some(REMOVAL_EMPTY);
        }
        let read = self.read_whole.get(&removal.key);
        (removal.card.cut && read.is_none_or(|read| Some(read) != removal.card.words.as_ref()))
            .then_some(REMOVAL_UNREAD)
    }

    /// The confirmation's "Remove and discard": an answer to the words it shows.
    fn confirm_removal(&mut self, cx: &mut Context<Self>) {
        let Some(removal) = self.removal.clone().filter(|removal| removal.open) else {
            return;
        };
        if self.removal_held(&removal).is_some() {
            return;
        }
        if let Some(removal) = &mut self.removal {
            removal.open = false;
        }
        let waiting = self.waiting(cx);
        // The card answers through the page, which is being updated now.
        cx.defer(move |cx| {
            waiting.update(cx, |waiting, cx| {
                waiting.discard(removal.key, removal.card.words, cx)
            });
        });
        cx.notify();
    }

    pub(super) fn removal_dialog(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<gpui_design_system::Confirm> {
        let removal = self.removal.clone()?;
        let p = palette(cx);
        let held = self.removal_held(&removal);
        let card = removal.card;
        let named = card
            .asked
            .clone()
            .unwrap_or_else(|| "Remove the workspace".to_owned());
        let groups = flottille_protocol::words::loss_groups(card.losses());
        // What its machine cut is all that is not here; the commits are named in the whole.
        let cut = self.request(&removal.key).map(|request| &request.cut);
        let more = cut
            .and_then(|cut| flottille_protocol::words::show_more(cut, 0))
            .unwrap_or_else(|| "Show all".to_owned());
        let (confirm, cancel, whole, again) = (
            cx.entity().downgrade(),
            cx.entity().downgrade(),
            cx.entity().downgrade(),
            cx.entity().downgrade(),
        );
        let key = removal.key;
        let shown = key.clone();
        Some(
            crate::dialogs::confirm("request-removal", format!("{named}?"), removal.open, cx)
                .action(flottille_protocol::words::DISCARD)
                .refused(held.map(SharedString::from))
                .child(
                    gpui_design_system::ScrollArea::new(
                        "request-removal-losses",
                        &self.removal_scroll,
                        px(320.),
                    )
                    .fading(p.bg)
                    .child(crate::waiting::losses_block(
                        ElementId::Name("request-removal-lines".into()),
                        &groups,
                        p,
                    )),
                )
                .child(
                    div()
                        .flex()
                        .gap(space::SM)
                        .child(Button::quiet("request-removal-all", more).on_click(
                            move |_, _, cx| {
                                let key = key.clone();
                                whole.update(cx, |page, _| page.show_request(key)).ok();
                            },
                        ))
                        .child(presence(
                            "request-removal-again-block",
                            held == Some(REMOVAL_REWORDED),
                            Button::quiet("request-removal-again", "Show what it says now")
                                .on_click(move |_, _, cx| {
                                    let key = shown.clone();
                                    again.update(cx, |page, cx| page.ask_removal(key, cx)).ok();
                                }),
                        )),
                )
                .on_confirm(move |_, cx| {
                    confirm.update(cx, |page, cx| page.confirm_removal(cx)).ok();
                })
                .on_cancel(move |_, cx| {
                    cancel
                        .update(cx, |page, cx| {
                            if let Some(removal) = &mut page.removal {
                                removal.open = false;
                                cx.notify();
                            }
                        })
                        .ok();
                }),
        )
    }
}

/// What a workspace's "⋯" offers, wherever it is drawn: the rail's Workspace and the workspace's
/// place on the project page build it with this, so that both say the same.
pub struct WorkspaceActions {
    pub open_in_editor: WorkspaceAction,
    /// A ticket is linked to the workspace: its menu offers to change and to unlink it, not to
    /// link one.
    pub ticket_linked: bool,
    /// Shows where a ticket is typed; `None` where the workspace links none.
    pub link_ticket: Option<WorkspaceAction>,
    pub unlink_ticket: Option<WorkspaceAction>,
    /// Plays its setup again; `None` where it is not prepared from.
    pub prepare: Option<WorkspaceAction>,
    /// Asks before removing it; `None` where it is not removed from.
    pub remove: Option<WorkspaceAction>,
}

pub type WorkspaceAction = Box<dyn Fn(&mut App)>;

/// What a removal that went through says beside it.
#[derive(Clone, Copy, Default)]
pub struct Removed<'a> {
    /// The teardown steps that failed, the removal having gone on.
    pub warned: Option<&'a str>,
    /// Where its files stay, when it was forgotten without its disk.
    pub left: Option<&'a str>,
}

/// What a toast says of a workspace's removal, from the project page's place or the session's
/// rail: removed, or not removed with the refusal's detail.
pub(crate) fn removal_toast(name: &str, refused: Option<&str>, done: Removed<'_>) -> Toast {
    let removed = || Toast::success(format!("Workspace {name} removed"));
    match (refused, done.warned, done.left) {
        (Some(why), ..) => {
            Toast::failure(format!("Workspace {name} was not removed")).detail(why.to_owned())
        }
        (None, Some(failed), _) => Toast::failure(format!(
            "Workspace {name} removed, but a teardown step failed"
        ))
        .detail(failed.to_owned()),
        (None, None, Some(left)) => removed().detail(format!(
            "Its files stay in {left} if its disk comes back; its branches are kept."
        )),
        (None, None, None) => {
            removed().detail("Its folder is gone; a branch with commits of its own stays.")
        }
    }
}

/// A workspace's "⋯" menu.
pub fn workspace_menu(id: &str, actions: WorkspaceActions, cx: &mut Context<Menu>) -> Menu {
    let WorkspaceActions {
        open_in_editor,
        ticket_linked,
        link_ticket,
        unlink_ticket,
        prepare,
        remove,
    } = actions;
    let mut menu = Menu::new(
        ElementId::Name(id.to_owned().into()),
        "Workspace actions",
        cx,
    )
    .entry(
        "open-in-editor",
        "Open in editor",
        Some(Icon::Text),
        move |_, cx| open_in_editor(cx),
    );
    if let Some(link) = link_ticket {
        let label = match ticket_linked {
            true => "Change the ticket…",
            false => "Link a ticket…",
        };
        menu = menu.entry(
            "workspace-link-ticket",
            label,
            Some(glyphs::TICKET),
            move |_, cx| link(cx),
        );
    }
    if let Some(unlink) = unlink_ticket.filter(|_| ticket_linked) {
        menu = menu.entry(
            "workspace-unlink-ticket",
            say!("place_menu.leave_ticket"),
            None,
            move |_, cx| unlink(cx),
        );
    }
    if let Some(prepare) = prepare {
        menu = menu.entry(
            "workspace-prepare",
            "Prepare again",
            Some(Icon::Restart),
            move |_, cx| prepare(cx),
        );
    }
    if let Some(remove) = remove {
        menu = menu.danger("remove-workspace", "Remove workspace…", move |_, cx| {
            remove(cx)
        });
    }
    menu
}

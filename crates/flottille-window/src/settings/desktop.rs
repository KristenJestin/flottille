//! General and Notifications, what follows the desktop: the appearance, the notifications.

use gpui_design_system::appearance::{self, Appearance};
use gpui_design_system::{Toast, toast};
use gpui_kit::Context;

use super::SettingsPage;
use crate::sentences::say;

/// Why Omarchy cannot be chosen here, in the window's words: the kit's when its theme cannot be
/// used, ours when this is not an Omarchy desktop.
pub(super) fn omarchy_refused(cx: &gpui_kit::App) -> Option<String> {
    let why = appearance::refused(crate::OMARCHY, cx)?;
    Some(match appearance::fallback(crate::OMARCHY, cx) {
        Some(_) => why,
        None => say!("settings.appearance.not_omarchy").to_owned(),
    })
}

impl SettingsPage {
    /// What the daemon says of the desktop's notifications: why it shows none, or nothing.
    pub fn set_desktop(&mut self, why: Option<String>, cx: &mut Context<Self>) {
        if self.desktop_why != why {
            self.desktop_why = why;
            cx.notify();
        }
    }

    /// Whether the daemon answered about the window's appearance, with it or with why it cannot
    /// read it: until then it cannot be chosen.
    pub fn appearance_known(&self) -> bool {
        self.appearance.is_some() || self.appearance_unread.is_some()
    }

    /// Uses `appearance` at once, and asks the daemon to keep it for every window.
    pub fn choose_appearance(&mut self, appearance: Appearance, cx: &mut Context<Self>) {
        if !self.appearance_known() || self.appearance.as_ref() == Some(&appearance) {
            return;
        }
        let before = self.appearance.replace(appearance.clone());
        appearance::appear(appearance.clone(), cx);
        crate::look::remember(&appearance, cx);
        self.shell
            .update(cx, |shell, _| {
                shell.ask_appearance(Some((appearance, before)))
            })
            .ok();
        cx.notify();
    }

    /// The daemon's answer to a read or a choice: a choice not kept is said in a toast (the
    /// window reads the appearance again).
    pub fn appearance_answered(
        &mut self,
        shown: Result<Appearance, String>,
        written: bool,
        cx: &mut Context<Self>,
    ) {
        match shown {
            Ok(appearance) => {
                self.appearance = Some(appearance);
                self.appearance_unread = None;
            }
            Err(why) if written => toast(
                Toast::failure(say!("settings.appearance.not_kept")).detail(why),
                cx,
            ),
            // What it keeps cannot be read: the window shows what it uses, a choice writes it.
            Err(why) => self.appearance_unread = Some(why),
        }
        cx.notify();
    }
}

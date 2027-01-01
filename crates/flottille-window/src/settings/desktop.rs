//! General and Notifications, what follows the desktop: the appearance, the notifications.

use gpui_design_system::appearance::{self, Appearance, Source};
use gpui_design_system::theme::Shade;
use gpui_design_system::{Section, Segmented, Toast, palette, presence, presence_of, space, toast};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, SharedString, Styled,
    TestSupportExt as _, div,
};

use super::SettingsPage;
use crate::a11y::Told as _;
use crate::design::{Scale as _, radius};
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

    /// What rings, and where: the desktop's notification when the window is not focused, a toast
    /// when it is, and a short sound; and the line that says when the desktop shows none.
    pub(super) fn notifications_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let card = div()
            .id("notifications")
            .p(space::LG)
            .flex()
            .flex_col()
            .rounded(radius::CARD)
            .bg(p.card)
            .border_1()
            .border_color(p.card)
            .text_interface()
            .child(div().child(say!("settings.notifications.hint")))
            .child(
                presence_of(
                    "desktop-notifications-line",
                    self.desktop_why.clone().map(SharedString::from),
                    move |why| {
                        div()
                            .id("desktop-notifications")
                            .reads(say!("settings.notifications.none_here"))
                            .flex()
                            .flex_col()
                            .text_detail()
                            .child(
                                div()
                                    .text_color(p.text)
                                    .child(say!("settings.notifications.none_here")),
                            )
                            .child(div().text_color(p.mute).child(why))
                            .test_support()
                            .into_any_element()
                    },
                )
                .space(space::MD),
            )
            .test_support();
        Section::new("notifications", say!("settings.notifications.title")).child(card)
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

    pub(super) fn appearance_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let known = self.appearance_known();
        let shown = appearance::shown(cx);
        let kept = self.appearance.clone().unwrap_or(shown.clone());
        let refused = omarchy_refused(cx);
        let row = |label: &'static str, hint: &'static str, control: AnyElement| {
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(space::LG)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(space::XS)
                        .child(div().text_interface().child(label))
                        .child(div().text_detail().text_color(p.mute).child(hint)),
                )
                .child(control)
        };
        let this = cx.entity().downgrade();
        let theme = Segmented::new(
            "appearance-theme",
            say!("settings.appearance.colours"),
            [("omarchy", "Omarchy"), ("flottille", "Flottille")],
            match shown.source {
                Source::Desktop(_) => 0,
                Source::Theme(_) => 1,
            },
        )
        .disabled(!known)
        .when(refused.is_some(), |s| s.unavailable(0))
        .on_choose(move |index, _, cx| {
            let source = if index == 0 {
                Source::Desktop(crate::OMARCHY.into())
            } else {
                Source::Theme(crate::OWN_THEME.into())
            };
            this.update(cx, |this, cx| {
                this.choose_appearance(
                    Appearance {
                        source,
                        shade: kept.shade,
                    },
                    cx,
                )
            })
            .ok();
        });
        let this = cx.entity().downgrade();
        let shade = Segmented::new(
            "appearance-shade",
            say!("settings.appearance.shade"),
            [
                ("light", say!("settings.appearance.light")),
                ("dark", say!("settings.appearance.dark")),
            ],
            match shown.shade {
                Shade::Light => 0,
                Shade::Dark => 1,
            },
        )
        .disabled(!known)
        .on_choose(move |index, _, cx| {
            let shade = if index == 0 {
                Shade::Light
            } else {
                Shade::Dark
            };
            this.update(cx, |this, cx| {
                this.choose_appearance(
                    Appearance {
                        source: Source::Theme(crate::OWN_THEME.into()),
                        shade,
                    },
                    cx,
                )
            })
            .ok();
        });
        let card = div()
            .id("appearance")
            .p(space::LG)
            .flex()
            .flex_col()
            .rounded(radius::CARD)
            .bg(p.card)
            .border_1()
            .border_color(p.card)
            .child(row(
                say!("settings.appearance.colours"),
                say!("settings.appearance.colours_hint"),
                theme.into_any_element(),
            ))
            .child(
                presence_of(
                    "appearance-omarchy-why-line",
                    refused.map(SharedString::from),
                    move |why| {
                        div()
                            .id("appearance-omarchy-why")
                            .reads(why.clone())
                            .text_detail()
                            .text_color(p.faint)
                            .child(why)
                            .test_support()
                            .into_any_element()
                    },
                )
                .space(space::MD),
            )
            .child(
                presence_of(
                    "appearance-unread-line",
                    self.appearance_unread.as_ref().map(|why| {
                        SharedString::from(say!("settings.appearance.unread", why = why))
                    }),
                    move |line| {
                        div()
                            .id("appearance-unread")
                            .reads(line.clone())
                            .text_detail()
                            .text_color(p.faint)
                            .child(line)
                            .test_support()
                            .into_any_element()
                    },
                )
                .space(space::MD),
            )
            .child(
                presence(
                    "appearance-shade-block",
                    matches!(shown.source, Source::Theme(_)),
                    row(
                        say!("settings.appearance.shade"),
                        "",
                        shade.into_any_element(),
                    ),
                )
                .space(space::MD),
            )
            .test_support();
        self.scoped(
            Section::new("appearance", say!("settings.appearance.title")),
            "appearance",
            cx,
        )
        .child(card)
    }
}

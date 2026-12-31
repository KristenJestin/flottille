//! Agents, the providers: a row each, with its switch, its accounts and what it lacks.

use gpui_design_system::{
    Button, Section, Skeleton, Switch, Toast, awaiting, changing, hoverable, palette, presence,
    presence_of, space, tipped, toast,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt as _, Window, div, px,
};

use super::SettingsPage;
use crate::a11y::Told as _;
use crate::actions::Command;
use crate::commands::{spaced, stack};
use crate::design::{Scale as _, radius};
use crate::providers::{Provider, Providers};
use crate::sentences::say;

impl SettingsPage {
    pub fn set_providers(&mut self, providers: &Providers, cx: &mut Context<Self>) {
        // A switch shows what it was asked to become until the daemon lists it so.
        self.pending
            .retain(|name, enabled| providers.get(name).is_some_and(|p| p.enabled != *enabled));
        if self.judge_turning == Some(providers.judge.is_some()) {
            self.judge_turning = None;
        }
        let programs = crate::accounts::Program::list(providers);
        self.accounts
            .update(cx, |section, cx| section.set(programs, cx));
        self.sign_in
            .update(cx, |section, cx| section.accounts_listed(providers, cx));
        if providers.known && providers.error.is_none() {
            let rule = providers.new_session_title_rule.clone().unwrap_or_default();
            self.title_rule
                .update(cx, |section, cx| section.known(rule, cx));
        }
        self.memory
            .update(cx, |memory, cx| memory.set_providers(providers, cx));
        if self.providers != *providers {
            self.providers = providers.clone();
            cx.notify();
        }
    }

    /// The daemon's answer to a switch: on a refusal the switch goes back, and a toast says why.
    pub fn answered(&mut self, name: &str, refused: Option<String>, cx: &mut Context<Self>) {
        match refused {
            Some(why) => {
                self.pending.remove(name);
                let title = self
                    .providers
                    .get(name)
                    .map_or_else(|| name.to_owned(), |p| p.title.clone());
                toast(
                    Toast::failure(say!("settings.providers.not_switched", title = title))
                        .detail(why.clone()),
                    cx,
                );
                self.refused.insert(name.to_owned(), why);
            }
            None => {
                self.refused.remove(name);
            }
        }
        cx.notify();
    }

    /// The start check of a provider made again: the daemon says Checking… until it is done.
    pub(super) fn check_provider(&mut self, name: &str, cx: &mut Context<Self>) {
        let command = Command::CheckProvider {
            name: name.to_owned(),
        };
        self.shell.perform(command, cx);
        self.sign_in
            .update(cx, |section, cx| section.check(name, cx));
    }

    /// The daemon's answer to a start check asked again: a toast says a refusal.
    pub fn provider_checked(
        &mut self,
        name: &str,
        refused: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(why) = refused else { return };
        let title = self
            .providers
            .get(name)
            .map_or_else(|| name.to_owned(), |p| p.title.clone());
        toast(
            Toast::failure(say!("settings.providers.not_checked", title = title)).detail(why),
            cx,
        );
    }

    pub(super) fn flip(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(provider) = self.providers.get(name) else {
            return;
        };
        if self.pending.contains_key(name) {
            return;
        }
        let enabled = !provider.enabled;
        self.pending.insert(name.to_owned(), enabled);
        self.refused.remove(name);
        let command = Command::SetProvider {
            name: name.to_owned(),
            enabled,
        };
        self.shell.perform(command, cx);
        cx.notify();
    }

    /// A provider's row: its switch carries its name, its version is a tag (its program's path in
    /// the tooltip) and one line says its state, once.
    fn provider_row(
        &self,
        provider: &Provider,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        let name = provider.name.clone();
        let on = self.switch_on(&name);
        let switch = Switch::new(
            ElementId::Name(format!("provider-switch-{name}").into()),
            on,
            SharedString::from(provider.title.clone()),
        )
        .disabled(self.pending.contains_key(&name))
        .on_click(cx.listener(move |this, _, _, cx| {
            cx.stop_propagation();
            this.flip(&name, cx)
        }));
        // By shape as well as colour: a filled dot when its agents can run, a ring otherwise.
        let ready = provider.offered() && !provider.checking;
        let state_color = if provider.checking {
            p.mute
        } else if ready {
            p.ok
        } else if provider.enabled {
            p.wait
        } else {
            p.faint
        };
        let mark = div()
            .flex_none()
            .size(px(7.))
            .rounded_full()
            .when(ready, |d| d.bg(state_color))
            .when(!ready, |d| d.border_1().border_color(state_color));
        let state_id = format!("provider-state-{}", provider.name);
        // Its text, its colour and its mark cross-fade when it changes.
        let state = changing(format!("{state_id}-text"), provider.said(), move |said| {
            div()
                .flex()
                .items_center()
                .gap(space::SM)
                .text_detail()
                .text_color(state_color)
                .child(mark)
                // The daemon's sentence wraps rather than run past the row.
                .child(
                    div()
                        .id(ElementId::Name(state_id.into()))
                        .reads(said.clone())
                        .flex_1()
                        .min_w_0()
                        .child(said)
                        .test_support(),
                )
                .into_any_element()
        });
        // A skeleton under the state while its start check runs, as under a sign-in's.
        let checking = awaiting(
            format!("provider-checking-{}", provider.name),
            provider.checking,
            div().pt(space::SM).child(
                Skeleton::new(format!("provider-checking-{}-skeleton", provider.name))
                    .w(px(64.))
                    .h(px(6.)),
            ),
            div(),
        );
        // How to accept what it found, by name: the lines to copy, and where they go.
        let consent =
            presence_of(
                format!("provider-accept-{}-block", provider.name),
                provider.offered_consent().map(SharedString::from),
                {
                    let name = provider.name.clone();
                    move |lines| {
                        div()
                            .flex()
                            .flex_col()
                            .gap(space::SM)
                            .child(div().text_detail().text_color(p.mute).child(
                                SharedString::from(say!("settings.providers.accept", name = name)),
                            ))
                            .children(lines.split('\n').enumerate().map(|(at, line)| {
                                crate::programs::command_row(
                                    format!("provider-accept-{name}-{at}"),
                                    SharedString::from(line.to_owned()),
                                    p,
                                )
                            }))
                            .into_any_element()
                    }
                },
            )
            .space(space::SM);
        // What it offers is looked at again, its sign-in with it: one Check again on the row.
        let again = presence(
            format!("provider-check-{}-block", provider.name),
            provider.offers_check(),
            div().flex().child(
                Button::quiet(
                    ElementId::Name(format!("provider-check-{}", provider.name).into()),
                    say!("settings.providers.check"),
                )
                .on_click(cx.listener({
                    let name = provider.name.clone();
                    move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.check_provider(&name, cx)
                    }
                })),
            ),
        )
        .space(space::SM);
        let version = provider.version.clone().map(|version| {
            let tag = div()
                .id(ElementId::Name(
                    format!("provider-version-{}", provider.name).into(),
                ))
                .reads(SharedString::from(version.clone()))
                .flex_none()
                .mono_small()
                .text_color(p.faint)
                .px(space::SM)
                .py(space::XS)
                .rounded(radius::SMALL)
                .border_1()
                .border_color(p.line)
                .whitespace_nowrap()
                .child(SharedString::from(version));
            match &provider.program_path {
                Some(path) => tipped(tag, SharedString::from(path.clone()), 20., window, cx)
                    .into_any_element(),
                None => tag.into_any_element(),
            }
        });
        // Its own sign-in, as the daemon of the machine read it: its state, Sign in or Sign out,
        // and the line to type when it signs in only in a terminal and the row does not say it.
        let says_line = !provider.needs_sign_in();
        // Drawn from the section read: a view written while the page draws has every view that
        // read it drawn again (#2019).
        let controls = div().child(self.sign_in.read(cx).controls(
            &self.sign_in,
            &provider.name,
            says_line,
            !provider.offers_check() && !provider.checking,
            window,
            cx,
        ));
        // What to do about it unfolds under the line: the command that signs it in, in a block to
        // copy, or the page that says how to install it.
        let sign_in = presence_of(
            format!("provider-sign-in-{}-block", provider.name),
            provider
                .needs_sign_in()
                .then(|| SharedString::from(provider.sign_in_command())),
            {
                let id = format!("provider-sign-in-{}", provider.name);
                move |command| crate::programs::command_row(id, command, p)
            },
        )
        .space(space::SM);
        // What its account used of its limits, and when they reset, for a provider that says so and
        // whose accounts do not each say theirs.
        let limits = presence_of(
            format!("provider-limits-{}-block", provider.name),
            flottille_core::provider::limits_said(&provider.limits, crate::shell::now_ms())
                .filter(|_| !provider.accounts_say_limits())
                .map(SharedString::from),
            {
                let id = format!("provider-limits-{}", provider.name);
                move |limits| {
                    let id = id.clone();
                    // Its numbers move while it stays: they fade.
                    changing(format!("{id}-change"), limits, move |limits| {
                        div()
                            .id(ElementId::Name(id.into()))
                            .reads(limits.clone())
                            .text_detail()
                            .text_color(p.mute)
                            .child(limits)
                            .test_support()
                            .into_any_element()
                    })
                    .into_any_element()
                }
            },
        )
        .space(space::SM);
        // What may stop its agents that the daemon cannot tell for sure, once, under its line:
        // not where the sign-in command is already said.
        let warning = presence_of(
            format!("provider-warning-{}-block", provider.name),
            (!provider.needs_sign_in() && !provider.warnings.is_empty())
                .then(|| SharedString::from(provider.warnings.join(" · "))),
            {
                let id = format!("provider-warning-{}", provider.name);
                move |warnings| {
                    div()
                        .id(ElementId::Name(id.clone().into()))
                        .reads(warnings.clone())
                        .text_detail()
                        .text_color(p.faint)
                        .child(warnings)
                        .test_support()
                        .into_any_element()
                }
            },
        )
        .space(space::SM);
        let install = presence_of(
            format!("provider-install-{}-block", provider.name),
            provider
                .needs_install()
                .then(|| provider.install_page().map(SharedString::from))
                .flatten(),
            {
                let id = format!("provider-install-{}", provider.name);
                let shell = self.shell.clone();
                let title = provider.title.clone();
                move |page| {
                    let opened = page.clone();
                    hoverable(
                        div()
                            .id(ElementId::Name(id.into()))
                            .aria_label(page)
                            .text_detail()
                            .text_color(p.run)
                            .cursor_pointer()
                            .child(SharedString::from(say!(
                                "settings.providers.install",
                                title = title
                            )))
                            .presses(move |_, _, cx| {
                                cx.stop_propagation();
                                shell.update(cx, |shell, _| shell.open_link(&opened)).ok();
                            }),
                        move |link, t| link.bg(p.hover.opacity(t)),
                    )
                    .into_any_element()
                }
            },
        )
        .space(space::SM);
        div()
            .id(ElementId::Name(
                format!("provider-row-{}", provider.name).into(),
            ))
            .px(space::LG)
            .py(space::MD)
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(space::MD)
                    .child(div().flex_1().min_w_0().child(switch))
                    .children(version),
            )
            .child(div().mt(space::SM).child(state))
            .child(checking)
            .child(consent)
            .child(again)
            .child(limits)
            .child(sign_in)
            .child(warning)
            .child(install)
            .child(controls.mt(space::SM))
            .into_any_element()
    }

    /// The Providers section: a card of rows, a skeleton in its place until the daemon says them.
    pub(super) fn providers_section(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        let known = self.providers.known;
        let rows: Vec<AnyElement> = self
            .providers
            .list
            .iter()
            .map(|provider| self.provider_row(provider, window, cx))
            .collect();
        let listed = !rows.is_empty();
        let list = div()
            .id("provider-list")
            .flex()
            .flex_col()
            .rounded(radius::CARD)
            .bg(p.card)
            .border_1()
            .border_color(p.card)
            .children(rows.into_iter().enumerate().map(|(at, row)| {
                div()
                    .when(at > 0, |d| d.border_t_1().border_color(p.line))
                    .child(row)
            }));
        let check = Button::secondary("providers-check", say!("settings.providers.check"))
            .on_click(cx.listener(|this, _, _, cx| {
                this.shell.perform(Command::ReadProviders, cx);
            }));
        // What is in use, not how many rows there are: three rows with one switched on count one.
        let count = self.providers.offered().count();
        self.scoped(
            Section::new("providers", say!("settings.providers.title")),
            "providers",
            cx,
        )
        .when(known, |section| section.count(count.to_string()))
        .sentence(say!("settings.providers.sentence"))
        .action(check)
        .child(
            stack(space::MD)
                .child(
                    presence_of(
                        "providers-error-line",
                        self.providers.error.clone().map(SharedString::from),
                        move |error| {
                            div()
                                .id("providers-error")
                                .text_detail()
                                .text_color(p.fail)
                                .child(error)
                                .test_support()
                                .into_any_element()
                        },
                    )
                    .space(space::MD),
                )
                .child(spaced(
                    space::MD,
                    awaiting(
                        "providers-waiting",
                        !known,
                        Skeleton::new("providers-skeleton").h(px(96.)),
                        presence("provider-list-block", listed, list),
                    ),
                )),
        )
        .into_any_element()
    }
}

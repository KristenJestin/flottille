//! Agents, the providers: a row each, with its switch, its accounts and what it lacks.

use gpui_design_system::{Toast, toast};
use gpui_kit::Context;

use super::SettingsPage;
use crate::actions::Command;
use crate::providers::Providers;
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
}

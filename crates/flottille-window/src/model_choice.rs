//! The choice of a model as every page gives it to the kit (`ModelChoice`, `ModelPicker`): the
//! providers of the machine with their marks, those that cannot be used with why, the accounts of
//! each, and the words. A page adds what is its own: what is chosen, and what a choice does.

use std::rc::Rc;

use flottille_protocol::accounts::said;
use gpui_design_system::{ModelAccount, ModelChoice, ModelPicker, ModelProvider, ModelWords};
use gpui_kit::{App, SharedString, Window};
use serde_json::json;

use crate::accounts::Account;
use crate::providers::{Provider, Providers};
use crate::sentences::say;

/// How an effort is said: `High` for `high`; one with no word of ours by its own name.
pub(crate) fn effort_said(effort: &str) -> SharedString {
    match effort {
        "minimal" => say!("models.effort.minimal").into(),
        "low" => say!("models.effort.low").into(),
        "medium" => say!("models.effort.medium").into(),
        "high" => say!("models.effort.high").into(),
        "xhigh" => say!("models.effort.xhigh").into(),
        "max" => say!("models.effort.max").into(),
        other => {
            let mut letters = other.chars();
            let first = letters.next().map(|first| first.to_uppercase());
            let first = first.into_iter().flatten();
            first.chain(letters).collect::<String>().into()
        }
    }
}

fn words() -> ModelWords {
    ModelWords {
        choose: say!("models.choose").into(),
        find: say!("models.find").into(),
        none_found: say!("models.none_found").into(),
        recommended: say!("models.recommended").into(),
        effort: say!("models.effort.title").into(),
        effort_of: Rc::new(|model| say!("models.effort.of", model = model).into()),
        as_recommended: say!("models.effort.as_recommended").into(),
        is_recommended: Rc::new(|effort| {
            say!("models.effort.is_recommended", effort = effort).into()
        }),
        no_effort: say!("models.effort.none").into(),
        follows: say!("models.effort.follows").into(),
        account: say!("models.account.its").into(),
        accounts_of: Rc::new(|provider| say!("models.account.of", provider = provider).into()),
        see: say!("models.open_settings").into(),
        within: Rc::new(|provider| say!("models.within", provider = provider).into()),
    }
}

/// Why no model of `provider` can be chosen: its state, for its mark, and the sentence in the place
/// of its models.
fn lacks(provider: &Provider) -> Option<(String, String)> {
    let title = &provider.title;
    if provider.offered() {
        return None;
    }
    if !provider.enabled {
        return Some((
            say!("models.lacks.off", title = title),
            say!("models.lacks.off_line", title = title),
        ));
    }
    if provider.needs_install() {
        return Some((
            say!("models.lacks.missing", title = title),
            say!("models.lacks.missing_line", title = title),
        ));
    }
    let line = provider
        .not_ready_line()
        .unwrap_or_else(|| say!("models.lacks.not_ready_line", title = title));
    Some((say!("models.lacks.not_ready", title = title), line))
}

/// Why `provider` cannot run a model now, in a sentence; none while it can.
pub(crate) fn why_not(provider: &Provider) -> Option<String> {
    lacks(provider).map(|(_, line)| line)
}

/// An account as the choice lists it: its name, and its fullest limit.
fn account(one: &Account) -> ModelAccount {
    let title = said(&one.name);
    let used = |window: &serde_json::Value| window["used_percent"].as_u64().unwrap_or(0);
    let now = crate::shell::now_ms();
    // One that has reset since is no longer used.
    let running = one
        .limits
        .iter()
        .filter(|window| window["resets_at"].as_u64().is_none_or(|at| at > now));
    let fullest = running.max_by_key(|window| used(window));
    let line = match (one.signed_in, fullest) {
        // Every account a machine has says its folder.
        (false, _) if one.folder.is_none() => say!("models.account.removed").to_owned(),
        (false, _) => say!("models.account.signed_out").to_owned(),
        (true, Some(window)) => flottille_core::provider::limits_said(&json!([window]), now)
            .unwrap_or_else(|| say!("models.account.signed_in").to_owned()),
        (true, None) => say!("models.account.signed_in").to_owned(),
    };
    let full = one.signed_in && fullest.is_some_and(|window| used(window) >= 100);
    let mut shown = ModelAccount::new(one.name.clone(), title.clone(), line);
    if one.active {
        shown = shown.applies(crate::accounts::DEFAULT_MARK);
    }
    if !one.signed_in {
        shown = shown.off();
    }
    if full {
        shown = shown.full(say!("models.account.full", account = title));
    }
    shown
}

/// The providers of a choice, in the machine's order; `only` one of them for a session, which never
/// changes its own.
pub(crate) fn offered(providers: &Providers, only: Option<&str>) -> Vec<ModelProvider> {
    providers
        .list
        .iter()
        .filter(|provider| only.is_none_or(|only| provider.name == only))
        .map(|provider| {
            let accounts = provider.accounts.iter().flatten().map(account);
            let mut offered = ModelProvider::new(provider.name.clone(), provider.title.clone())
                .accounts(accounts);
            if let Some(mark) = crate::brands::mark(&provider.name) {
                offered = offered.mark(mark);
            }
            match lacks(provider) {
                Some((state, why)) => offered.lacks(state, why),
                None => offered,
            }
        })
        .collect()
}

/// What `choice` offers besides its models: the providers, the words, and `see`, the way to where a
/// provider is set up.
pub(crate) fn dressed(
    choice: ModelChoice,
    providers: Vec<ModelProvider>,
    see: impl Fn(&mut Window, &mut App) + 'static,
) -> ModelChoice {
    choice.providers(providers).words(words()).on_see(see)
}

/// [`dressed`] for a picker on its own.
pub(crate) fn dressed_picker(
    picker: ModelPicker,
    providers: Vec<ModelProvider>,
    see: impl Fn(&mut Window, &mut App) + 'static,
) -> ModelPicker {
    picker.providers(providers).words(words()).on_see(see)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_effort_with_no_word_of_ours_is_said_by_its_own_name() {
        assert_eq!(effort_said("xhigh"), "Very high");
        assert_eq!(effort_said("ultra"), "Ultra");
    }
}

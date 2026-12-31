//! A model an agent names (`docs/tools.md`, "A model goes with its provider"): Flottille never guesses
//! its provider, as several may offer it. A call whose provider does not offer it is refused with
//! what to call again with: the providers of this machine that do. What each offers is what it said
//! last, no program is started to know.

use flottille_core::project::Project;
use flottille_core::provider::Settings;
use flottille_link::OfferedModels;
use flottille_protocol::models::{listed_model, resolved_model};
use serde_json::json;

use crate::daemon::Daemon;
use crate::providers::{self, Asked, Check, Version};

/// The most models of a provider a line names: OpenCode may offer hundreds.
const SHOWN: usize = 20;

/// What a provider of this machine offers, and whether it runs here.
struct Offer {
    provider: &'static str,
    /// `None` while it never said.
    models: Option<Vec<String>>,
    /// Why it cannot run, as a clause after its name.
    stopped: Option<String>,
    signed_in: bool,
}

fn offers(daemon: &Daemon) -> Vec<Offer> {
    let Ok(settings) = Settings::load(&daemon.paths) else {
        return Vec::new();
    };
    let offer = |provider: &'static providers::Provider| {
        let check = Check::of(provider, &daemon.paths, &settings, Version::Known);
        let said = providers::last_models(daemon, &check).filter(|(_, current)| *current);
        let ids = |models: Vec<serde_json::Value>| {
            let ids = models.iter().filter_map(|model| model["id"].as_str());
            ids.map(str::to_owned).collect()
        };
        Offer {
            provider: provider.name,
            models: said.map(|(models, _)| ids(models)),
            stopped: check.why_not(),
            signed_in: !crate::accounts::usable(&daemon.paths, provider, &settings).is_empty(),
        }
    };
    providers::PROVIDERS.iter().copied().map(offer).collect()
}

/// The models of each provider ready here, for the agents of every machine to name one.
pub fn here(daemon: &Daemon) -> Vec<OfferedModels> {
    let ready = offers(daemon).into_iter().filter(|o| o.stopped.is_none());
    ready
        .filter_map(|offer| {
            Some(OfferedModels {
                provider: offer.provider.to_owned(),
                models: offer.models?,
            })
        })
        .collect()
}

/// A line for each provider that said its models, under its machine's.
pub fn lines(offered: &[OfferedModels]) -> String {
    let line = |of: &OfferedModels| format!("\n  models of {}: {}", of.provider, shown(&of.models));
    offered.iter().map(line).collect()
}

fn shown(ids: &[String]) -> String {
    let first = ids[..ids.len().min(SHOWN)].join(", ");
    match ids.len().saturating_sub(SHOWN) {
        0 => first,
        more => format!("{first} and {more} more"),
    }
}

/// The model of `ids` an agent that says `asked` most likely means, whichever way its provider
/// writes it (`sonnet`, `claude-sonnet-5`, `anthropic/claude-sonnet-5`): only ever proposed to it.
fn nearest<'a>(ids: &'a [String], asked: &str) -> Option<&'a str> {
    if let Some(id) = listed_model(ids.iter().map(String::as_str), asked) {
        return Some(id);
    }
    fn bare(id: &str) -> &str {
        id.rsplit('/').next().unwrap_or(id)
    }
    let bares = || ids.iter().map(|id| bare(id));
    let asked = bare(asked);
    let word = |part: &&str| !part.is_empty() && part.chars().all(char::is_alphabetic);
    let alias = || {
        let last = asked.split('-').rfind(word)?;
        bares().find(|id| *id == last)
    };
    let found = resolved_model(bares(), asked).or_else(alias)?;
    ids.iter().map(String::as_str).find(|id| bare(id) == found)
}

pub(crate) fn arguments(provider: &str, model: &str) -> String {
    format!(
        "{{\"provider\": {}, \"model\": {}}}",
        json!(provider),
        json!(model)
    )
}

/// The one of `listed`, models of one provider the user chose, that `asked` names whichever way it is
/// written. A model the provider `offered` as it is named is that one alone, and one that means
/// another it offers is not of the list.
pub(crate) fn same(listed: &[String], offered: &[String], asked: &str) -> Option<String> {
    let ids = |ids: &'_ [String], asked: &str| {
        listed_model(ids.iter().map(String::as_str), asked).map(str::to_owned)
    };
    if let Some(id) = ids(listed, asked) {
        return Some(id);
    }
    match (offered.is_empty(), ids(offered, asked)) {
        (true, _) => nearest(listed, asked).map(str::to_owned),
        (false, Some(id)) => ids(listed, &id),
        (false, None) => ids(listed, nearest(offered, asked)?),
    }
}

fn again(calls: &[String]) -> String {
    format!(
        "Name the provider with it: {}. Call again at once with the one your instructions or the \
         user want; ask the user only if neither says",
        calls.join(" or ")
    )
}

/// What the refusal of a launch on `model` ends with when its provider does not run on another
/// machine: what to call again with, of what that machine said it `offered`; nothing when it said none.
pub fn way_out(model: &str, offered: &[OfferedModels]) -> String {
    let call = |of: &OfferedModels| Some(arguments(&of.provider, nearest(&of.models, model)?));
    let calls: Vec<String> = offered.iter().filter_map(call).collect();
    match calls.is_empty() {
        true => String::new(),
        false => format!(". {}", again(&calls)),
    }
}

/// Why `provider` cannot run here on `model`, its usual one when none is named, as a clause; `None`
/// when it can, or never said what it offers.
pub(crate) fn lacking(daemon: &Daemon, provider: &str, model: Option<&str>) -> Option<String> {
    let offers = offers(daemon);
    let own = offers.iter().find(|offer| offer.provider == provider)?;
    if let Some(why) = &own.stopped {
        return Some(format!("provider {provider} {why}"));
    }
    let (ids, model) = (own.models.as_ref()?, model?);
    listed_model(ids.iter().map(String::as_str), model)
        .is_none()
        .then(|| format!("provider {provider} offers no model {model}"))
}

/// Why an agent's call that runs on `provider` cannot have `model` here, with what to call again
/// with. `None` when it offers it, or when it never said what it offers: its session then says.
pub fn refusal(daemon: &Daemon, provider: &str, model: &str) -> Option<String> {
    let offers = offers(daemon);
    let own = offers.iter().find(|offer| offer.provider == provider)?;
    let mut text = match (&own.models, &own.stopped) {
        (Some(ids), _) if listed_model(ids.iter().map(String::as_str), model).is_some() => {
            return None;
        }
        (Some(_), _) => format!("provider {provider} offers no model {model}"),
        (None, Some(why)) => format!("provider {provider} {why}"),
        (None, None) => return None,
    };
    let (mut calls, mut others) = (Vec::new(), String::new());
    for offer in &offers {
        let Some(id) = offer.models.as_deref().and_then(|ids| nearest(ids, model)) else {
            continue;
        };
        let (of, call) = (offer.provider, arguments(offer.provider, id));
        match &offer.stopped {
            Some(why) => others.push_str(&format!(". {of} offers it, but {why}")),
            None if !offer.signed_in => others.push_str(&format!(
                ". {of} offers it, but is not signed in as far as can be seen here, and may fail: \
                 {call}"
            )),
            None => calls.push(call),
        }
    }
    if !calls.is_empty() {
        return Some(format!("{text}. {}{others}", again(&calls)));
    }
    match &own.models {
        Some(ids) => text.push_str(&format!(": it offers {}", shown(ids))),
        // Nothing to add to what the call is refused with.
        None if others.is_empty() => return None,
        None => {}
    }
    let ready = offers.iter().filter(|o| o.stopped.is_none());
    for offer in ready.filter(|offer| offer.provider != provider) {
        text.push_str(&match &offer.models {
            Some(ids) => format!("; {} offers {}", offer.provider, shown(ids)),
            None => format!("; {} has not said yet what it offers", offer.provider),
        });
    }
    Some(text + &others)
}

/// The same for what runs in `project` on its own provider, or the one of new sessions, when
/// `provider` is left out (a routine, a bot).
pub fn refusal_in(
    daemon: &Daemon,
    project: &Project,
    provider: Option<&str>,
    model: Option<&str>,
) -> Option<String> {
    let taken = || {
        let asked = Asked {
            provider: None,
            model: None,
            effort: None,
        };
        providers::choose(daemon, project, asked)
            .ok()
            .map(|(provider, _)| provider.name)
    };
    refusal(daemon, provider.or_else(taken)?, model?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_is_found_whichever_way_its_provider_writes_it() {
        let ids = |ids: &[&str]| -> Vec<String> { ids.iter().map(|id| (*id).to_owned()).collect() };
        let claude = ids(&["default", "opus", "sonnet"]);
        let opencode = ids(&["anthropic/claude-sonnet-5", "openai/gpt-5.5"]);
        for (offered, asked, found) in [
            (&claude, "sonnet", Some("sonnet")),
            (&claude, "claude-sonnet-5", Some("sonnet")),
            (&claude, "anthropic/claude-sonnet-5", Some("sonnet")),
            (&opencode, "sonnet", Some("anthropic/claude-sonnet-5")),
            (&opencode, "gpt-5.5", Some("openai/gpt-5.5")),
            (&claude, "gpt-5.5", None),
            (&opencode, "haiku", None),
        ] {
            assert_eq!(nearest(offered, asked), found, "{asked} of {offered:?}");
        }
        let many: Vec<String> = (0..25).map(|n| format!("m{n}")).collect();
        assert!(shown(&many).ends_with("m19 and 5 more"));
    }
}

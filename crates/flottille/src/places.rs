//! Where a session may run on its machine (#2573, `docs/design.md` §5.9, `docs/agents.md`, "A change
//! of account"): the accounts signed in and the providers ready, each with how much of it is used,
//! and the user's choice of one for a session (`agent.account`). The change itself is
//! `agents::change_place`'s, as a bot's.

use std::collections::HashSet;
use std::sync::Arc;

use flottille_core::agent::Agent;
use flottille_core::paths::Paths;
use flottille_core::provider::{DEFAULT_ACCOUNT, Settings};
use flottille_core::store::{Next, QuotaLimit};
use serde_json::{Value, json};

use crate::agents;
use crate::daemon::Daemon;
use crate::projects::Failure;
use crate::providers::{self, Check, Provider, Version};

/// An account signed in, or a provider that has one.
struct Place {
    provider: &'static str,
    /// Empty for a provider that has one.
    account: String,
    /// How much of its most used window is used, in percent, when a session on it said it.
    used: Option<u64>,
}

impl Place {
    fn title(&self) -> String {
        crate::quota::account_said(self.provider, &self.account)
    }
}

/// The places of this machine, read once for a whole list of sessions.
pub struct Places {
    all: Vec<Place>,
    limits: Vec<QuotaLimit>,
    /// The accounts one of whose windows is full.
    full: HashSet<(String, String)>,
}

/// Whether something signs `check`'s provider in.
fn signs_in(check: &Check) -> bool {
    check.overridden.is_some() || check.login_present || check.api_key.is_some()
}

/// Whether an agent can run on `account` of `provider` now: there, ready and signed in.
pub fn can_run(paths: &Paths, provider: &'static Provider, account: &str) -> bool {
    let ready = |signed_in: fn(&Check) -> bool| {
        Settings::load(paths).is_ok_and(|settings| {
            let check = Check::on(provider, paths, &settings, Version::Known, account);
            check.ready() && signed_in(&check)
        })
    };
    match crate::accounts::has(provider.name) {
        true => {
            crate::accounts::cannot_run(paths, provider.name, account).is_none() && ready(|_| true)
        }
        false => ready(signs_in),
    }
}

/// [`can_run`] looked at for real, its program asked, off the runtime's thread: why `agent` cannot
/// start on `next` now.
pub async fn startable(daemon: &Daemon, agent: &Agent, next: &Next) -> Result<(), String> {
    let name = next.provider.as_deref().unwrap_or(&agent.provider);
    let provider = providers::get(name).ok_or_else(|| format!("there is no provider {name}"))?;
    let (paths, account) = (daemon.paths.clone(), next.account.clone());
    crate::timings::spawn_blocking(move || {
        providers::startable(&paths, provider, Some(&account))?;
        match why_not(&paths, provider, &account) {
            None => Ok(()),
            Some(why) => Err(format!(
                "{} is {why}",
                crate::quota::account_said(provider.name, &account)
            )),
        }
    })
    .await
    .map_err(|error| error.to_string())?
}

/// Why an agent cannot run on `account` of `provider` now, in the few words its place is shown with;
/// `None` when it can, as far as is known.
fn why_not(paths: &Paths, provider: &'static Provider, account: &str) -> Option<&'static str> {
    if can_run(paths, provider, account) {
        return None;
    }
    let settings = Settings::load(paths).unwrap_or_default();
    let check = Check::on(provider, paths, &settings, Version::Known, account);
    let added = settings.added_accounts(provider.name);
    let named = account == DEFAULT_ACCOUNT || added.iter().any(|a| a.name == account);
    Some(match crate::accounts::has(provider.name) {
        _ if !check.ready() => "not ready",
        true if !named => "removed",
        _ => "not signed in",
    })
}

impl Places {
    pub fn read(daemon: &Daemon) -> Places {
        let settings = Settings::load(&daemon.paths).unwrap_or_default();
        let mut all = Vec::new();
        for provider in providers::PROVIDERS {
            let on = |account: &str| {
                Check::on(provider, &daemon.paths, &settings, Version::Known, account)
            };
            // Each account is looked at: one's catalogue may be refused, and another's not.
            let accounts = match crate::accounts::has(provider.name) {
                true => crate::accounts::usable(&daemon.paths, provider.name, &settings)
                    .into_iter()
                    .filter(|account| on(account).ready())
                    .collect(),
                false => {
                    let check = on("");
                    let runs = check.ready() && signs_in(&check);
                    runs.then(String::new).into_iter().collect::<Vec<_>>()
                }
            };
            let provider = provider.name;
            all.extend(accounts.into_iter().map(|account| Place {
                used: providers::most_used(daemon, provider, &account),
                provider,
                account,
            }));
        }
        Places {
            all,
            limits: crate::quota::limits(daemon),
            full: crate::quota::full_accounts(daemon),
        }
    }

    fn limited(&self, place: &Place, model: Option<&String>) -> bool {
        let of = (place.provider.to_owned(), place.account.clone());
        self.full.contains(&of)
            || self.limits.iter().any(|limit| {
                limit.provider == place.provider
                    && limit.account == place.account
                    && crate::quota::of_model(limit, model)
            })
    }

    /// `places` of a session's line, the one it is on first: how much of each is used, whether the
    /// session runs there (`runs`), is about to (`next`, and why it waits, `waits`, while it cannot
    /// run there), and may go there (`continues`). `null` with
    /// a single one, and for a child, a bot's record or a session that ended, which choose none.
    pub fn shown(&self, daemon: &Daemon, agent: &Agent) -> Value {
        if agent.is_child()
            || agent.state.is_final()
            || agent.project.is_empty()
            || crate::across::is_stand_in(&agent.id)
        {
            return Value::Null;
        }
        let own = crate::accounts::of(agent);
        let runs = |place: &Place| place.provider == agent.provider && place.account == own;
        // Chosen, whether it can run there now or not: it is given up all the same.
        let next = daemon.read(|store| store.next(&agent.id)).ok().flatten();
        let former = daemon.read(|store| store.former(&agent.id)).ok().flatten();
        let had = |place: &Place| {
            former.as_ref().is_some_and(|former| {
                former.provider == place.provider
                    && crate::accounts::of_former(former) == place.account
            })
        };
        let is_next = |place: &Place| {
            next.as_ref().is_some_and(|next| {
                next.provider.as_deref().unwrap_or(&agent.provider) == place.provider
                    && next.account == place.account
            })
        };
        let model = agent.pending.model.as_ref().or(agent.taken.model.as_ref());
        let mut places: Vec<&Place> = self.all.iter().collect();
        // Signed out since, it is where the session is all the same.
        let gone = providers::get(&agent.provider)
            .filter(|_| !places.iter().any(|place| runs(place)))
            .map(|provider| Place {
                provider: provider.name,
                account: own.clone(),
                used: providers::most_used(daemon, provider.name, &own),
            });
        places.extend(&gone);
        let waits = next.as_ref().and_then(|next| {
            let name = next.provider.as_deref().unwrap_or(&agent.provider);
            why_not(&daemon.paths, providers::get(name)?, &next.account)
        });
        let chosen = next
            .as_ref()
            .filter(|_| !places.iter().any(|place| is_next(place)))
            .and_then(|next| {
                let name = next.provider.as_deref().unwrap_or(&agent.provider);
                let provider = providers::get(name)?.name;
                Some(Place {
                    provider,
                    account: next.account.clone(),
                    used: providers::most_used(daemon, provider, &next.account),
                })
            });
        places.extend(&chosen);
        if places.len() < 2 {
            return Value::Null;
        }
        places.sort_by_key(|place| !runs(place));
        let shown = places.into_iter().map(|place| {
            let (runs, comes) = (runs(place), is_next(place));
            // Its model is its provider's alone: another provider is judged whole.
            let limited = self.limited(place, model.filter(|_| place.provider == agent.provider));
            let continues = match next {
                // Back where it is: the change is given up.
                Some(_) if runs => true,
                // The session it had is kept there while the new one never opened: it goes back to
                // it, its limit reached or not.
                _ => !runs && !comes && (!limited || had(place)),
            };
            json!({"provider": place.provider, "account": place.account, "title": place.title(),
                "used": place.used.max(limited.then_some(100)), "runs": runs, "next": comes,
                "waits": waits.filter(|_| comes), "continues": continues})
        });
        shown.collect()
    }
}

/// `agent.account`: the session runs on `account` of `provider` from its next turn, at once when it
/// waits at its usage limit. Where it can go is said when it cannot go there.
pub fn call(daemon: &Arc<Daemon>, params: Value) -> Result<Value, Failure> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Asked {
        agent: String,
        provider: String,
        #[serde(default)]
        account: Option<String>,
    }
    let asked: Asked = serde_json::from_value(params)?;
    let agent = agents::find(daemon, &asked.agent)?;
    agents::refuse_any_child(daemon, &agent, "chooses the account it runs on")?;
    agents::refuse_final(&agent)?;
    let places = Places::read(daemon).shown(daemon, &agent);
    let places = places.as_array().map_or(&[][..], Vec::as_slice);
    let can: Vec<&str> = places
        .iter()
        .filter(|place| place["continues"] == true)
        .filter_map(|place| place["title"].as_str())
        .collect();
    let refused = |why: String| {
        let can = match can.is_empty() {
            true => "nothing else can run it now".to_owned(),
            false => format!("it can continue on {}", can.join(", ")),
        };
        Err(Failure::refused(format!("agent {} {why}: {can}", agent.id)))
    };
    // An account is named, never taken: a provider that has several says which.
    if asked.account.is_none() && crate::accounts::several(&daemon.paths, &asked.provider) {
        return refused(format!(
            "continues on an account of {} you name",
            asked.provider
        ));
    }
    let account = crate::accounts::counted(&asked.provider, asked.account.as_deref());
    let on = crate::quota::account_said(&asked.provider, &account);
    let found = places
        .iter()
        .find(|place| place["provider"] == *asked.provider && place["account"] == *account);
    match found {
        Some(place) if let Some(why) = place["waits"].as_str() => {
            return refused(format!("waits for {on} already, which is {why}"));
        }
        Some(place) if place["continues"] == true || place["next"] == true => {}
        Some(place) if place["runs"] == true => return refused(format!("runs on {on} already")),
        Some(_) => {
            return refused(format!(
                "cannot continue on {on}, whose usage limit is reached"
            ));
        }
        None => return refused(format!("cannot run on {on} here")),
    }
    let next = Next {
        provider: (asked.provider != agent.provider).then_some(asked.provider),
        account,
    };
    let waits = crate::quota::waits(daemon, &agent.id);
    let changes = agents::change_place(daemon, &agent.id, &next)?;
    Ok(json!({"on": on, "changes": changes, "now": changes && waits}))
}

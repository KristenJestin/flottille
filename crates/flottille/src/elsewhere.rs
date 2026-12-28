//! A session at its usage limit goes on elsewhere (#2573, `docs/design.md` §5.9): the user names
//! another account or another provider, and its work goes on there in a new session, in the same
//! place, by the hand-over a session that cannot go on has (`docs/agents.md`, "Replacement"): its
//! first message, a summary of its conversation when a model with room can write it, and its latest
//! messages word for word.
//!
//! **Nothing is done twice**: the new session is written, takes what waited and what the old one
//! leads and watches, and the old one is marked, in one write ([`flottille_core::store::Store::go_on_in`]).
//! Neither the reset, nor the sweep, nor a restart, nor a try wakes the old one after it, and what
//! comes for it later goes to the new one, until the user writes to it. Before that write nothing
//! is changed: a daemon stopped while the summary is written leaves a session that waits.

use std::sync::Arc;

use flottille_core::agent::{Agent, AgentState};
use flottille_core::approval::{self, Delivery};
use flottille_core::provider::{DEFAULT_ACCOUNT, Settings, WITH_ACCOUNTS};
use flottille_core::store::{GoneOn, now_ms};
use serde_json::{Value, json};

use crate::agents::{self, New};
use crate::daemon::Daemon;
use crate::deliveries;
use crate::projects::Failure;
use crate::providers::{self, Version};

/// The kind of what the old session is told, read with what the user writes to it, if they do.
pub const KIND: &str = "went-on";

/// Where a session may run on this machine: an account signed in, or a provider that has one.
struct Place {
    provider: &'static str,
    /// Empty for a provider that has one.
    account: String,
    /// How much of its most used window is used, in percent, when a session said it.
    used: Option<u64>,
    /// Its own limit is reached.
    limited: bool,
}

impl Place {
    fn title(&self) -> String {
        crate::quota::account_said(self.provider, &self.account)
    }
}

/// The places `agent` may run on, the one it is on first.
fn places(daemon: &Daemon, agent: &Agent) -> Vec<Place> {
    let Ok(settings) = Settings::load(&daemon.paths) else {
        return Vec::new();
    };
    let own = crate::accounts::counted(&agent.provider, agent.account.as_deref());
    let mut found: Vec<(&'static str, String)> = Vec::new();
    for check in providers::checks(&daemon.paths, &settings, Version::Known) {
        let name = check.provider.name;
        if !check.ready() {
            continue;
        }
        let signed_in =
            check.overridden.is_some() || check.login_present || check.api_key.is_some();
        match WITH_ACCOUNTS.contains(&name) {
            // A key in the environment signs every account in as the same one.
            true if check.api_key.is_none() => found.extend(
                crate::accounts::usable(&settings)
                    .into_iter()
                    .map(|account| (name, account)),
            ),
            _ if signed_in && name != agent.provider => {
                found.push((name, crate::accounts::counted(name, None)));
            }
            _ => {}
        }
    }
    found.retain(|(provider, account)| *provider != agent.provider || *account != own);
    let here = providers::get(&agent.provider).map(|provider| (provider.name, own));
    let model = agent.pending.model.as_ref().or(agent.taken.model.as_ref());
    here.into_iter()
        .chain(found)
        .map(|(provider, account)| {
            let same = provider == agent.provider;
            let limited = crate::quota::spent(daemon, provider, &account, model.filter(|_| same));
            Place {
                used: providers::most_used(daemon, provider, &account).max(limited.then_some(100)),
                provider,
                account,
                limited,
            }
        })
        .collect()
}

/// Whether the work of `agent` can go on in another session: a session of the user's or one an
/// agent leads, neither a child, a bot, nor a session an extension drives.
fn may_go_on(daemon: &Daemon, agent: &Agent) -> bool {
    !agent.is_child()
        && !crate::bots::is_bot(daemon, &agent.id)
        && !crate::extensions::started(daemon, &agent.id)
        && crate::launches::launched_from(daemon, &agent.id)
            .is_none_or(|(_, _, kind)| kind != "child")
}

/// `accounts` of a session that waits: each place it may run on, the one it is on first, how much
/// of it is used, and whether its work can go on there (`continues`).
pub fn shown(daemon: &Daemon, agent: &Agent) -> Value {
    let may = may_go_on(daemon, agent);
    let places = places(daemon, agent);
    json!(
        places
            .iter()
            .enumerate()
            .map(|(at, place)| {
                json!({"provider": place.provider, "account": place.account,
                    "title": place.title(), "used": place.used, "limited": place.limited,
                    "continues": may && at > 0 && !place.limited})
            })
            .collect::<Vec<_>>()
    )
}

/// Where the work of `id` is about to go on, while its summary is written.
pub fn continuing(daemon: &Daemon, id: &str) -> Option<String> {
    daemon.continuing.lock().unwrap().get(id).cloned()
}

/// `agent.continue`: the work of a session that waits at its usage limit goes on in a new one, on
/// `provider` and its `account`. Answered at once: its summary is written behind, then
/// `agent.went_on` names the new session, or `agent.continue_failed` says why there is none.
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
    agents::refuse_any_child(daemon, &agent, "chooses where its work goes on")?;
    let refused = |why: String| Err(Failure::refused(format!("agent {} {why}", agent.id)));
    if !may_go_on(daemon, &agent) {
        return refused("is driven by an extension: it goes on where it is".into());
    }
    let waits = daemon
        .read(|store| store.quota_wait(&agent.id))?
        .is_some_and(|wait| wait.waits());
    if !waits || agent.state != AgentState::Idle {
        return refused("does not wait for its quota".into());
    }
    let mut offered = places(daemon, &agent);
    offered.remove(0);
    offered.retain(|place| !place.limited);
    let names = |offered: &[Place]| match offered.is_empty() {
        true => "nothing else can run it now".to_owned(),
        false => {
            let names: Vec<String> = offered.iter().map(Place::title).collect();
            format!("it can go on on {}", names.join(", "))
        }
    };
    // An account is named, never taken: a provider that has several says which.
    if asked.account.is_none() && WITH_ACCOUNTS.contains(&asked.provider.as_str()) {
        return refused(format!(
            "goes on on an account of {} you name: {}",
            asked.provider,
            names(&offered)
        ));
    }
    let account = asked.account.unwrap_or_default();
    let Some(at) = offered
        .iter()
        .position(|place| place.provider == asked.provider && place.account == account)
    else {
        let wanted = crate::quota::account_said(&asked.provider, &account);
        return refused(format!("cannot go on on {wanted}: {}", names(&offered)));
    };
    let place = offered.swap_remove(at);
    let on = place.title();
    {
        let mut continuing = daemon.continuing.lock().unwrap();
        if let Some(there) = continuing.get(&agent.id) {
            return refused(format!("is going on on {there} already"));
        }
        continuing.insert(agent.id.clone(), on.clone());
    }
    let going = Going {
        daemon: daemon.clone(),
        id: agent.id.clone(),
    };
    agents::record(
        daemon,
        &agent.id,
        "agent.continuing",
        json!({"on": on}),
        false,
    );
    tokio::spawn(async move {
        let (daemon, id) = (going.daemon.clone(), going.id.clone());
        let went = go(&daemon, &agent, &place).await;
        // Before it is said: who reads the session then finds it so.
        drop(going);
        if let Err(why) = went {
            agents::record(
                &daemon,
                &id,
                "agent.continue_failed",
                json!({"on": place.title(), "reason": why}),
                false,
            );
        }
    });
    Ok(json!({"on": on}))
}

/// The session is no longer about to go on elsewhere once this is dropped, whatever came of it.
struct Going {
    daemon: Arc<Daemon>,
    id: String,
}

impl Drop for Going {
    fn drop(&mut self) {
        self.daemon.continuing.lock().unwrap().remove(&self.id);
    }
}

/// Writes the summary of `old`, then the session its work goes on in: why there is none, else.
async fn go(daemon: &Arc<Daemon>, old: &Agent, place: &Place) -> Result<(), String> {
    let on = place.title();
    let summary =
        crate::compaction::summary_elsewhere(daemon, &old.id, place.provider, &place.account).await;
    let said = |failure: Failure| failure.message;
    let ready = agents::ready(daemon, &old.project, old.workspace.as_deref(), false)
        .await
        .map_err(said)?;
    // As it is now: a long summary leaves the time to change its title, its model or its mode.
    let old = agents::find(daemon, &old.id).map_err(said)?;
    let titles = crate::titles::shown(daemon, [&old]).unwrap_or_default();
    let title = titles.get(&old.id).filter(|title| !title.is_empty());
    let same = place.provider == old.provider;
    let keep = |of: fn(&flottille_core::agent::Choices) -> &Option<String>| {
        [&old.pending, &old.chosen]
            .into_iter()
            .find_map(|choices| of(choices).clone())
            .filter(|_| same)
    };
    let role = crate::roles::role(&old.role).ok_or("its role is gone")?;
    let mut agent = agents::made_of(
        daemon,
        ready,
        New {
            id: None,
            workspace: old.workspace.clone(),
            preparing: false,
            role,
            parent: None,
            title: title.cloned(),
            brief: crate::compaction::elsewhere_body(
                daemon,
                &old,
                title.map_or("untitled", String::as_str),
                &on,
                summary.as_deref(),
            ),
            provider: Some(place.provider.to_owned()),
            model: keep(|choices| &choices.model),
            effort: keep(|choices| &choices.effort),
            gate_mode: Some(crate::judge::mode(daemon, &old.id)),
            launched_by: old.launched_by.clone(),
            led: old.led,
            launched: None,
            account: Some(match place.account.as_str() {
                "" => DEFAULT_ACCOUNT.to_owned(),
                account => account.to_owned(),
            }),
        },
    )
    .map_err(said)?;
    agent.titled_by.clone_from(&old.titled_by);
    agent.pinned = old.pinned;
    let brief = agent.brief.clone().unwrap_or_default();
    bring_pictures(daemon, &old.id, &agent.id);
    let now = agents::created_data(&agent);
    let gone = GoneOn {
        from: &old.id,
        agent: &agent,
        created: now.clone(),
        // Only replays a conversation: nobody said it, and no client shows it as said.
        first: delivery(
            &agent.id,
            "resume",
            flottille_core::prompt::replay_id(&format!("brief-{}-0", agent.id)),
            brief,
        ),
        told: delivery(
            &old.id,
            KIND,
            format!("{KIND}-{}-{}", old.id, agent.id),
            format!(
                "While you waited at your usage limit, the user had your work go on in another \
                 session, {} on {on}: it took what waited for you and works in the same place. Do \
                 only what the user asks you here, and look at what is there before you change it.",
                crate::tree::named(&agent)
            ),
        ),
        on: &on,
        summary: summary.is_some(),
    };
    let written = daemon.write_all(|store| {
        let events = store.go_on_in(&gone)?;
        Ok((events.is_some(), events.unwrap_or_default()))
    });
    match written {
        Ok(true) => {}
        Ok(false) => {
            deliveries::forget_images(&daemon.paths, &agent.id);
            return Err("it no longer waits: it went on by itself".into());
        }
        Err(error) => {
            deliveries::forget_images(&daemon.paths, &agent.id);
            return Err(error.to_string());
        }
    }
    crate::extensions::heard(daemon, &[("agent.created", now)]);
    // Its open questions are in what the new one was given: it asks again what it needs.
    if old.waiting_on_answer {
        let _ = daemon.write(|store| {
            let change = flottille_core::store::AgentChange {
                waiting_on_answer: Some(false),
                ..Default::default()
            };
            Ok(((), store.change_agent(&old.id, change, None)?.1))
        });
        crate::tree::answered(daemon, &old.id, "went on elsewhere");
    }
    crate::bot_sessions::tell_launcher(
        daemon,
        old.launched_by.as_deref().filter(|_| old.led),
        &agent.id,
        &format!(
            "the session {} reached its usage limit, and the user had its work go on in a new \
             session, {} on {on}: you lead that one from now on, and \
             what you send to the first one reaches it.",
            crate::tree::named(&old),
            crate::tree::named(&agent)
        ),
    );
    crate::memory::digest::give(daemon, &agent).await;
    deliveries::ring(daemon, &agent.id);
    Ok(())
}

fn delivery(agent: &str, kind: &str, id: String, body: String) -> Delivery {
    Delivery {
        id,
        agent: agent.to_owned(),
        kind: kind.to_owned(),
        body: flottille_core::secrets::mask(&body, &std::env::vars_os().collect()),
        typed: None,
        commands: Vec::new(),
        quotes: Vec::new(),
        seen: flottille_core::approval::Seen::Before,
        urgency: approval::BETWEEN_TURNS.to_owned(),
        state: "queued".into(),
        created_at: now_ms(),
        sent_at: None,
        images: Vec::new(),
    }
}

/// The pictures of what waited go with it: the new session reads them in its own folder. One that
/// cannot be brought leaves its message without it.
fn bring_pictures(daemon: &Daemon, from: &str, to: &str) {
    let queued = daemon.read(|store| store.deliveries(from, "queued"));
    let queued = queued.unwrap_or_default();
    let names: Vec<&String> = queued.iter().flat_map(|waits| &waits.images).collect();
    let (from, to) = (daemon.paths.images(from), daemon.paths.images(to));
    if !names.is_empty() && std::fs::create_dir_all(&to).is_ok() {
        for name in names {
            let _ = std::fs::copy(from.join(name), to.join(name));
        }
    }
}

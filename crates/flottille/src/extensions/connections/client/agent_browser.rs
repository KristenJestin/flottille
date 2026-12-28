//! agent-browser's browser in the window (#1691), as v0.4.8 had it: one server, whose own session
//! and those its agents opened (agent-browser's `--session`, a socket each) are cards; its picture
//! asked through the server; a switch saved and loaded through agent-browser's `state_save` and
//! `state_load`; its sessions watched by their sockets. Its browser outlives its server.

use std::collections::HashMap;
use std::sync::{Arc, Weak};

use serde_json::{Value, json};

use super::super::agent_browser::{CLOSE as OWN_CLOSE, OPEN};
use super::super::network::Session;
use super::super::views::thumbnail;
use super::{
    Route, Running, Server, agents_of, browser_closed, browser_display, ended, entries, existing,
    keep, own_call, picture_of, routed, said_by, server_of, shown_said, start, stop_running,
    switch_failed, vault_of, watch_every,
};
use crate::daemon::Daemon;
use crate::extensions::connections::{self, State};
use crate::mcp::Grant;

/// The session of agent-browser's the connection's server drives: its own, which no `--session`
/// names.
pub(super) const SERVER_SESSION: &str = "default";

/// The user shows the browser of the connection `name`, or hides it (`shown`), from the window
/// (#1691): as the agent's `headed` does, the browser is started again in that mode, this visit's
/// session cookies and storage carried across, on the page it was on; its agents are told. The
/// agent's calls are never refused for it: the user and the agent are on an equal footing. Only
/// the server's own session is switched: a session of its own is another browser, which the
/// server does not start.
pub(crate) async fn show(daemon: &Arc<Daemon>, name: &str, shown: bool) -> Result<Value, String> {
    let server = server_of(daemon, name);
    let mut turn = server.turn.clone().lock_owned().await;
    let Some((declaration, row, state)) = connections::now_of(daemon, name) else {
        return Err(format!("there is no connection {name}"));
    };
    if state != State::Ready {
        return Err(format!("the connection {name} is {} now", state.word()));
    }
    let pin = row.pin.clone().expect("a ready connection is pinned");
    if connections::adapters::applying(&pin).is_none() {
        return Err(format!(
            "the connection {name} has no browser Flottille knows"
        ));
    }
    let views = &daemon.extensions.connections.views;
    let Some(card) = views.card(name, SERVER_SESSION) else {
        return Err(format!("the connection {name} has no browser open"));
    };
    // Before anything is asked of it: agent-browser starts a browser again at any command but
    // `close`, and a window the user closed keeps its card until the watch has looked twice.
    let session = match vault_of(daemon, name) {
        Ok(vault) => connections::agent_browser::session_states(vault.path())
            .await
            .into_iter()
            .find(|(session, _)| session == SERVER_SESSION)
            .map(|(_, state)| state),
        Err(_) => Some(Session::Unknown),
    };
    match session {
        Some(Session::Open) => {}
        // As the watch holds it: a socket that cannot be told ends no browser.
        Some(Session::Unknown) => {
            return Err(format!(
                "whether the browser of the connection {name} still runs cannot be told now: \
                 nothing was changed"
            ));
        }
        None | Some(Session::Closed | Session::Gone) => {
            ended(daemon, name, SERVER_SESSION, &server, &mut turn, card).await;
            let asked = if shown { "shown" } else { "hidden" };
            return Err(format!(
                "the browser of the connection {name} was not {asked}: its browser was closed"
            ));
        }
    }
    // Shown is a window that exists, as the card says: one asked for where no window can be
    // runs headless, and Show then says why.
    let current = turn.as_ref().map_or_else(
        || browser_display(daemon, name).is_some(),
        |running| running.display.is_some(),
    );
    if current == shown {
        return Ok(json!({"name": name, "session": SERVER_SESSION, "shown": shown}));
    }
    // Shown where no window can be: said as it is, the browser left running as it was.
    if shown
        && browser_display(daemon, name).is_none()
        && let Err(why) = crate::display::share(&daemon.paths, name)
    {
        return Err(format!(
            "the browser of the connection {name} cannot be shown on the screen of its machine: \
             {why}. It runs on headless, as it was"
        ));
    }
    let agents = agents_of(&views.of(name));
    // A browser whose server stopped while it idled: its server started again to save its visit.
    if turn.is_none() {
        let running = start(daemon, &declaration, SERVER_SESSION, current).await?;
        keep(daemon, (name, SERVER_SESSION), &server, &mut turn, running);
    }
    let saved = match turn.as_ref() {
        Some(running) => Some(saved_state(daemon, name, running).await),
        None => None,
    };
    // Its tabs' agents go to the page it reopens (#1846): the server's own Chrome alone
    // restarts.
    server.owners.lock().unwrap().carry(SERVER_SESSION);
    if let Some(running) = turn.take() {
        *server.leader.lock().unwrap() = None;
        stop_running(running).await;
    }
    browser_closed(daemon, &server).await;
    let started =
        match start(daemon, &declaration, SERVER_SESSION, shown).await {
            Ok(running) if connections::changes(&pin, &running.listing).is_empty() => Ok(running),
            Ok(running) => {
                stop_running(running).await;
                Err("its server changed as it started again: the next call says what, and asks for \
                 a review"
                .to_owned())
            }
            Err(why) => Err(why),
        };
    let running = match started {
        Ok(running) => running,
        Err(why) => {
            drop(turn);
            switch_failed(daemon, name, SERVER_SESSION, "user", &agents);
            connections::changed_event(daemon, name, None);
            return Err(format!(
                "the browser of the connection {name} was closed to be started again, and could \
                 not start: {why}"
            ));
        }
    };
    keep(daemon, (name, SERVER_SESSION), &server, &mut turn, running);
    // Started again by the user: its idle time counts from now, and no call is told (#1865).
    super::chrome_used(daemon, name, None);
    connections::changed_event(daemon, name, None);
    let running = turn.as_ref().expect("kept");
    let url = saved.as_ref().and_then(|saved| saved.url.clone());
    let loaded = match saved {
        Some(saved) => loaded_state(running, saved).await,
        None => false,
    };
    let headed = running.display.is_some();
    // Opened here, on the page it was on or a blank one: a look never starts a browser.
    let url = url
        .filter(|url| connections::adapters::web_address(url).is_some())
        .unwrap_or_else(|| "about:blank".to_owned());
    own_call(running, OPEN, json!({"url": url, "headed": headed})).await;
    views.change(name, SERVER_SESSION, |card| {
        card.lost = Some(connections::views::lost(loaded));
    });
    let why = match headed {
        true => "after you showed it",
        false => "after you hid it",
    };
    tabs_owned(daemon, name, running, None, None).await;
    refreshed(daemon, name, running, None, why).await;
    let not_shown = running.headless.clone().filter(|_| shown);
    let said = match (headed, &not_shown) {
        (true, _) => format!(
            "The user showed the browser of the connection {name} on their screen: it was \
             started again shown, on the page it was on, with its sign-ins and this visit's \
             session. A form not sent and the page's history did not come across. The user may \
             act in it as you do; your browser actions go on as before."
        ),
        (false, Some(_)) => format!(
            "The user asked to show the browser of the connection {name}, which could not be \
             shown: it was started again headless, on the page it was on, with its sign-ins and \
             this visit's session. A form not sent and the page's history did not come across; \
             your browser actions go on as before."
        ),
        (false, None) => format!(
            "The user hid the browser of the connection {name}: it was started again headless, on \
             the page it was on, with its sign-ins and this visit's session. A form not sent and \
             the page's history did not come across; your browser actions go on as before."
        ),
    };
    for agent in &agents {
        crate::deliveries::queue(daemon, agent, "browser", None, &said);
    }
    shown_said(
        daemon,
        (name, SERVER_SESSION),
        &agents,
        "user",
        shown,
        headed,
        not_shown.as_deref(),
    );
    drop(turn);
    watching(daemon, name, &server);
    match not_shown {
        Some(why) => Err(format!(
            "the browser of the connection {name} could not be shown, and was started again \
             headless: {why}"
        )),
        None => Ok(json!({"name": name, "session": SERVER_SESSION, "shown": headed})),
    }
}

/// agent-browser's Chromes `past` of the connection `name` (by session), each with no call for its
/// idle time of `minutes` (#1865), closed through the server that runs (`agent_browser_close`, the
/// one command that starts no Chrome): their cards fold away, and the next call to each is told.
/// One that no longer runs is only forgotten (one whose window the user closed, its daemon
/// closed, is not told either); one whose socket cannot be told is looked at again
/// at the next look, and one whose close the server did not answer after another idle time.
pub(super) async fn idled(
    daemon: &Arc<Daemon>,
    name: &str,
    server: &Arc<Server>,
    running: &Running,
    past: &[String],
    minutes: u64,
) {
    let states = match vault_of(daemon, name) {
        Ok(vault) => connections::agent_browser::session_states(vault.path()).await,
        Err(_) => return,
    };
    let views = &daemon.extensions.connections.views;
    for session in past {
        let state = states
            .iter()
            .find(|(named, _)| named == session)
            .map(|(_, state)| *state);
        match state {
            Some(Session::Unknown) => continue,
            // A window the user closed leaves agent-browser's daemon: it is closed too, but its
            // Chrome was not stopped for its idle time, and no call is told it was.
            Some(state @ (Session::Open | Session::Closed)) => {
                let mut arguments = json!({});
                if session != SERVER_SESSION {
                    arguments["session"] = json!(session);
                }
                let closed = own_call(running, OWN_CLOSE, arguments)
                    .await
                    .and_then(|result| said_by(&result));
                if closed.is_none() {
                    eprintln!(
                        "flottille daemon: connection {name}: the idle browser of session \
                         {session} could not be closed: its server did not answer"
                    );
                    server
                        .used
                        .lock()
                        .unwrap()
                        .insert(session.clone(), std::time::Instant::now());
                    continue;
                }
                if state == Session::Open {
                    server
                        .chromes_idled
                        .lock()
                        .unwrap()
                        .insert(session.clone(), minutes);
                }
            }
            None | Some(Session::Gone) => {}
        }
        server.used.lock().unwrap().remove(session);
        // Its Chrome ended: the next one gives its tab ids again (#1846).
        server.owners.lock().unwrap().forget(session);
        if let Some(card) = views.removed(name, session) {
            connections::views::changed(daemon, name, &card, false);
        }
    }
}

/// The window looks at the browser of the connection `name` while its view is open: its card
/// brought up to date, if its server runs (a look never starts one). It never waits for the
/// turn: a call that holds it is followed by a look of its own, and the window asks again soon,
/// so looks never pile up behind a long call.
pub(crate) async fn refresh(daemon: &Arc<Daemon>, name: &str) {
    let Some(server) = existing(daemon, name) else {
        return;
    };
    let Ok(turn) = server.turn.try_lock() else {
        return;
    };
    let views = &daemon.extensions.connections.views;
    if let Some(running) = turn.as_ref()
        && views.card(name, SERVER_SESSION).is_some()
    {
        refreshed(daemon, name, running, None, "refreshed").await;
    }
}

/// The card of the server's browser brought up to date: its title, its address and its picture,
/// asked at once through the server itself, `by` the agent whose action it follows, if any; the
/// cards of the sessions of their own open in it listed, those that closed gone. Each change said
/// (`connection.browser`). The full-sized picture agent-browser wrote for it is removed once the
/// small one is made, and a picture the same as the last is no change: the daemon never asks for
/// `ifChanged`, whose baseline is the agent's.
pub(super) async fn refreshed(
    daemon: &Arc<Daemon>,
    name: &str,
    running: &Running,
    by: Option<&Grant>,
    why: &str,
) {
    let views = &daemon.extensions.connections.views;
    let vault = vault_of(daemon, name).ok();
    let shots = vault
        .as_ref()
        .map(|vault| connections::agent_browser::screenshots(vault.path()));
    let states = match &vault {
        Some(vault) => connections::agent_browser::session_states(vault.path()).await,
        None => Vec::new(),
    };
    let state_of = |session: &str| {
        states
            .iter()
            .find(|(named, _)| named == session)
            .map(|(_, state)| *state)
    };
    // Only a browser whose daemon answers with Chrome running is asked: agent-browser starts one
    // again at its daemon's next command, so a look at one the user closed would reopen it.
    let live = state_of(SERVER_SESSION) == Some(Session::Open);
    let before = shots.as_deref().map(entries).unwrap_or_default();
    let (title, url, shot) = match live {
        true => tokio::join!(
            own_call(running, "agent_browser_get_title", json!({})),
            own_call(running, "agent_browser_get_url", json!({})),
            own_call(running, "agent_browser_screenshot", json!({})),
        ),
        false => (None, None, None),
    };
    // Under the turn: no screenshot of the agent's was taken meanwhile.
    if let Some(shots) = &shots {
        for made in entries(shots).difference(&before) {
            let _ = std::fs::remove_file(shots.join(made));
        }
    }
    let picture = shot.as_ref().and_then(picture_of);
    // Decoded and made small off the daemon's threads: 20 to 35 ms for a real page.
    let picture = match picture {
        Some(bytes) => crate::timings::spawn_blocking(move || thumbnail(&bytes))
            .await
            .ok()
            .flatten(),
        None => None,
    };
    let root = by.map(|grant| crate::tree::root_of(daemon, &grant.agent));
    let shown = running.display.is_some();
    let now = flottille_core::store::now_ms() as u64;
    // Masked as where the agent works says, read before the card is changed.
    let place = by
        .map(|grant| grant.place.clone())
        .or_else(|| views.card(name, SERVER_SESSION).and_then(|card| card.place));
    let masks = connections::views::Masking::read(place).await;
    // No browser runs: no card is made of it, and one that is there is the watch's to end.
    let changed = live
        && views.change(name, SERVER_SESSION, |card| {
            if let (Some(grant), Some(root)) = (by, &root) {
                card.agents.insert(grant.agent.clone());
                card.roots.insert(root.clone());
                card.place = Some(grant.place.clone());
            }
            card.shown = Some(shown);
            let masked = |text: String| masks.text(&text);
            if let Some(title) = title.as_ref().and_then(said_by) {
                card.title = masked(title);
            }
            if let Some(url) = url.as_ref().and_then(said_by) {
                card.url = masked(url);
            }
            if let Some((picture, size)) = picture
                && card.picture.as_ref() != Some(&picture)
            {
                card.picture = Some(picture);
                card.size = Some(size);
                card.changed_at = Some(now);
                card.why = Some(why.to_owned());
            }
            // After its action, the page active is the session's own tab (#1937).
            if let Some(root) = &root {
                let page = connections::views::Page::of(card);
                card.pages.insert(root.clone(), page);
            }
        });
    let server = views.card(name, SERVER_SESSION).unwrap_or_default();
    if changed {
        connections::views::changed(daemon, name, &server, true);
    }
    // The sessions of agent-browser's the agents opened beside the server's: a card each, of the
    // sessions the server's card belongs to. Whether one is shown is its own, which the server
    // does not know: none is said. One whose socket cannot be told keeps its card; only one
    // nobody listens on any more goes.
    let named = || {
        states
            .iter()
            .filter(|(session, _)| session != SERVER_SESSION)
    };
    let open: Vec<String> = named()
        .filter(|(_, state)| matches!(state, Session::Open | Session::Closed))
        .map(|(session, _)| session.clone())
        .collect();
    let kept: Vec<String> = named()
        .filter(|(_, state)| *state != Session::Gone)
        .map(|(session, _)| session.clone())
        .collect();
    for session in &open {
        let changed = views.change(name, session, |card| {
            card.agents.clone_from(&server.agents);
            card.roots.clone_from(&server.roots);
            card.title = session.clone();
        });
        if changed && let Some(card) = views.card(name, session) {
            connections::views::changed(daemon, name, &card, true);
        }
    }
    for card in views.keep_sessions(name, &kept) {
        connections::views::changed(daemon, name, &card, false);
    }
}

/// What a look at the tabs of a session of agent-browser's found.
pub(super) enum Tabs {
    Listed(Vec<super::Seen>),
    /// Its Chrome runs, and its tabs could not be read.
    Unread,
    /// No Chrome of it runs: its tabs went with it.
    Ended,
    /// Whether it runs cannot be told: its socket did not accept, looked at again
    /// (`session_told`). Neither an end nor a Chrome that runs (#2606).
    Unanswered,
}

/// The tabs open in agent-browser's session `place` (the server's own for `None`) (#1846),
/// asked only while that session's Chrome runs (a command would start one).
pub(super) async fn tabs_now(
    daemon: &Daemon,
    name: &str,
    running: &Running,
    place: Option<&str>,
) -> Tabs {
    let Ok(vault) = vault_of(daemon, name) else {
        return Tabs::Unanswered;
    };
    let session = place.unwrap_or(SERVER_SESSION);
    match connections::agent_browser::session_told(vault.path(), session).await {
        Session::Open => tabs_read(running, place)
            .await
            .map_or(Tabs::Unread, Tabs::Listed),
        Session::Closed | Session::Gone => Tabs::Ended,
        Session::Unknown => Tabs::Unanswered,
    }
}

/// The tabs of agent-browser's session `place`, through the daemon's own
/// `agent_browser_tab_list`, which starts its Chrome when none runs: asked by `tabs_now`, or
/// after a command that session just answered. `None` when they cannot be read
/// (`connections::agent_browser::tabs_listed`).
pub(super) async fn tabs_read(running: &Running, place: Option<&str>) -> Option<Vec<super::Seen>> {
    let mut arguments = json!({});
    if let Some(place) = place {
        arguments["session"] = json!(place);
    }
    let listed = own_call(running, "agent_browser_tab_list", arguments)
        .await
        .filter(|result| result["isError"] != true)?;
    let tabs = connections::agent_browser::tabs_listed(&listed)?;
    let aliases = connections::agent_browser::tab_aliases(&listed);
    Some(
        tabs.into_iter()
            .map(|(id, url, current)| super::Seen {
                alias: aliases
                    .iter()
                    .find(|(_, named)| *named == id)
                    .map(|(alias, _)| alias.clone()),
                id,
                url,
                current,
            })
            .collect(),
    )
}

/// The tabs of agent-browser's session `place` before an action of `agent`, whose socket did not
/// answer (`Tabs::Unanswered`) (#2606): what is known of them is kept, and the daemon goes first
/// to the agent's own tab, or to a new one, its own, when it has none or that one is gone. That
/// starts no Chrome the action would not, and once answered the tabs can be read. `None` when
/// they cannot, or when no look ever told them apart; an error when no tab could be opened.
pub(super) async fn tabs_reached(
    server: &Server,
    running: &Running,
    place: Option<&str>,
    agent: &str,
) -> Result<Option<Vec<super::Seen>>, String> {
    let session = place.unwrap_or(SERVER_SESSION);
    let own = {
        let owners = server.owners.lock().unwrap();
        if !owners.known.contains(session) {
            return Ok(None);
        }
        owners
            .last
            .get(agent)
            .filter(|(at, _)| at == session)
            .map(|(_, id)| id.clone())
    };
    let nothing = super::Before::default();
    if let Some(id) = own
        && routed(running, true, place, &nothing, Route::Select(id))
            .await
            .is_ok()
    {
        return Ok(tabs_read(running, place).await);
    }
    routed(running, true, place, &nothing, Route::New).await?;
    let tabs = tabs_read(running, place).await;
    if let Some(opened) = tabs.iter().flatten().find(|tab| tab.current) {
        let opened = super::Before {
            current: Some(opened.id.clone()),
            ..nothing
        };
        let mut owners = server.owners.lock().unwrap();
        owners.look_failed(session, agent, Some(&opened), false);
    }
    Ok(tabs)
}

/// Waits, before the tabs of an agent that ended are closed, for the sockets of the browser of
/// `server` to answer (#2606): ten seconds at most, never under its turn.
pub(super) async fn answering(server: &Server) {
    let Some(vault) = server.vault.lock().unwrap().clone() else {
        return;
    };
    for _ in 0..40 {
        let states = connections::agent_browser::session_states(vault.path()).await;
        if states.iter().all(|(_, state)| *state != Session::Unknown) {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }
}

/// The tabs of agent-browser's session `place` as a look sees them now, recorded
/// (`super::owned`): after the action of `acted`'s agent, the tabs it acted in are its own.
pub(super) async fn tabs_owned(
    daemon: &Daemon,
    name: &str,
    running: &Running,
    place: Option<&str>,
    acted: Option<(&Grant, Option<&super::Before>)>,
) {
    let session = place.unwrap_or(SERVER_SESSION);
    let looked = tabs_now(daemon, name, running, place).await;
    let Tabs::Listed(now) = looked else {
        // The look failed while its Chrome runs, or may run: what the agent acted in is kept for
        // it all the same. A Chrome that does not run has nothing it acted in.
        let ended = match (looked, vault_of(daemon, name)) {
            (Tabs::Unread, Ok(vault)) => matches!(
                connections::agent_browser::session_told(vault.path(), session).await,
                Session::Closed | Session::Gone
            ),
            (looked, _) => matches!(looked, Tabs::Ended),
        };
        if !ended && let Some((grant, before)) = acted {
            let server = server_of(daemon, name);
            let mut owners = server.owners.lock().unwrap();
            owners.of = Some((
                name.to_owned(),
                connections::adapters::FIRST_SESSION.to_owned(),
            ));
            owners.look_failed(session, &grant.agent, before, true);
        }
        return;
    };
    super::owned(
        daemon,
        (name, connections::adapters::FIRST_SESSION),
        (None, place.unwrap_or(SERVER_SESSION)),
        &now,
        acted,
    );
}

/// The tabs `mine` (each by agent-browser's session and its id) of an agent that ended, closed
/// by the daemon's own `agent_browser_tab_close`; a session of its own whose every tab is
/// the agent's is closed whole (`agent_browser_close`). What is left of the server's own
/// session: `Left::None` when every tab was the agent's, which the caller closes with the
/// server.
pub(super) async fn tabs_closed(
    daemon: &Daemon,
    name: &str,
    running: &Running,
    mine: &[(String, String)],
    others: bool,
) -> Option<super::Left> {
    use super::Left;
    // Its sessions of their own first, the server's own last: whether another still runs is
    // known once those closed whole here are.
    let places: std::collections::BTreeSet<&str> =
        mine.iter().map(|(place, _)| place.as_str()).collect();
    let mut places: Vec<&str> = places.into_iter().collect();
    places.sort_by_key(|place| *place == SERVER_SESSION);
    let mut closed_whole: Vec<&str> = Vec::new();
    let mut server = Some(Left::Some);
    let unclosed = |session: &str| {
        eprintln!(
            "flottille daemon: connection {name}: the tabs of session {session} could not be \
             closed: its server did not answer"
        );
    };
    for place in places {
        let ids: Vec<&String> = mine
            .iter()
            .filter(|(at, _)| at == place)
            .map(|(_, id)| id)
            .collect();
        let named = (place != SERVER_SESSION).then_some(place);
        let listed = match tabs_now(daemon, name, running, named).await {
            Tabs::Listed(listed) => listed,
            Tabs::Ended => continue,
            Tabs::Unread | Tabs::Unanswered => {
                match named {
                    None => server = Some(Left::Unknown),
                    Some(session) => unclosed(session),
                }
                continue;
            }
        };
        let listed: Vec<String> = listed.into_iter().map(|tab| tab.id).collect();
        let whole = listed.iter().all(|id| ids.contains(&id));
        // A session of agent-browser's own that may run, whoever acted in it (an agent whose look
        // failed, the user): anything but one seen closed or gone, nor one closed whole here. It
        // shares the server's network, which stays.
        let others = match (whole, named) {
            (true, None) => {
                others
                    || match vault_of(daemon, name) {
                        Ok(vault) => connections::agent_browser::session_states(vault.path())
                            .await
                            .iter()
                            .any(|(session, state)| {
                                session != SERVER_SESSION
                                    && !matches!(state, Session::Closed | Session::Gone)
                                    && !closed_whole.contains(&session.as_str())
                            }),
                        // Not known: as if one ran.
                        Err(_) => true,
                    }
            }
            _ => others,
        };
        let left = match (whole, named) {
            // Agents still have tabs in its sessions of their own, other Chromes of the same
            // server and network: the server's own Chrome closes alone, as its close does.
            (true, None) if others => {
                match own_call(running, super::super::agent_browser::CLOSE, json!({}))
                    .await
                    .and_then(|result| said_by(&result))
                {
                    Some(_) => {
                        let views = &daemon.extensions.connections.views;
                        if let Some(card) = views.removed(name, SERVER_SESSION) {
                            connections::views::changed(daemon, name, &card, false);
                        }
                        Left::Some
                    }
                    None => Left::Unknown,
                }
            }
            (true, None) => Left::None,
            (true, Some(session)) => {
                match own_call(
                    running,
                    super::super::agent_browser::CLOSE,
                    json!({"session": session}),
                )
                .await
                .and_then(|result| said_by(&result))
                {
                    Some(_) => {
                        closed_whole.push(session);
                        Left::None
                    }
                    None => Left::Unknown,
                }
            }
            (false, _) => {
                let mut left = Left::Some;
                for id in ids.into_iter().filter(|id| listed.contains(id)) {
                    let mut arguments = json!({"tab": id});
                    if let Some(session) = named {
                        arguments["session"] = json!(session);
                    }
                    let closed = own_call(running, "agent_browser_tab_close", arguments)
                        .await
                        .and_then(|result| said_by(&result));
                    if closed.is_none() {
                        left = Left::Unknown;
                    }
                }
                left
            }
        };
        match named {
            None => server = Some(left),
            Some(session) if left == Left::Unknown => unclosed(session),
            Some(_) => {}
        }
    }
    server
}

/// The file a switch saved this visit's state to, removed when it is dropped, whatever was said
/// of it: it holds the session's cookies, a credential, so it never outlives the switch.
pub(super) struct Saved {
    file: Option<std::path::PathBuf>,
    /// The address the browser was on.
    url: Option<String>,
}

impl Drop for Saved {
    fn drop(&mut self) {
        if let Some(file) = &self.file {
            let _ = std::fs::remove_file(file);
        }
    }
}

/// The prefix of the files `Saved` writes in a vault folder.
pub(crate) const STATE_FILE: &str = "state-";

/// This visit's session cookies and storage saved by the server that runs (`state_save`, the
/// daemon's alone: the agent's is locked), to a file of the connection's vault folder, out of
/// every run's reach (0700), before the browser is started again in the other mode; and the
/// address it was on. The file is known before it is asked for, so that it goes whatever the
/// server answered.
pub(super) async fn saved_state(daemon: &Daemon, name: &str, running: &Running) -> Saved {
    let url = own_call(running, "agent_browser_get_url", json!({}))
        .await
        .as_ref()
        .and_then(said_by);
    let file = match (vault_of(daemon, name), connections::oauth::random(16)) {
        (Ok(vault), Ok(random)) => vault.path().join(format!("{STATE_FILE}{random}.json")),
        _ => return Saved { file: None, url },
    };
    let saved = Saved {
        file: Some(file.clone()),
        url,
    };
    let path = file.to_string_lossy().into_owned();
    own_call(running, "agent_browser_state_save", json!({"path": path})).await;
    saved
}

/// `saved` loaded into the browser started again (`state_load`), and its file removed at once:
/// whether this visit's state came across.
pub(super) async fn loaded_state(running: &Running, saved: Saved) -> bool {
    let Some(file) = saved.file.as_ref().filter(|file| file.exists()) else {
        return false;
    };
    let path = file.to_string_lossy().into_owned();
    own_call(running, "agent_browser_state_load", json!({"path": path}))
        .await
        .is_some_and(|said| said["isError"] != true)
}

/// Every file a switch saved a visit's state to in the vault folder `vault`, removed: one a
/// daemon that died between the save and the load left (at the start), or a browser that closed
/// with one (at its close).
pub(crate) fn states_swept(vault: &std::path::Path) {
    let Ok(listed) = std::fs::read_dir(vault) else {
        return;
    };
    for entry in listed.flatten() {
        let named = entry.file_name().to_string_lossy().into_owned();
        // Files alone, never through a link.
        if named.starts_with(STATE_FILE)
            && named.ends_with(".json")
            && entry.file_type().is_ok_and(|kind| kind.is_file())
        {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// The sessions of the browser of the connection `name` are watched while the window has a card
/// of it: a session that no longer answers on its socket (agent-browser's own listing) ended, and
/// its card goes. Only sockets are looked at, never the server: a call of agent-browser's to a
/// browser that closed would start one again. The watch is the connection's, not its server's:
/// it goes on while the browser outlives a server stopped for idling.
pub(super) fn watching(daemon: &Arc<Daemon>, name: &str, server: &Arc<Server>) {
    if daemon.extensions.connections.views.of(name).is_empty() {
        return;
    }
    let mut watching = server.watching.lock().unwrap();
    if watching.as_ref().is_some_and(|task| !task.is_finished()) {
        return;
    }
    let (weak, name, server) = (Arc::downgrade(daemon), name.to_owned(), server.clone());
    let task = tokio::spawn(async move { watch(weak, name, server).await });
    *watching = Some(task.abort_handle());
}

/// `watching`'s loop: every [`watch_every`], what the sockets say of their sessions (never a
/// command of agent-browser's). A session ends once nobody listens on its socket on two looks in
/// a row; the server's own also once its daemon, seen running Chrome, answers with none (the
/// user closed the window, which leaves agent-browser's daemon), two looks in a row too. A
/// socket that cannot be told (any other error) ends nothing, and one look alone never does.
async fn watch(daemon: Weak<Daemon>, name: String, server: Arc<Server>) {
    // How many looks in a row say a browser ended.
    const ENDED_AFTER: u32 = 2;
    // The server's own session was seen running its browser since its card was made: a browser
    // whose socket is not seen (another tool, a socket that cannot be told) is never said ended.
    let mut seen = false;
    let mut server_misses = 0;
    let mut misses: HashMap<String, u32> = HashMap::new();
    loop {
        tokio::time::sleep(watch_every()).await;
        let Some(daemon) = daemon.upgrade() else {
            return;
        };
        let views = &daemon.extensions.connections.views;
        if views.of(&name).is_empty() {
            return;
        }
        // A call, a switch or a look holds the turn: the browser may be starting again.
        let Ok(mut turn) = server.turn.try_lock() else {
            continue;
        };
        let Some(vault) = server.vault.lock().unwrap().clone() else {
            continue;
        };
        let states = connections::agent_browser::session_states(vault.path()).await;
        let state_of = |session: &str| {
            states
                .iter()
                .find(|(named, _)| named == session)
                .map(|(_, state)| *state)
        };
        let mut kept = Vec::new();
        for card in views.of(&name) {
            if card.session == SERVER_SESSION {
                continue;
            }
            match state_of(&card.session) {
                None | Some(Session::Gone) => {
                    let missed = misses.entry(card.session.clone()).or_default();
                    *missed += 1;
                    if *missed < ENDED_AFTER {
                        kept.push(card.session);
                    }
                }
                Some(_) => {
                    misses.remove(&card.session);
                    kept.push(card.session);
                }
            }
        }
        for card in views.keep_sessions(&name, &kept) {
            misses.remove(&card.session);
            // Its Chrome ended: the next one gives its tab ids again (#1846).
            server.owners.lock().unwrap().forget(&card.session);
            connections::views::changed(&daemon, &name, &card, false);
        }
        match (views.card(&name, SERVER_SESSION), state_of(SERVER_SESSION)) {
            (None, _) => (seen, server_misses) = (false, 0),
            (Some(_), Some(Session::Open)) => (seen, server_misses) = (true, 0),
            (Some(card), None | Some(Session::Gone | Session::Closed)) if seen => {
                server_misses += 1;
                if server_misses >= ENDED_AFTER {
                    (seen, server_misses) = (false, 0);
                    // Its Chrome ended: the next one gives its tab ids again (#1846).
                    server.owners.lock().unwrap().forget(SERVER_SESSION);
                    ended(&daemon, &name, SERVER_SESSION, &server, &mut turn, card).await;
                }
            }
            (Some(_), _) => server_misses = 0,
        }
    }
}

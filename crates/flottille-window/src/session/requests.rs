//! The cards of what waits for the user, and the rows that lead to them.

use crate::state::Status;
use std::collections::HashSet;

use gpui_kit::{App, AppContext as _, Context, Entity, Window};

use super::SessionPage;
use super::launched::session_of;
use super::row::{ApprovalCard, RemoteMark, SubAgent};
use super::status_line::runs_on;
use super::waiting::{Origin, RequestKey};
use super::words::name_of;
use crate::conversation::{Block, VaultAsk};
use crate::session_link::Request;
use crate::waiting::HeldAsk;
use flottille_protocol::deeds::{Who, asks, says};
use flottille_protocol::words::{forwarded, judged, sentences, source as source_line};

/// Who asks on a card, when it is not the agent whose page it is on: never said by a name alone,
/// which could pass for Flottille's.
#[derive(Clone, Debug, PartialEq)]
pub struct Asker {
    /// Its name as the phrases have it, which opens it; empty when they say none.
    pub name: String,
    /// `The session “Export” says`, over its reason, and `… asks` when it gave none.
    pub says: String,
    pub asks: String,
    agent: String,
    origin: Origin,
}

impl Asker {
    fn new(who: Who, title: &str, agent: &str, origin: &Origin) -> Asker {
        let (says, title) = (says(who), title.trim());
        Asker {
            name: match says.contains(&format!("“{title}”")) {
                true => title.to_owned(),
                false => String::new(),
            },
            asks: asks(who),
            says,
            agent: agent.to_owned(),
            origin: origin.clone(),
        }
    }
}

impl SessionPage {
    /// The questions of the agent shown the user may answer: the root's to the user, or those an
    /// agent the session launched asked its launcher.
    pub(super) fn shown_questions(&self) -> Option<&[crate::model::OpenQuestion]> {
        if let Some(aside) = &self.aside {
            return aside
                .agent
                .as_ref()
                .map(|agent| agent.launcher_questions.as_slice());
        }
        let shown = self.tree.iter().find(|a| a.id == self.shown)?;
        Some(match shown.parent.is_none() {
            true => &shown.questions,
            false => &shown.launcher_questions,
        })
    }

    /// Brings the rows that show the tree or the requests up to what the page knows: the
    /// sub-agents list, the requests' cards and their records. Only those rows are looked at.
    pub(super) fn refresh_conversation(&self, cx: &mut Context<Self>) {
        self.sync_waiting(cx);
        if !self.read {
            return;
        }
        let conversation = self.conversation.clone();
        let has_children = self.has_children();
        let mut numbers = self.placed_here();
        numbers.sort();
        conversation.update(cx, |view, cx| {
            if has_children {
                let changes = view.model.add_sub_agents();
                view.changed(&changes, self, cx);
            }
            for number in numbers {
                if !view.model.has_approval(number) {
                    let changes = view.model.add_approval(number);
                    view.changed(&changes, self, cx);
                }
            }
            for at in view.specials.clone() {
                let row = view.rows[at].clone();
                view.touched += 1;
                if let Block::Question { seq, .. } = *row.read(cx).block {
                    let asking = self.asking(seq);
                    if row.read(cx).asking != asking {
                        row.update(cx, |row, cx| row.set_asking(asking, cx));
                        view.card_changed(at, cx);
                        self.ask_dock.update(cx, |dock, cx| dock.ask_again(cx));
                    }
                    continue;
                }
                if let Block::Asked { moved, .. } = *row.read(cx).block {
                    // The last question still waiting for the pilot is the one in sight.
                    let last = view
                        .model
                        .blocks()
                        .iter()
                        .rposition(|block| matches!(block, Block::Asked { .. }));
                    let asking = !moved && last == Some(at) && self.waits_on_pilot();
                    if row.read(cx).asking != asking {
                        row.update(cx, |row, cx| row.set_asking(asking, cx));
                        view.card_changed(at, cx);
                    }
                    continue;
                }
                let kind = match *row.read(cx).block {
                    Block::Approval { number } => Some(number),
                    _ => None,
                };
                match kind {
                    None => {
                        let lines = self.sub_agents(cx);
                        if row.read(cx).sub_agents != lines {
                            row.update(cx, |row, cx| {
                                row.sub_agents = lines;
                                cx.notify();
                            });
                        }
                    }
                    Some(number) => {
                        let card = self.card(&self.shown_key(number));
                        if row.read(cx).card != card {
                            row.update(cx, |row, cx| {
                                row.card = card;
                                cx.notify();
                            });
                            view.card_changed(at, cx);
                        }
                    }
                }
            }
        });
    }

    /// Brings the stack above the field up to the requests that wait for the user.
    fn sync_waiting(&self, cx: &mut Context<Self>) {
        // The tree's own, then those of each launch of another machine, as asked on each machine.
        let mut keys: Vec<(u64, RequestKey)> = self
            .requests
            .values()
            .map(|r| (r.created_at, RequestKey::page(r.number)))
            .collect();
        let mut seen = HashSet::new();
        for watch in self.watches.values() {
            for r in watch.requests.values() {
                let key = RequestKey {
                    origin: Origin::Machine(watch.machine.clone()),
                    number: r.number,
                };
                if seen.insert(key.clone()) {
                    keys.push((r.created_at, key));
                }
            }
        }
        keys.sort_by(|a, b| (a.0, &a.1.to_string()).cmp(&(b.0, &b.1.to_string())));
        let cards: Vec<ApprovalCard> = keys
            .into_iter()
            .filter_map(|(_, key)| self.card(&key))
            .filter(|card| card.decision.is_none())
            .collect();
        // The tree's own requests for a vault entry, then those of each launch of another machine.
        let held = |key: RequestKey, ask: &VaultAsk| HeldAsk {
            source: self.said_name(&ask.agent),
            asker: self.who_asks(&ask.agent, &key.origin),
            ask: ask.clone(),
            key,
        };
        let mut asks: Vec<HeldAsk> = self
            .vault_asks
            .iter()
            .map(|ask| held(RequestKey::page(ask.seq), ask))
            .collect();
        let mut seen = HashSet::new();
        for watch in self.watches.values() {
            for ask in &watch.vault_asks {
                let key = RequestKey {
                    origin: Origin::Machine(watch.machine.clone()),
                    number: ask.seq,
                };
                if seen.insert(key.clone()) {
                    asks.push(held(key, ask));
                }
            }
        }
        let waiting = self.waiting.clone();
        waiting.update(cx, |waiting, cx| {
            waiting.set(cards, cx);
            waiting.set_asks(asks, cx);
        });
        self.sight_waiting(cx);
    }

    /// Who an agent that asks is, when it is not the one whose page this is: a session it leads, or
    /// an agent within a session, never said by an id.
    fn who_asks(&self, agent: &str, origin: &Origin) -> Option<Asker> {
        if *origin == Origin::Page && agent == self.opened.id {
            return None;
        }
        let watch = self.watch_with(agent, origin);
        let (tree, root) = match watch {
            Some(watch) => (&watch.tree, watch.agent.as_str()),
            None => (&self.tree, self.opened.id.as_str()),
        };
        let launched = watch.filter(|watch| watch.agent == agent);
        let known = launched.is_some() || tree.iter().any(|a| a.id == agent);
        let title = match known {
            true => self.said_name(agent),
            false => String::new(),
        };
        let session = session_of(tree, root, agent);
        let is_session = match launched {
            Some(watch) => !watch.child,
            None => session == agent,
        };
        let who = match is_session || !known {
            true => Who::Session(&title),
            false => {
                // The page's own agents, those of a launch to help it among them, are for it.
                let own = session == root && watch.is_none_or(|watch| watch.child);
                let of = match own {
                    true => self.bot_name().unwrap_or(&self.opened.title).to_owned(),
                    false => self.said_name(session),
                };
                return Some(Asker::new(Who::Helper(&title, &of), &title, agent, origin));
            }
        };
        Some(Asker::new(who, &title, agent, origin))
    }

    /// The launch of another machine whose tree there holds `agent`.
    fn watch_with(&self, agent: &str, origin: &Origin) -> Option<&super::runs::Watch> {
        let Origin::Machine(machine) = origin else {
            return None;
        };
        self.watches_of(machine)
            .find(|w| w.agent == agent || w.tree.iter().any(|a| a.id == agent))
    }

    /// The name on a card was clicked: the conversation of who asks is shown, as its row in the
    /// rail shows it: a session of a bot's over the bot's page, any other in the page. An agent
    /// within a launch of another machine is shown by that launch.
    pub(crate) fn open_asker(
        &mut self,
        asker: &Asker,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((session, machine)) = self.led_by_the_bot(asker) {
            let (shell, agent) = (self.shell.clone(), asker.agent.clone());
            window.defer(cx, move |window, cx| {
                shell
                    .update(cx, |shell, cx| {
                        shell.open_led(&session, machine.as_deref(), &agent, window, cx)
                    })
                    .ok();
            });
            return;
        }
        if asker.origin == Origin::Page {
            return self.select(&asker.agent, cx);
        }
        let Some(launch) = self
            .watch_with(&asker.agent, &asker.origin)
            .map(|watch| watch.agent.clone())
        else {
            return;
        };
        let remote = self.remote(cx);
        let Some(remote) = remote.iter().find(|remote| remote.agent == launch) else {
            return;
        };
        let (machine, launch) = super::rail::agents::remote_launch(remote);
        let (shell, page) = (self.shell.clone(), cx.entity());
        // The shell shows it on this page, which is being updated.
        cx.defer(move |cx| {
            shell
                .update(cx, |shell, cx| {
                    shell.show_launch(&page, machine, launch, cx)
                })
                .ok();
        });
    }

    /// The session `asker` is, or is an agent of, and its machine, when this is the page of the bot
    /// that leads it.
    fn led_by_the_bot(&self, asker: &Asker) -> Option<(String, Option<String>)> {
        self.bot.as_ref()?;
        match &asker.origin {
            Origin::Page => {
                let root = self.opened.id.as_str();
                let session = session_of(&self.tree, root, &asker.agent);
                (session != root).then(|| (session.to_owned(), self.machine.clone()))
            }
            Origin::Machine(machine) => {
                let watch = self.watch_with(&asker.agent, &asker.origin)?;
                (!watch.child).then(|| (watch.agent.clone(), machine.clone()))
            }
        }
    }

    /// The sessions and the children this tree started on other machines, those of an agent of
    /// the tree: the rail lists them beside its agents.
    pub(super) fn remote(&self, cx: &App) -> Vec<crate::model::RemoteAgent> {
        let launched = cx
            .try_global::<crate::model::RemoteAgents>()
            .map(|launched| launched.0.clone())
            .unwrap_or_default();
        launched
            .into_iter()
            .filter(|remote| {
                remote.from.as_deref() == self.machine.as_deref()
                    && self.tree.iter().any(|agent| agent.id == remote.caller)
            })
            .collect()
    }

    /// The state of a remote agent's row, made when it first comes and moved as it changes.
    fn remote_status(&self, remote: &crate::model::RemoteAgent, cx: &mut App) -> Entity<Status> {
        let status = self
            .remote_statuses
            .borrow_mut()
            .entry(remote.key.clone())
            .or_insert_with(|| cx.new(|_| Status::new(remote.mark)))
            .clone();
        status.update(cx, |status, cx| status.set(remote.mark, cx));
        status
    }

    /// The children of the shown agent, as its sub-agents list shows them: its own, then those
    /// it started on other machines.
    pub(super) fn sub_agents(&self, cx: &mut App) -> Vec<SubAgent> {
        let remote: Vec<SubAgent> = self
            .remote(cx)
            .into_iter()
            .filter(|remote| remote.kind == "child" && remote.caller == self.shown)
            .map(|remote| SubAgent {
                id: remote.key.clone(),
                name: remote.title.clone(),
                provider: String::new(),
                model: None,
                runs_on: format!("on {}", remote.machine),
                doing: remote.state.clone(),
                status: self.remote_status(&remote, cx),
                asks: false,
                session: false,
                machine: Some(RemoteMark {
                    machine: remote.machine.clone(),
                    agent: remote.agent.clone(),
                    icon: remote.icon.clone(),
                    colour: remote.colour.clone(),
                }),
            })
            .collect();
        self.tree
            .iter()
            .filter(|a| a.parent.as_deref() == Some(&self.shown))
            .filter_map(|agent| {
                Some(SubAgent {
                    id: agent.id.clone(),
                    name: name_of(agent),
                    provider: agent.provider.clone(),
                    model: agent.model.clone(),
                    runs_on: runs_on(&self.providers, &agent.provider, agent.model.as_deref()),
                    doing: agent.doing.clone(),
                    status: self.statuses.get(&agent.id)?.clone(),
                    asks: self.requests.values().any(|r| {
                        r.agent == agent.id
                            && self.decision_of(&RequestKey::page(r.number)).is_none()
                    }),
                    session: agent.lasting,
                    machine: None,
                })
            })
            .chain(remote)
            .collect()
    }

    /// The requests whose lines the conversation shown holds: those of its session's agents,
    /// for the root and for a session launched to last, on any machine; a child's are its root's.
    pub(super) fn placed_here(&self) -> Vec<u64> {
        let (tree, root, requests) = match &self.aside {
            Some(aside) => match self.watches.get(&aside.launch.key) {
                Some(watch) => (&watch.tree, watch.agent.as_str(), &watch.requests),
                None => return Vec::new(),
            },
            None => (&self.tree, self.opened.id.as_str(), &self.requests),
        };
        let shown = match &self.aside {
            Some(aside) => aside.launch.agent.as_str(),
            None => self.shown.as_str(),
        };
        if shown != root && session_of(tree, root, shown) != shown {
            return Vec::new();
        }
        requests
            .values()
            .filter(|r| session_of(tree, root, &r.agent) == shown)
            .map(|r| r.number)
            .collect()
    }

    /// The actions an answer to the request `key` goes by, and the session the answer names: its
    /// machine's, the page's own for one of the page's machine.
    pub(super) fn answering(&self, key: &RequestKey) -> Option<(crate::actions::Actions, String)> {
        match &key.origin {
            Origin::Page => Some((self.asks.clone(), self.opened.id.clone())),
            Origin::Machine(machine) => self
                .watches_of(machine)
                .find(|w| w.requests.contains_key(&key.number))
                .map(|w| (w.asks.clone(), w.agent.clone())),
        }
    }

    /// The card of the request `number` of the conversation shown.
    pub fn shown_card(&self, number: u64) -> Option<ApprovalCard> {
        self.card(&self.shown_key(number))
    }

    pub(super) fn card(&self, key: &RequestKey) -> Option<ApprovalCard> {
        let number = key.number;
        let request = self.request(key);
        let decision = self.decision_of(key).map(str::to_owned);
        if request.is_none() && decision.is_none() {
            return None;
        }
        let who = request.and_then(|r| self.who_asks(&r.agent, &key.origin));
        Some(ApprovalCard {
            key: key.clone(),
            number,
            at: request.map_or(0, |r| r.created_at),
            tool: request.map(|r| r.tool.clone()).unwrap_or_default(),
            base: request.is_some_and(|r| r.base),
            judgement: request
                .and_then(|r| r.judgement.as_ref())
                .map(|(by, verdict, reason)| judged(by, verdict, reason)),
            kind: request.map_or_else(|| "call".to_owned(), |r| r.kind.clone()),
            says: request.map(|r| r.says.clone()).unwrap_or_default(),
            asked: request.map(Request::asked),
            stated: request.and_then(|r| r.stated.clone()),
            said: request.and_then(|r| {
                let reason = flottille_protocol::deeds::reason(&r.call)?;
                let says = match &who {
                    Some(who) => who.says.clone(),
                    None => says(self.bot_name().map_or(Who::Agent, Who::Bot)),
                };
                Some((says, reason.to_owned()))
            }),
            who,
            call: request.map(Request::call_line),
            why: request.map(|r| {
                let forwards: Vec<String> = r
                    .forwards
                    .iter()
                    .map(|(by, said)| forwarded(&self.said_name(by), said))
                    .collect();
                sentences(
                    r.reasons
                        .iter()
                        .map(String::as_str)
                        .chain(forwards.iter().map(String::as_str)),
                )
            }),
            source: request.map(|r| {
                let forwarders: Vec<String> = r
                    .forwards
                    .iter()
                    .map(|(by, _)| self.said_name(by))
                    .collect();
                source_line(
                    number,
                    &self.said_name(&r.agent),
                    forwarders.iter().map(String::as_str),
                )
            }),
            asker: request.map(|r| self.said_name(&r.agent)),
            routine: request.and_then(|r| r.routine.clone()),
            needs: request.and_then(|r| r.needs.clone()),
            shares_about: request.and_then(|r| r.shares_about.clone()),
            missing: request.and_then(|r| {
                let hidden = match r.tool == "workspace" {
                    true => {
                        let lines = flottille_protocol::words::losses(&r.says);
                        let groups = flottille_protocol::words::loss_groups(lines);
                        flottille_protocol::words::first_losses(&groups).1
                    }
                    false => 0,
                };
                flottille_protocol::words::show_more(&r.cut, hidden)
            }),
            cut: request.is_some_and(|r| !r.cut.is_null()),
            words: request.and_then(|r| r.words.clone()),
            shared: self.shared.get(key).copied(),
            decision,
        })
    }
}

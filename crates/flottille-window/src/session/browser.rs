//! The browsers of a session: the one shown, asked again, reached on its machine.

use gpui_kit::Context;

use super::SessionPage;
use super::runs::Watch;
use super::words::name_of;
use crate::actions::Command;
use crate::browsers::BrowserCard;
use crate::link::Connect;

impl SessionPage {
    /// The user shows a browser of the session's agents, or hides it: the daemon of its machine
    /// starts it again in that mode, and the card follows its event.
    pub fn show_browser(&mut self, card: &BrowserCard, shown: bool, cx: &mut Context<Self>) {
        let list = self.browsers(cx);
        list.update(cx, |list, cx| list.failed(None, cx));
        let command = Command::ShowBrowser {
            session: self.opened.id.clone(),
            name: card.name.clone(),
            browser: card.session.clone(),
            shown,
            tab: card.own_tab(),
        };
        self.perform_for(card, command, cx);
    }

    /// The daemon of its machine looks at a browser again: its view is open while it is shown, and
    /// it is no live one (agent-browser's).
    pub fn refresh_browser(&mut self, card: &BrowserCard, cx: &mut Context<Self>) {
        let command = Command::RefreshBrowser {
            name: card.name.clone(),
            browser: card.session.clone(),
        };
        self.perform_for(card, command, cx);
    }

    /// The way to the daemon of the machine of the browser of `card`, which its live view reads
    /// through (the page's own, or that of the launch of the tree it is read from), and where it
    /// tells the page what it heard.
    pub fn browser_reach(&self, card: &BrowserCard) -> (Connect, crate::live_view::Tell) {
        let connect = match card.via.as_ref().and_then(|key| self.watches.get(key)) {
            Some(watch) => watch.connect.clone(),
            None => self.follow.connect.clone(),
        };
        let tell = crate::live_view::Tell {
            updates: self.follow.updates.clone(),
            token: self.live_token,
        };
        (connect, tell)
    }

    /// `command` asked of the machine of the browser of `card`: the page's own, or that of the
    /// launch of the tree it is read from.
    fn perform_for(&self, card: &BrowserCard, command: Command, cx: &mut Context<Self>) {
        match card.via.as_ref().and_then(|key| self.watches.get(key)) {
            Some(watch) => watch.asks.send(command),
            None => self.perform(command, cx),
        }
    }

    /// What the daemon answered to Show or Hide: the section says why when it refused.
    pub fn browser_answered(&mut self, refused: Option<String>, cx: &mut Context<Self>) {
        let list = self.browsers(cx);
        list.update(cx, |list, cx| list.answered(refused, cx));
    }

    /// The rail's Browser section: the browsers of the page's own machine, and those the children
    /// of its tree on other machines drive there, each marked with where it is asked (`via`).
    pub(super) fn sync_browsers(&mut self, cx: &mut Context<Self>) {
        // A tab no agent of the root's own acted in is a child's, under its name (#1937).
        let root = self.opened.id.clone();
        let tree = self.tree.clone();
        let child_of = |agents: &[String]| -> Option<String> {
            if agents.is_empty() || agents.contains(&root) {
                return None;
            }
            let named = agents
                .iter()
                .find_map(|id| tree.iter().find(|agent| &agent.id == id));
            Some(match named {
                Some(agent) => name_of(agent),
                None => format!("agent {}", agents[0]),
            })
        };
        let mut cards: Vec<_> = self
            .own_browsers
            .iter()
            .cloned()
            .map(|mut card| {
                card.machine = self.machine.clone();
                card.grouped(child_of);
                card
            })
            .collect();
        let mut watched: Vec<(&String, &Watch)> =
            self.watches.iter().filter(|(_, w)| w.child).collect();
        watched.sort_by_key(|(key, _)| key.as_str());
        for (key, watch) in watched {
            // The child launched there, whose tree drives them: its heading.
            let title = match watch.title.trim() {
                "" => format!("agent {}", watch.agent),
                title => title.to_owned(),
            };
            cards.extend(watch.browsers.iter().cloned().map(|mut card| {
                card.via = Some(key.clone());
                card.machine = watch.machine.clone();
                card.grouped(|_| Some(title.clone()));
                card
            }));
        }
        let list = self.browsers(cx);
        list.update(cx, |list, cx| list.set(cards, cx));
    }
}

//! Who works on each of the user's machines, for Settings, Machines: the bots and the sessions at
//! work or waiting for the user there, each with its project. It is read of what the list already
//! shows; a machine that is off keeps what it last said (`remote.sessions`).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::machines::Machines;
use crate::model::{Bot, Snapshot};
use crate::state::AgentState;

/// One at work on a machine: a bot, by its id, or a session of the user's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Working {
    pub bot: Option<String>,
    /// None for a bot that works in its own conversation.
    pub project: Option<String>,
    /// It waits for the user.
    pub waits: bool,
}

/// Who works on each machine, by its name; a machine where nobody does is not there.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fleet {
    pub machines: Vec<(String, Vec<Working>)>,
    /// The bots at work, as they are drawn.
    pub bots: Vec<Bot>,
    /// Those of which a request waits for the user, by their id.
    pub asking: HashSet<String>,
}

/// The fleet as the window last said it, with the pictures of its bots that have one. A model of its
/// own: the page of the machines alone is drawn again as it changes.
#[derive(Default)]
pub struct FleetNow {
    pub fleet: Fleet,
    pub pictures: HashMap<String, Arc<gpui_kit::Image>>,
}

impl Fleet {
    pub fn of(snapshot: &Snapshot, machines: &Machines, asking: &HashSet<String>) -> Self {
        let mut fleet = Self::default();
        let this = (machines.this.as_deref())
            .or(snapshot.this_machine.as_deref())
            .unwrap_or_default();
        let is_off =
            |name: &str| name != this && machines.machine(name).is_some_and(|m| !m.online());
        // The name of its row: a project two machines have by one name is told apart in its key.
        let named = |key: &str| {
            let row = snapshot.projects.iter().find(|p| p.name == key);
            row.map_or(key, |project| project.title()).to_owned()
        };
        // Another machine's list names who leads each session, a bot among them.
        for (name, listed) in &machines.lists.machines {
            for session in listed {
                let Some(waits) = at_work(crate::model::listed_mark(&session.state)) else {
                    continue;
                };
                let elsewhere = session.pilot_elsewhere.as_ref().map(|(_, id)| id.as_str());
                let by = [
                    session.line["bot"].as_str(),
                    session.pilot.as_deref(),
                    elsewhere,
                ];
                let bot = by
                    .into_iter()
                    .flatten()
                    .find(|id| snapshot.bot(id).is_some());
                fleet.add(
                    name,
                    Working {
                        bot: bot.map(str::to_owned),
                        project: Some(session.project.clone()),
                        waits,
                    },
                );
            }
        }
        // This one's, and what it launched on the others that their lists do not hold.
        for session in snapshot.sessions.iter().chain(&snapshot.elsewhere) {
            let name = snapshot.machine_of(session);
            let helps = session.child && session.elsewhere.is_none();
            let listed = session.elsewhere.as_ref().is_some_and(|there| {
                let mut lists = machines.lists.machines.iter();
                let list = lists.find(|(machine, _)| *machine == there.machine);
                list.is_some_and(|(_, listed)| listed.iter().any(|s| s.id == there.agent))
            });
            if session.ended || helps || listed || is_off(name) {
                continue;
            }
            let Some(waits) = at_work(session.mark) else {
                continue;
            };
            let name = if name.is_empty() { this } else { name };
            fleet.add(
                name,
                Working {
                    bot: session.bot.clone(),
                    project: Some(named(&session.project)),
                    waits,
                },
            );
        }
        // A bot in its own conversation, which no list of sessions says.
        for bot in &snapshot.bots {
            let name = bot.machine.as_deref().unwrap_or(this);
            let waits = asking.contains(&bot.id);
            let its = |w: &&Working| w.bot.as_ref() == Some(&bot.id) && (!waits || w.waits);
            let said = fleet.on(name).iter().any(|w| its(&w));
            if !is_off(name) && !said && (waits || bot.state == "working") {
                fleet.add(
                    name,
                    Working {
                        bot: Some(bot.id.clone()),
                        project: None,
                        waits,
                    },
                );
            }
        }
        // In the order of the bots, whoever spoke last: a pile does not shuffle.
        let place = |working: &Working| {
            let mut bots = snapshot.bots.iter();
            let bot = working.bot.as_deref();
            bots.position(|known| Some(known.id.as_str()) == bot)
                .unwrap_or(usize::MAX)
        };
        for (_, working) in &mut fleet.machines {
            working.sort_by(|a, b| (place(a), &a.project).cmp(&(place(b), &b.project)));
        }
        let works = |id: &String| {
            let mut all = fleet.machines.iter().flat_map(|(_, working)| working);
            all.any(|w| w.bot.as_ref() == Some(id))
        };
        let bots = snapshot.bots.iter().filter(|bot| works(&bot.id)).cloned();
        let bots: Vec<Bot> = bots.collect();
        fleet.asking = (bots.iter().map(|bot| bot.id.clone()))
            .filter(|id| asking.contains(id))
            .collect();
        fleet.bots = bots;
        fleet
    }

    fn add(&mut self, machine: &str, working: Working) {
        match self.machines.iter_mut().find(|(name, _)| name == machine) {
            Some((_, all)) => all.push(working),
            None => self.machines.push((machine.to_owned(), vec![working])),
        }
    }

    pub fn on(&self, machine: &str) -> &[Working] {
        let found = self.machines.iter().find(|(name, _)| name == machine);
        found.map_or(&[][..], |(_, working)| working.as_slice())
    }

    pub fn bot(&self, id: &str) -> Option<&Bot> {
        self.bots.iter().find(|bot| bot.id == id)
    }
}

/// Whether a session of that mark waits for the user, `None` when it is not at work.
fn at_work(mark: Option<AgentState>) -> Option<bool> {
    match mark? {
        AgentState::NeedsYou => Some(true),
        AgentState::Running => Some(false),
        _ => None,
    }
}

/// What a machine is doing, as its row says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Doing {
    /// Nothing tells: a phone, which runs nothing.
    Unknown,
    Off,
    /// On, but the two do not talk: one of them has to be updated.
    Apart,
    On,
    Works(usize),
    Waits(usize),
}

impl Doing {
    /// What the machine `name` does; `state` is what is said of its link, `None` for this machine.
    pub fn of(state: Option<&str>, working: &[Working]) -> Self {
        match state {
            Some("offline") => return Self::Off,
            Some("online") | None => {}
            Some(_) => return Self::Apart,
        }
        let waits = working.iter().filter(|w| w.waits).count();
        match (waits, working.len()) {
            (0, 0) => Self::On,
            (0, works) => Self::Works(works),
            (waits, _) => Self::Waits(waits),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machines::{Listed, Machine};
    use serde_json::json;

    fn listed(id: &str, project: &str, state: &str, bot: Option<&str>) -> Listed {
        Listed {
            id: id.into(),
            title: id.into(),
            project: project.into(),
            state: state.into(),
            exchanged_at: 0,
            created_at: 0,
            pilot: None,
            pilot_elsewhere: None,
            line: json!({"bot": bot}),
            subscriptions: json!(null),
            sub_agents: json!(null),
            routine: false,
        }
    }

    fn machines(state: &str) -> Machines {
        let mut read = Machines {
            this: Some("pc".into()),
            machines: vec![Machine {
                name: "server".into(),
                fingerprint: "ab".into(),
                state: state.into(),
                since: None,
                reason: None,
                role: Some("runner".into()),
                linked: state == "online",
                projects: None,
                version: None,
                behind: None,
            }],
            ..Machines::default()
        };
        read.lists.machines = vec![(
            "server".into(),
            vec![
                listed("a1", "school", "running", None),
                listed("a2", "garden", "needs you", None),
                listed("a3", "atlas", "idle", None),
            ],
        )];
        read
    }

    fn fleet(read: &Machines) -> Fleet {
        let snapshot = Snapshot {
            this_machine: Some("pc".into()),
            ..Snapshot::default()
        };
        Fleet::of(&snapshot.with_lists(read, None), read, &HashSet::default())
    }

    fn projects(working: &[Working]) -> Vec<(&str, bool)> {
        working
            .iter()
            .map(|w| (w.project.as_deref().unwrap_or_default(), w.waits))
            .collect()
    }

    #[test]
    fn a_machine_that_is_off_keeps_who_last_worked_there() {
        let read = machines("offline");
        let fleet = fleet(&read);
        let there = fleet.on("server");
        assert_eq!(projects(there), [("garden", true), ("school", false)]);
        assert_eq!(Doing::of(Some("offline"), there), Doing::Off);
    }

    #[test]
    fn one_at_rest_is_not_at_work() {
        let read = machines("online");
        let fleet = fleet(&read);
        assert_eq!(fleet.on("server").len(), 2);
        assert_eq!(fleet.on("pc"), []);
    }

    #[test]
    fn what_waits_for_the_user_is_said_before_what_works() {
        let one = |waits| Working {
            bot: None,
            project: None,
            waits,
        };
        assert_eq!(Doing::of(None, &[]), Doing::On);
        assert_eq!(
            Doing::of(Some("online"), &[one(false), one(false)]),
            Doing::Works(2)
        );
        assert_eq!(
            Doing::of(Some("online"), &[one(false), one(true)]),
            Doing::Waits(1)
        );
        assert_eq!(Doing::of(Some("needs an update"), &[]), Doing::Apart);
    }
}

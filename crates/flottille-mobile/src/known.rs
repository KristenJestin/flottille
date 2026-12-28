//! The documents of every machine of the user's, as each lists them (`document.list`): its own, and
//! the last copies it keeps of the others'. What the phone lists in a project, what its search
//! finds, and what is still there (`docs/documents.md`, "On the phone").

use std::collections::BTreeMap;

use serde_json::Value;

use crate::documents::DocumentView;

/// A document of any of the user's machines, told by its machine and who handed it.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct KnownDocument {
    pub machine: String,
    /// The bot or the session that handed it.
    pub agent: String,
    /// `Summary · Ada`: its kind, then who handed it, or its project while that has no name.
    pub said: String,
    pub document: DocumentView,
}

/// What one machine lists.
#[derive(Default)]
struct Listing {
    /// It was read to its end: what it does not hold is not there.
    whole: bool,
    documents: BTreeMap<String, Value>,
}

/// One document, once, as the machine that knows best says it.
pub(crate) struct Known<'a> {
    pub machine: &'a str,
    pub value: &'a Value,
    /// Who handed it is closed for good.
    pub closed: bool,
}

impl<'a> Known<'a> {
    pub fn text(&self, key: &str) -> &'a str {
        self.value[key].as_str().unwrap_or_default()
    }

    pub fn at(&self) -> u64 {
        at(self.value)
    }

    /// Its kind, then who handed it, or its project while that has no name.
    pub fn said(&self) -> String {
        let kind = flottille_protocol::document::capital(self.text("kind"));
        let who = match self.text("author") {
            "" => self.text("project"),
            author => author,
        };
        let said = [kind.as_str(), who].into_iter();
        said.filter(|one| !one.is_empty())
            .collect::<Vec<_>>()
            .join(" · ")
    }

    pub fn view(&self) -> Option<KnownDocument> {
        Some(KnownDocument {
            machine: self.machine.to_owned(),
            agent: self.text("agent").to_owned(),
            said: self.said(),
            document: DocumentView::of(self.value)?,
        })
    }
}

fn at(document: &Value) -> u64 {
    document["version"]["at"].as_u64().unwrap_or_default()
}

/// The lists of the machines, by the name of each.
#[derive(Default)]
pub(crate) struct KnownDocuments {
    listings: BTreeMap<String, Listing>,
    /// Moves with what the lists say, for the app to ask again.
    pub changed: u64,
}

impl KnownDocuments {
    /// What `machine` lists now; one read in part takes nothing out.
    pub fn listed(&mut self, machine: &str, listed: &Value) {
        let Some(documents) = listed["documents"].as_array() else {
            return;
        };
        let partial = listed["partial"] == true;
        let listing = self.listings.entry(machine.to_owned()).or_default();
        let before = std::mem::take(&mut listing.documents);
        if partial {
            listing.documents.clone_from(&before);
        }
        listing.whole = !partial && listed["more"] != true;
        for document in documents {
            let Some(id) = document["id"].as_str() else {
                continue;
            };
            // An event said it since this was asked.
            let newer = before.get(id).filter(|had| at(had) > at(document));
            let kept = newer.unwrap_or(document).clone();
            listing.documents.insert(id.to_owned(), kept);
        }
        self.changed += 1;
    }

    /// `machine` says that `document`, its own or the copy it keeps, is no longer what it was: an
    /// event does not say whether who handed it is closed.
    pub fn is_now(&mut self, machine: &str, document: &Value) {
        let Some(id) = document["id"].as_str() else {
            return;
        };
        let listing = self.listings.entry(machine.to_owned()).or_default();
        let before = listing.documents.get(id);
        let mut document = document.clone();
        if document["closed"].is_null() {
            document["closed"] = before.is_some_and(|had| had["closed"] == true).into();
        }
        listing.documents.insert(id.to_owned(), document);
        self.changed += 1;
    }

    /// The document `id` of `machine` is removed: no list has it any more, a copy neither.
    pub fn removed(&mut self, machine: &str, id: &str) {
        for (lister, listing) in &mut self.listings {
            let its = |one: &Value| one["machine"].as_str().unwrap_or(lister) == machine;
            if listing.documents.get(id).is_some_and(its) {
                listing.documents.remove(id);
                self.changed += 1;
            }
        }
    }

    /// The session or the bot `agent` of `machine` is closed, or goes on again.
    pub fn closed(&mut self, machine: &str, agent: &str, closed: bool) {
        let Some(listing) = self.listings.get_mut(machine) else {
            return;
        };
        for document in listing.documents.values_mut() {
            if document["machine"].is_null()
                && document["agent"] == agent
                && (document["closed"] == true) != closed
            {
                document["closed"] = closed.into();
                self.changed += 1;
            }
        }
    }

    /// `machine` is no longer the user's.
    pub fn forget(&mut self, machine: &str) {
        self.listings.remove(machine);
        self.changed += 1;
    }

    /// Every document once, the last changed first: as its own machine lists it while that one is
    /// `online`, else the newest that it or another said. `is_there` tells the user's machines.
    pub fn all(
        &self,
        is_there: impl Fn(&str) -> bool,
        online: impl Fn(&str) -> bool,
    ) -> Vec<Known<'_>> {
        let mut known: BTreeMap<(&str, &str), Known> = BTreeMap::new();
        for (lister, listing) in &self.listings {
            for (id, value) in &listing.documents {
                let machine = value["machine"].as_str().unwrap_or(lister);
                let own = machine == lister;
                if !is_there(machine)
                    || !own && online(machine) && self.listings.contains_key(machine)
                {
                    continue;
                }
                let one = Known {
                    machine,
                    value,
                    closed: value["closed"] == true,
                };
                match known.entry((machine, id)) {
                    std::collections::btree_map::Entry::Vacant(vacant) => {
                        vacant.insert(one);
                    }
                    std::collections::btree_map::Entry::Occupied(mut had) => {
                        let had = had.get_mut();
                        // Closed is for good, whoever learnt it.
                        let closed = had.closed || one.closed;
                        if (one.at(), own) > (had.at(), had.value["machine"].is_null()) {
                            *had = one;
                        }
                        had.closed = closed;
                    }
                }
            }
        }
        let mut known: Vec<Known> = known.into_values().collect();
        known.sort_by(|a, b| {
            let by_id = || (a.machine, a.text("id")).cmp(&(b.machine, b.text("id")));
            b.at().cmp(&a.at()).then_with(by_id)
        });
        known
    }

    /// Whether `machine` listed all of its documents, and `id` is none of them.
    pub fn is_gone(&self, machine: &str, id: &str) -> bool {
        let listing = self.listings.get(machine);
        listing.is_some_and(|listing| listing.whole && !listing.documents.contains_key(id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn one(id: &str, at: u64, machine: Option<&str>) -> Value {
        json!({"id": id, "title": id, "kind": "plan", "agent": "a1", "author": "Ada",
            "project": "app", "machine": machine, "version": {"number": 1, "by": "agent", "at": at}})
    }

    /// Of `laptop` and `server`, `laptop` linked or not.
    fn said(known: &KnownDocuments, laptop: bool) -> Vec<(String, String, u64)> {
        let there = |machine: &str| ["laptop", "server"].contains(&machine);
        let all = known.all(there, |machine| laptop || machine == "server");
        let all = all.iter();
        all.map(|one| (one.machine.to_owned(), one.text("id").to_owned(), one.at()))
            .collect()
    }

    #[test]
    fn a_document_kept_by_several_machines_is_listed_once() {
        let mut known = KnownDocuments::default();
        known.listed("laptop", &json!({"documents": [one("d1", 5, None)]}));
        known.listed(
            "server",
            &json!({"documents": [one("d2", 7, None), one("d1", 9, Some("laptop")),
                one("d3", 8, Some("laptop")), one("d4", 8, Some("old"))]}),
        );
        let of = |machine: &str, id: &str, at| (machine.to_owned(), id.to_owned(), at);
        // Linked, a machine alone says what it has.
        assert_eq!(
            said(&known, true),
            [of("server", "d2", 7), of("laptop", "d1", 5)]
        );
        // Off, the last copy another keeps is newer than what it said itself.
        assert_eq!(
            said(&known, false),
            [
                of("laptop", "d1", 9),
                of("laptop", "d3", 8),
                of("server", "d2", 7)
            ]
        );
        known.removed("laptop", "d1");
        assert_eq!(said(&known, false).len(), 2);
        assert_eq!(said(&known, true).len(), 1);
    }

    #[test]
    fn what_an_event_says_of_a_document_keeps_who_is_closed() {
        let mut known = KnownDocuments::default();
        known.listed("server", &json!({"documents": [one("d1", 5, None)]}));
        let closed = |known: &KnownDocuments| known.all(|_| true, |_| true)[0].closed;
        assert!(!closed(&known));
        known.closed("server", "a1", true);
        known.is_now("server", &one("d1", 6, None));
        assert!(closed(&known));
        known.closed("server", "a1", false);
        assert!(!closed(&known));
        assert!(known.is_gone("server", "d2") && !known.is_gone("server", "d1"));
        // A list read in part does not say what is gone.
        known.listed("server", &json!({"documents": [], "partial": true}));
        assert!(!known.is_gone("server", "d2"));
        assert_eq!(known.all(|_| true, |_| true).len(), 1);
    }
}

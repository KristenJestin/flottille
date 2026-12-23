//! One person under several names (`docs/done.md`, "One person, several names"): git says an
//! e-mail, a forge a login, a tracker an account. They are one when they have an e-mail in common,
//! or a login; never for a name alone, which two people may have. Those that could be the same and
//! are not known to be are said apart.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::people::fold;

/// A person as one source names them. What a machine of another version says beside it is left.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Who {
    pub name: String,
    /// `git`, `GitHub`, `Bitbucket`, `Jira`; empty for the user, as Flottille knows them.
    pub source: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub emails: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub logins: Vec<String>,
    /// An account's id, which more than one source may know (Atlassian's: Jira and Bitbucket).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ids: Vec<String>,
    /// It is the user: an account their machine is signed in as, or what Flottille did for them.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub you: bool,
}

/// The login of an address GitHub gives in place of the person's own (`12345+maya@users.…`).
fn login_in(email: &str) -> Option<&str> {
    let local = email.strip_suffix("@users.noreply.github.com")?;
    let login = local.split_once('+').map_or(local, |(_, login)| login);
    (!login.is_empty()).then_some(login)
}

impl Who {
    /// The user, as Flottille knows them: its sessions, its bots and what they noted are theirs.
    pub fn user() -> Who {
        Who {
            you: true,
            ..Who::default()
        }
    }

    /// Someone `source` says did it without saying who.
    pub fn unnamed(source: &str) -> Who {
        Who {
            source: source.to_owned(),
            ..Who::default()
        }
    }

    /// The author of a commit.
    pub fn of_git(name: String, email: String) -> Who {
        Who {
            name,
            source: "git".into(),
            logins: login_in(&email).map(str::to_owned).into_iter().collect(),
            emails: match login_in(&email) {
                None if !email.is_empty() => vec![email],
                _ => Vec::new(),
            },
            ..Who::default()
        }
    }

    /// What their source calls them in its lists: their login, or their name on Bitbucket.
    pub fn handle(&self) -> Option<String> {
        self.logins
            .first()
            .filter(|_| self.source != "Bitbucket")
            .or(Some(&self.name))
            .filter(|handle| !handle.is_empty())
            .cloned()
    }

    /// Whether it names anyone.
    pub fn is_said(&self) -> bool {
        self.you
            || !self.name.is_empty()
            || !self.emails.is_empty()
            || !self.logins.is_empty()
            || !self.ids.is_empty()
    }

    /// What makes it the same person as another: its e-mails, its logins and its accounts, whatever
    /// their case. A name alone is a person of its own source.
    fn keys(&self) -> Vec<String> {
        let mut keys: Vec<String> = Vec::new();
        if self.you {
            keys.push("you".into());
        }
        keys.extend(
            self.emails
                .iter()
                .map(|e| format!("email:{}", e.to_lowercase())),
        );
        keys.extend(
            self.logins
                .iter()
                .map(|l| format!("login:{}", l.to_lowercase())),
        );
        keys.extend(self.ids.iter().map(|id| format!("id:{id}")));
        if keys.is_empty() && !self.name.is_empty() {
            keys.push(format!("name:{}:{}", self.source, fold(&self.name)));
        }
        keys
    }
}

/// A person, whatever the sources that name them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Person {
    /// What names them back: a login, else an e-mail, an account, a name.
    pub id: String,
    pub name: String,
    pub you: bool,
    emails: BTreeSet<String>,
    logins: BTreeSet<String>,
    ids: BTreeSet<String>,
    sources: BTreeSet<String>,
}

impl Person {
    /// `Maya Lind`, `maya`; the user is said to be: `Kim Doe (you)`, `You`.
    pub fn said(&self) -> String {
        match (self.you, self.name.is_empty()) {
            (true, true) => "You".to_owned(),
            (true, false) => format!("{} (you)", self.name),
            (false, _) => self.name.clone(),
        }
    }

    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "name": self.said(),
            "you": self.you,
            "emails": self.emails,
            "logins": self.logins,
            "ids": self.ids,
            "sources": self.sources,
        })
    }

    fn is_named(&self, given: &str) -> bool {
        let held = |set: &BTreeSet<String>| set.iter().any(|key| fold(key) == given);
        fold(&self.id) == given
            || held(&self.emails)
            || held(&self.logins)
            || held(&self.ids)
            || fold(&self.name) == given
    }
}

/// Everyone the sources name, each once.
#[derive(Default)]
pub struct People {
    all: Vec<Person>,
    by_key: HashMap<String, usize>,
}

impl People {
    /// Those `said` names, joined by what they have in common: each of `said` is one person, so
    /// what one of them holds (an e-mail beside a login) joins what others hold apart.
    pub fn of<'a>(said: impl Iterator<Item = &'a Who>) -> People {
        // Each key's group, by the smallest number that reaches it.
        let mut groups: Vec<usize> = Vec::new();
        let mut keys: HashMap<String, usize> = HashMap::new();
        fn root(groups: &[usize], mut at: usize) -> usize {
            while groups[at] != at {
                at = groups[at];
            }
            at
        }
        let said: Vec<&Who> = said.collect();
        for who in &said {
            let mut first: Option<usize> = None;
            for key in who.keys() {
                let at = *keys.entry(key).or_insert_with(|| {
                    groups.push(groups.len());
                    groups.len() - 1
                });
                let at = root(&groups, at);
                match first {
                    None => first = Some(at),
                    Some(kept) => {
                        let (low, high) = (kept.min(at), kept.max(at));
                        groups[high] = low;
                        first = Some(low);
                    }
                }
            }
        }
        let mut people: BTreeMap<usize, Person> = BTreeMap::new();
        for who in &said {
            let Some(key) = who.keys().into_iter().next() else {
                continue;
            };
            let person = people.entry(root(&groups, keys[&key])).or_default();
            person.you |= who.you;
            // The first full name said, before a login or a machine's user name.
            if person.name.is_empty() || (!person.name.contains(' ') && who.name.contains(' ')) {
                person.name.clone_from(&who.name);
            }
            person.emails.extend(who.emails.iter().cloned());
            person.logins.extend(who.logins.iter().cloned());
            person.ids.extend(who.ids.iter().cloned());
            if !who.source.is_empty() {
                person.sources.insert(who.source.clone());
            }
        }
        let numbers: HashMap<usize, usize> = people
            .keys()
            .enumerate()
            .map(|(number, group)| (*group, number))
            .collect();
        let by_key = keys
            .into_iter()
            .map(|(key, at)| (key, numbers[&root(&groups, at)]))
            .collect();
        let all = people
            .into_values()
            .map(|mut person| {
                let handle = [&person.logins, &person.emails, &person.ids]
                    .into_iter()
                    .find_map(|set| set.iter().next().cloned());
                if person.name.is_empty() {
                    // An account's id says no one to a reader.
                    person.name = match person.logins.is_empty() && person.emails.is_empty() {
                        true if person.you => String::new(),
                        true => "someone with no name".to_owned(),
                        false => handle.clone().unwrap_or_default(),
                    };
                }
                person.id = handle.unwrap_or_else(|| match person.you {
                    true => "you".to_owned(),
                    false => person.name.clone(),
                });
                person
            })
            .collect();
        People { all, by_key }
    }

    /// The person `who` is.
    pub fn person(&self, who: &Who) -> Option<&Person> {
        self.number(who).map(|at| &self.all[at])
    }

    pub fn number(&self, who: &Who) -> Option<usize> {
        let key = who.keys().into_iter().next()?;
        self.by_key.get(&key).copied()
    }

    pub fn all(&self) -> &[Person] {
        &self.all
    }

    /// The one `given` names: `me` or `you`, an e-mail, a login or an account, a whole name, else
    /// the words of one name alone. `Ok(None)` for nobody seen; several are refused, named.
    pub fn named(&self, given: &str) -> Result<Option<usize>, String> {
        let wanted = fold(given);
        if ["me", "you"].contains(&wanted.as_str()) {
            return Ok(self.all.iter().position(|person| person.you));
        }
        let words: Vec<&str> = wanted.split(' ').filter(|word| !word.is_empty()).collect();
        let holds = |person: &Person| {
            let name = fold(&person.name);
            let name: Vec<&str> = name.split(' ').collect();
            !words.is_empty() && words.iter().all(|word| name.contains(word))
        };
        let numbered = |keeps: &dyn Fn(&Person) -> bool| -> Vec<usize> {
            (0..self.all.len())
                .filter(|at| keeps(&self.all[*at]))
                .collect()
        };
        let mut found = numbered(&|person| person.is_named(&wanted));
        if found.is_empty() {
            found = numbered(&holds);
        }
        match found.as_slice() {
            [] => Ok(None),
            [one] => Ok(Some(*one)),
            several => {
                let names: Vec<String> = several
                    .iter()
                    .map(|at| format!("{} ({})", self.all[*at].said(), self.all[*at].id))
                    .collect();
                Err(format!(
                    "{given:?} is {} people: {}; name one by the login or e-mail between \
                     parentheses",
                    several.len(),
                    names.join(", ")
                ))
            }
        }
    }

    /// Those only one source names while another source has some of its own too: they may be the
    /// same, and nothing says so. Each with its source.
    pub fn apart(&self) -> Vec<String> {
        let alone: Vec<&Person> = self
            .all
            .iter()
            .filter(|person| !person.you && person.sources.len() == 1)
            .collect();
        let sources: BTreeSet<&String> = alone.iter().flat_map(|person| &person.sources).collect();
        if sources.len() < 2 {
            return Vec::new();
        }
        let mut said: Vec<String> = alone
            .iter()
            .flat_map(|person| {
                person
                    .sources
                    .iter()
                    .map(|source| format!("{} ({source})", person.name))
            })
            .collect();
        said.sort();
        said
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn github(login: &str) -> Who {
        Who {
            source: "GitHub".into(),
            logins: vec![login.into()],
            ..Who::default()
        }
    }

    fn jira(name: &str, id: &str, email: Option<&str>) -> Who {
        Who {
            name: name.into(),
            source: "Jira".into(),
            ids: vec![id.into()],
            emails: email.map(str::to_owned).into_iter().collect(),
            ..Who::default()
        }
    }

    fn git(name: &str, email: &str) -> Who {
        Who::of_git(name.into(), email.into())
    }

    #[test]
    fn one_person_is_matched_by_email_then_login() {
        // Git's e-mail is Jira's; the login of that e-mail's commits is GitHub's.
        let linked = Who {
            logins: vec!["maya".into()],
            ..git("Maya Lind", "maya@example.com")
        };
        let said = [
            github("Maya"),
            jira("Maya L.", "a1", Some("MAYA@example.com")),
            linked,
            github("bob"),
        ];
        let people = People::of(said.iter());
        assert_eq!(people.all().len(), 2);
        let maya = people.person(&said[0]).unwrap();
        assert_eq!(maya, people.person(&said[1]).unwrap());
        assert_eq!(maya.said(), "Maya L.");
        assert!(people.apart().is_empty(), "bob alone could be no one else");
    }

    #[test]
    fn a_name_alone_is_never_a_match_and_is_said_apart() {
        let said = [
            jira("Bob Reed", "b1", None),
            git("Bob Reed", "bob@example.com"),
        ];
        let people = People::of(said.iter());
        assert_eq!(people.all().len(), 2);
        assert_eq!(people.apart(), ["Bob Reed (Jira)", "Bob Reed (git)"]);
        let refused = people.named("bob reed").unwrap_err();
        assert!(refused.contains("2 people"), "{refused}");
        assert_eq!(
            people.named("bob@example.com").unwrap(),
            people.number(&said[1])
        );
        assert_eq!(people.named("nobody").unwrap(), None);
    }

    #[test]
    fn a_name_alone_is_asked_back_with_its_source() {
        let named = |source: &str| Who {
            name: "Maya Lind".into(),
            source: source.into(),
            ..Who::default()
        };
        let said = [named("Bitbucket"), named("Bitbucket"), named("")];
        let people = People::of(said.iter());
        assert_eq!(people.number(&said[0]), people.number(&said[1]));
        assert_ne!(people.number(&said[0]), people.number(&said[2]));
        assert_eq!(people.all()[0].to_json()["sources"], json!(["Bitbucket"]));
    }

    #[test]
    fn an_address_github_gives_says_the_login() {
        let said = [
            github("maya"),
            git("Maya", "12345+maya@users.noreply.github.com"),
        ];
        assert_eq!(People::of(said.iter()).all().len(), 1);
    }

    #[test]
    fn the_accounts_the_machine_is_signed_in_as_are_you() {
        let mine = |who: Who| Who { you: true, ..who };
        let said = [
            mine(github("kim")),
            mine(jira("Kim Doe", "k1", None)),
            Who::user(),
            github("kim"),
        ];
        let people = People::of(said.iter());
        assert_eq!(people.all().len(), 1);
        assert_eq!(people.all()[0].said(), "Kim Doe (you)");
        assert_eq!(people.named("me").unwrap(), Some(0));
        assert_eq!(people.named("kim").unwrap(), Some(0));
    }
}

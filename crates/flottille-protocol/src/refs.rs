//! The tickets and the pull requests a bot's task holds, as every client says them (`docs/bots.md`,
//! "Its tasks"): the bot gives one by its number, its key or its address, and it reads `#12` or
//! `ABC-12` whatever was given, its address for the click. The daemon says them ready to be shown
//! (`refs`); in front of one of before, a client reads what the bot gave by the same code.

use serde_json::{Value, json};

/// A ticket or a pull request, as the words the bot gave name it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reference {
    /// `#12`, `ABC-12`; the words given when they name neither.
    pub key: String,
    /// The repository, when it is known: `github.com/acme/app`, `acme/app` with no host given.
    pub repository: Option<String>,
    /// Its page, when it was given by its address.
    pub url: Option<String>,
}

/// `#12` for a number, `#` before it or not.
fn number(text: &str) -> Option<String> {
    let digits = text.strip_prefix('#').unwrap_or(text);
    let number: u64 = digits.parse().ok().filter(|number| *number > 0)?;
    digits
        .bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| format!("#{number}"))
}

/// `ABC-12` for a tracker's key, whatever its case.
fn ticket_key(text: &str) -> Option<String> {
    let (project, number) = text.rsplit_once('-')?;
    let word = project.len() >= 2
        && project.starts_with(|c: char| c.is_ascii_alphabetic())
        && project
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_');
    let digits = !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit());
    (word && digits).then(|| text.to_ascii_uppercase())
}

/// What the address `url` is the page of: its key, and its repository for one of a forge.
fn paged(url: &str) -> Option<(String, Option<String>)> {
    let (_, rest) = url.split_once("://")?;
    let rest = rest.split(['?', '#']).next().unwrap_or(rest);
    let mut parts = rest.split('/').filter(|part| !part.is_empty());
    let authority = parts.next()?;
    let host = authority.rsplit('@').next().unwrap_or(authority);
    let host = host.split(':').next().unwrap_or(host).to_ascii_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    let path: Vec<&str> = parts.collect();
    if let [owner, name, "pull" | "pull-requests" | "issues", n, ..] = path[..] {
        return Some((number(n)?, Some(format!("{host}/{owner}/{name}"))));
    }
    // A Bitbucket Data Center, after its context path if it has one.
    if let Some(at) = path.iter().position(|part| *part == "projects")
        && let [owner, "repos", name, "pull-requests", n, ..] = path[at + 1..]
    {
        return Some((number(n)?, Some(format!("{host}/{owner}/{name}"))));
    }
    match path[..] {
        [.., "browse", key] => Some((ticket_key(key)?, None)),
        _ => None,
    }
}

/// Whether two repositories are one: the same names, the host said by both or not.
fn one_repository(one: &str, other: &str) -> bool {
    let (one, other) = (one.to_lowercase(), other.to_lowercase());
    one == other || one.ends_with(&format!("/{other}")) || other.ends_with(&format!("/{one}"))
}

impl Reference {
    pub fn of(given: &str) -> Reference {
        let given = given.trim();
        if given.starts_with("https://") || given.starts_with("http://") {
            let (key, repository) = paged(given).unwrap_or_else(|| (given.to_owned(), None));
            return Reference {
                key,
                repository,
                url: Some(given.to_owned()),
            };
        }
        // `acme/app#12`, as GitHub writes one of another repository.
        let of_repository = given.split_once('#').and_then(|(repository, n)| {
            let (owner, name) = repository.split_once('/')?;
            let word = |text: &str| !text.is_empty() && !text.contains(['/', ' ']);
            (word(owner) && word(name)).then_some((number(n)?, repository.to_owned()))
        });
        let (key, repository) = match of_repository {
            Some((key, repository)) => (key, Some(repository)),
            None => (
                number(given)
                    .or_else(|| ticket_key(given))
                    .unwrap_or_else(|| given.to_owned()),
                None,
            ),
        };
        Reference {
            key,
            repository,
            url: None,
        }
    }

    /// Whether both name the same one, as far as they say it: a number alone is that number of any
    /// repository.
    pub fn same(&self, other: &Reference) -> bool {
        self.key.eq_ignore_ascii_case(&other.key)
            && match (&self.repository, &other.repository) {
                (Some(one), Some(other)) => one_repository(one, other),
                _ => true,
            }
    }

    /// Whether it is of `repository` (`github.com/acme/app`).
    pub fn is_of(&self, repository: &str) -> bool {
        self.repository
            .as_deref()
            .is_some_and(|own| one_repository(own, repository))
    }

    /// What a session of its task (`sessions`, as `bot.tasks` gives them) says of the pull request
    /// of that number, when the number is all that was given: its page and its repository.
    pub fn completed(mut self, sessions: &[Value]) -> Reference {
        if self.repository.is_some() || self.url.is_some() {
            return self;
        }
        let page = sessions
            .iter()
            .map(|session| &session["pull_request"])
            .find(|pull| pull["key"] == self.key.as_str())
            .and_then(|pull| pull["url"].as_str());
        if let Some(page) = page {
            self.repository = Reference::of(page).repository;
            self.url = Some(page.to_owned());
        }
        self
    }
}

/// A ticket or a pull request of a task, ready to be shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ref {
    pub ticket: bool,
    /// `#12`, `api #12` when its repository must be told, `ABC-12`.
    pub said: String,
    /// The same without its repository: how its project's lists name it.
    pub key: String,
    pub url: Option<String>,
}

impl Ref {
    /// What the task holds, each once whatever was given, its tickets (`true`) first: `several`
    /// tells the ones whose project has other repositories. A repository is said too when the task
    /// holds the same number of another one.
    pub fn gathered(
        held: impl IntoIterator<Item = (bool, Reference)>,
        several: impl Fn(&Reference) -> bool,
    ) -> Vec<Ref> {
        let mut kept: Vec<(bool, Reference)> = Vec::new();
        for (ticket, one) in held {
            let known = kept
                .iter_mut()
                .find(|(kind, known)| *kind == ticket && known.same(&one));
            match known {
                Some((_, known)) => {
                    known.repository = known.repository.take().or(one.repository);
                    known.url = known.url.take().or(one.url);
                }
                None => kept.push((ticket, one)),
            }
        }
        let twice = |one: &Reference| {
            kept.iter()
                .any(|(_, other)| other.key == one.key && !other.same(one))
        };
        kept.iter()
            .map(|(ticket, one)| {
                let name = one
                    .repository
                    .as_deref()
                    .and_then(|repository| repository.rsplit('/').next())
                    .filter(|_| several(one) || twice(one));
                Ref {
                    ticket: *ticket,
                    said: match name {
                        Some(name) => format!("{name} {}", one.key),
                        None => one.key.clone(),
                    },
                    key: one.key.clone(),
                    url: one.url.clone(),
                }
            })
            .collect()
    }

    pub fn to_json(&self) -> Value {
        json!({"kind": if self.ticket { "ticket" } else { "pull" }, "said": self.said,
            "key": self.key, "url": self.url})
    }

    /// Those of `task` as `bot.tasks` gives it: its `refs`, or, from a daemon of before, what the
    /// bot gave (`tickets`, `pulls`).
    pub fn of_task(task: &Value) -> Vec<Ref> {
        if let Some(refs) = task["refs"].as_array() {
            return refs
                .iter()
                .filter_map(|one| {
                    Some(Ref {
                        ticket: one["kind"] == "ticket",
                        said: one["said"].as_str()?.to_owned(),
                        key: one["key"].as_str()?.to_owned(),
                        url: one["url"].as_str().map(str::to_owned),
                    })
                })
                .collect();
        }
        let sessions = task["sessions"].as_array().map_or(&[][..], Vec::as_slice);
        let given = |list: &str, ticket: bool| -> Vec<(bool, Reference)> {
            let texts = task[list].as_array().into_iter().flatten();
            texts
                .filter_map(Value::as_str)
                .filter(|text| !text.trim().is_empty())
                .map(|text| match ticket {
                    true => (true, Reference::of(text)),
                    false => (false, Reference::of(text).completed(sessions)),
                })
                .collect()
        };
        let mut held = given("tickets", true);
        held.extend(given("pulls", false));
        Ref::gathered(held, |_| false)
    }
}

/// A task's title without the key of a ticket it holds at its head (`SHOP-179 – Alert when the API
/// is down` reads `Alert when the API is down`), which its line says under it. The window's rail
/// and the dropped task's line say it so, and the phone's.
pub fn short_title<'a>(title: &'a str, refs: &[Ref]) -> &'a str {
    let title = title.trim();
    let after = |key: &str| {
        let head = title.get(..key.len())?;
        let rest = &title[key.len()..];
        let rest = [" – ", " - ", ": "]
            .iter()
            .find_map(|separator| rest.strip_prefix(separator))?;
        (head.eq_ignore_ascii_case(key) && !rest.trim().is_empty()).then(|| rest.trim())
    };
    let mut tickets = refs.iter().filter(|one| one.ticket);
    tickets.find_map(|one| after(&one.key)).unwrap_or(title)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keyed(given: &str) -> (String, Option<String>) {
        let read = Reference::of(given);
        (read.key, read.repository)
    }

    #[test]
    fn a_reference_is_read_from_its_number_its_key_or_its_address() {
        let of = |key: &str, repository: &str| (key.to_owned(), Some(repository.to_owned()));
        let alone = |key: &str| (key.to_owned(), None);
        for (given, read) in [
            ("#12", alone("#12")),
            (" 12 ", alone("#12")),
            ("abc-12", alone("ABC-12")),
            ("acme/app#12", of("#12", "acme/app")),
            (
                "https://github.com/acme/app/pull/12",
                of("#12", "github.com/acme/app"),
            ),
            (
                "https://github.com/acme/app/pull/12/files?w=1#diff",
                of("#12", "github.com/acme/app"),
            ),
            (
                "https://github.com/acme/app/issues/5",
                of("#5", "github.com/acme/app"),
            ),
            (
                "https://bitbucket.org/acme/app/pull-requests/12/diff",
                of("#12", "bitbucket.org/acme/app"),
            ),
            (
                "https://git.example.com:8443/ctx/projects/SHOP/repos/app/pull-requests/12",
                of("#12", "git.example.com/SHOP/app"),
            ),
            (
                "https://acme.example.net/browse/ABC-12?focused=1",
                alone("ABC-12"),
            ),
            // What names neither stays as it was given.
            ("the export", alone("the export")),
            (
                "https://forge.example/app/pull/8",
                alone("https://forge.example/app/pull/8"),
            ),
            (
                "https://github.com/acme/app/pull/new",
                alone("https://github.com/acme/app/pull/new"),
            ),
        ] {
            assert_eq!(keyed(given), read, "{given}");
        }
    }

    #[test]
    fn the_same_number_of_two_repositories_is_two() {
        let of = Reference::of;
        let app = of("https://github.com/acme/app/pull/12");
        assert!(app.same(&of("#12")) && app.same(&of("Acme/App#12")));
        assert!(!app.same(&of("#13")));
        assert!(!app.same(&of("https://github.com/acme/site/pull/12")));
        assert!(!app.same(&of("https://github.com/acme/my-app/pull/12")));
    }

    #[test]
    fn a_task_of_a_daemon_of_before_reads_short_too() {
        let task = json!({"tickets": ["abc-12", "https://acme.example.net/browse/ABC-12"],
            "pulls": ["#7", "https://github.com/acme/app/pull/12", "#12",
                "https://github.com/acme/site/pull/12"],
            "sessions": [{"pull_request": {"key": "#7",
                "url": "https://github.com/acme/app/pull/7"}}]});
        let read = Ref::of_task(&task);
        let said: Vec<&str> = read.iter().map(|one| one.said.as_str()).collect();
        assert_eq!(said, ["ABC-12", "#7", "app #12", "site #12"]);
        assert_eq!(
            read[1].url.as_deref(),
            Some("https://github.com/acme/app/pull/7")
        );
        // What the daemon says is taken as it is.
        let refs: Vec<Value> = read.iter().map(Ref::to_json).collect();
        assert_eq!(Ref::of_task(&json!({"refs": refs, "pulls": ["#1"]})), read);
    }
}

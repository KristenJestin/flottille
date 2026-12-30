//! What a session is about: its ticket or its pull request, its name, where it comes from.

use gpui_kit::{App, Context, SharedString, Window};

use super::follow::Reader;
use super::row::OfBot;
use super::words::name_of;
use super::{SessionPage, THE_CONVERSATION};
use crate::session_link::{self, Where};

/// What a session is about, as the Workspace section says it: a ticket or a pull request.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct About {
    /// A pull request (`#12`); else a ticket.
    pub(super) pull: bool,
    pub(super) key: SharedString,
    /// The repository of a pull request, its path in the project, when the daemon says it.
    pub(super) repository: Option<String>,
    pub(super) title: Option<String>,
    pub(super) url: Option<String>,
    /// Where it comes from, in a few words: the line's tooltip.
    pub(super) from: String,
}

/// Whether the pull request `number` of `repository` is the one a wait names (`repository` none:
/// the daemon did not say it, the number alone tells): #12 of another repository is not.
pub(super) fn is_that_pull(
    on: Option<&str>,
    number: u64,
    repository: Option<&str>,
    other: u64,
) -> bool {
    number == other && on.is_none_or(|on| repository.is_none_or(|repository| repository == on))
}

/// Whether two keys say the same ticket, however they are spelt: `#5` and `5`, `abc-1` and `ABC-1`.
pub(super) fn same_ticket(a: &str, b: &str) -> bool {
    let plain = |key: &str| key.trim().trim_start_matches('#').to_uppercase();
    plain(a) == plain(b)
}

/// The number of a pull request's key (`#12`).
pub(super) fn pull_number(key: &str) -> Option<u64> {
    key.trim().trim_start_matches('#').parse().ok()
}

/// What a subject is about, as the Workspace section says it; none when it is free.
fn about_of(subject: &crate::model::Subject) -> Option<About> {
    let pull = match subject.kind.as_str() {
        "ticket" => false,
        "pull_request" => true,
        _ => return None,
    };
    let key = subject.key.clone()?;
    // A pull request's page is the one its subject carries beside it.
    let url = subject.url.clone().or_else(|| {
        subject
            .pull
            .as_ref()
            .filter(|_| pull)
            .map(|pull| pull.url.clone())
            .filter(|url| !url.is_empty())
    });
    Some(About {
        pull,
        key: SharedString::from(key),
        repository: subject
            .pull
            .as_ref()
            .filter(|_| pull)
            .map(|pull| pull.repository.clone())
            .filter(|repository| !repository.is_empty()),
        title: subject.title.clone(),
        url,
        from: subject.from.clone(),
    })
}

/// What the Workspace section says of a session's subject now, and what it said last (a line
/// stays drawn while it folds away).
#[derive(Default)]
pub(super) struct AboutNow {
    /// It is about a ticket or a pull request now.
    pub(super) present: bool,
    pub(super) about: Option<About>,
    /// It is free and says what it last held now.
    pub(super) held_present: bool,
    pub(super) held: Option<String>,
}

/// The key of the ticket a subject is about, said in the Workspace section; none for another kind.
pub(super) fn ticket_key(subject: &crate::model::Subject) -> Option<SharedString> {
    subject
        .key
        .clone()
        .filter(|_| subject.kind == "ticket")
        .map(SharedString::from)
}

impl SessionPage {
    pub fn title(&self) -> &str {
        &self.opened.title
    }

    /// The drawer a run's detail slides in with.
    /// The name of a session a message was relayed from or to, as the sidebar says it: the
    /// daemon names a session that has no title of its own by its agent (`agent <id>`).
    pub(super) fn peer_named(&self, peer: &str, cx: &App) -> String {
        peer.strip_prefix("agent ")
            .and_then(|id| {
                let shell = self.shell.upgrade()?;
                let row = shell.read(cx).session(id)?;
                Some(row.read(cx).title().to_owned())
            })
            .unwrap_or_else(|| peer.to_owned())
    }

    /// The session a report on a bot's page comes from, as the window lists it: on the machine
    /// the delivery names, else on the bot's own; another machine's by its id there
    /// (`model::elsewhere_id`), this one's by its own.
    pub(super) fn reported_from(
        bot: &OfBot,
        opens: &crate::conversation::Opens,
        cx: &App,
    ) -> Option<String> {
        let shell = bot.shell.upgrade()?;
        let machine = opens.machine.clone().or_else(|| bot.machine.clone());
        let this = shell.read(cx).this_machine(cx);
        let id = match machine.filter(|machine| Some(machine) != this.as_ref()) {
            Some(machine) => crate::model::elsewhere_id(&machine, &opens.session),
            None => opens.session.clone(),
        };
        shell.read(cx).session(&id).map(|_| id)
    }

    /// The session a message was relayed from or to, when the window still lists it (an ended one
    /// is listed too): the one its name opens.
    pub(super) fn peer_session(&self, agent: Option<&str>, cx: &App) -> Option<String> {
        let shell = self.shell.upgrade()?;
        let id = agent?;
        shell.read(cx).session(id).map(|_| id.to_owned())
    }

    /// What it is about now, and what it was about last.
    pub(super) fn about_now(&self) -> AboutNow {
        AboutNow {
            present: self.subject.as_ref().and_then(about_of).is_some(),
            about: self.about.clone(),
            held_present: self
                .subject
                .as_ref()
                .is_some_and(|subject| subject.kind == "free" && subject.last.is_some()),
            held: self.held.clone(),
        }
    }

    pub fn subject(&self) -> Option<&crate::model::Subject> {
        self.subject.as_ref()
    }

    pub fn set_subject(&mut self, subject: Option<crate::model::Subject>, cx: &mut Context<Self>) {
        if self.subject != subject {
            if let Some(subject) = &subject {
                if let Some(about) = about_of(subject) {
                    self.about = Some(about);
                }
                if let Some(last) = &subject.last {
                    self.held = Some(last.clone());
                }
            }
            self.subject = subject;
            cx.notify();
        }
    }

    pub fn set_title(&mut self, title: &str, header: &str, cx: &mut Context<Self>) {
        if self.opened.title != title {
            self.opened.title = title.to_owned();
            self.ask_dock.update(cx, |dock, cx| dock.ask_again(cx));
            cx.notify();
        }
        if self.opened.header != header {
            self.opened.header = header.to_owned();
            cx.notify();
        }
    }

    fn name(&self, id: &str) -> String {
        if let Some(aside) = self.aside.as_ref().filter(|aside| aside.launch.agent == id) {
            return aside.launch.title.clone();
        }
        if let Some(watch) = self.watches.values().find(|w| w.agent == id) {
            return watch.title.clone();
        }
        // A sub-agent of a launch of another machine, as that machine's tree names it.
        if let Some(agent) = self
            .watches
            .values()
            .find_map(|w| w.tree.iter().find(|a| a.id == id))
        {
            return name_of(agent);
        }
        self.tree
            .iter()
            .find(|a| a.id == id)
            .map(name_of)
            .unwrap_or_else(|| match id == self.opened.id {
                true => "lead".into(),
                false => format!("agent {id}"),
            })
    }

    /// How the screen names an agent: the root is the conversation.
    pub(super) fn said_name(&self, id: &str) -> String {
        match id == self.opened.id {
            true => THE_CONVERSATION.into(),
            false => self.name(id),
        }
    }

    pub(super) fn parent_of(&self, id: &str) -> Option<String> {
        self.tree
            .iter()
            .find(|a| a.id == id)
            .and_then(|a| a.parent.clone())
    }

    /// A new link for the shown agent: the old one stops, and what it sends late is dropped.
    pub(super) fn relink(&mut self) {
        self.link = None;
        self.read = false;
        // What the link before said of its follow goes with it (#2143).
        self.behind = None;
        self.unread.remove(&Reader::Page);
        self.link = Some(session_link::spawn(
            self.follow.connect.clone(),
            self.follow.updates.clone(),
            self.opened.id.clone(),
            self.shown.clone(),
            Where {
                project: self.opened.project.clone(),
                workspace: self.opened.place.clone(),
            },
            self.pages,
            self.follow.ghost.clone(),
            self.follow.heard.clone(),
        ));
        if let Some(link) = &self.link {
            if self.bot.is_some() {
                link.for_bot();
            }
            link.watch(
                self.watching
                    .clone()
                    .filter(|_| self.watching_via.is_none()),
            );
        }
    }

    /// What the daemon answered to a ticket linked from the rail: the rail says why when it was
    /// refused.
    pub fn ticket_linked(
        &mut self,
        project: &str,
        name: &str,
        refused: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.opened.project == project && self.opened.place.as_deref() == Some(name) {
            self.rail
                .update(cx, |rail, cx| rail.ticket_answered(refused, window, cx));
        }
    }

    /// The titles of the sessions that live in the place this one does and have not ended, this
    /// one included: its workspace is not removed while they work in it.
    pub(super) fn living_here(&self, cx: &App) -> Vec<String> {
        let Some(shell) = self.shell.upgrade() else {
            return Vec::new();
        };
        shell
            .read(cx)
            .snapshot()
            .sessions_in(&self.opened.project, &self.opened.place)
            .filter(|session| !session.ended)
            .map(|session| session.title.clone())
            .collect()
    }
}

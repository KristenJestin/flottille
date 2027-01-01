//! The window's history, as a browser's: the places shown in it, in order, and where the window
//! stands among them. It lives as long as the window and is not stored.

use crate::project::PageTab;
use crate::shell::Selection;

/// A place of the history: a page, and for a session's page the agent shown in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Visit {
    pub selection: Selection,
    /// The machine whose page it was (`None`: this one): Settings and a project's settings
    /// are each machine's own (#1271).
    pub machine: Option<String>,
    /// The sub-agent whose conversation is shown, `None` for the session's own.
    pub agent: Option<String>,
    /// For a project's page, the tab that is a place of its own (Progress or Routines) when it
    /// was the one shown; `None` for Work and the lists.
    pub tab: Option<PageTab>,
    /// For a page of settings, the subject shown; `None` on the list of a narrow one.
    pub subject: Option<&'static str>,
    /// For a project's page, the piece of its work open over it.
    pub piece: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Back,
    Forward,
}

/// Whether `selection` is a page of settings, each of whose subjects is a place.
fn has_subjects(selection: &Selection) -> bool {
    matches!(
        selection,
        Selection::Settings | Selection::ProjectSettings(_)
    )
}

#[derive(Debug, Default)]
pub struct History {
    visits: Vec<Visit>,
    at: usize,
}

impl History {
    pub fn current(&self) -> Option<&Visit> {
        self.visits.get(self.at)
    }

    /// A page of `machine` was opened: what was ahead is gone. The page already shown adds
    /// nothing.
    pub fn open(&mut self, selection: Selection, machine: Option<String>) {
        if self
            .current()
            .is_some_and(|v| v.selection == selection && v.machine == machine)
        {
            return;
        }
        self.push(Visit {
            selection,
            machine,
            agent: None,
            tab: None,
            subject: None,
            piece: None,
        });
    }

    /// The project `project`'s page shows `tab`, `Some` for Progress or Routines and `None` when
    /// it leaves them: each is a place of its own, so that back and forward return to the tab.
    pub fn show_tab(&mut self, project: &str, tab: Option<PageTab>) {
        let Some(current) = self.current() else {
            return;
        };
        if current.selection != Selection::Project(project.to_owned()) || current.tab == tab {
            return;
        }
        let (selection, machine) = (current.selection.clone(), current.machine.clone());
        self.push(Visit {
            selection,
            machine,
            agent: None,
            tab,
            subject: None,
            piece: None,
        });
    }

    /// The piece `piece` of the work of the project `project` opened over its page (`None`: the page
    /// alone).
    pub fn show_piece(&mut self, project: &str, piece: Option<String>) {
        let Some(current) = self.current() else {
            return;
        };
        if current.selection != Selection::Project(project.to_owned()) || current.piece == piece {
            return;
        }
        let visit = Visit {
            tab: None,
            piece,
            ..current.clone()
        };
        self.push(visit);
    }

    /// Where the history stood on the same page with no piece over it, when nothing but
    /// pieces was shown there since.
    pub fn under_piece(&self) -> Option<usize> {
        let now = self.current()?;
        let same = |visit: &Visit| {
            visit.selection == now.selection && visit.machine == now.machine && visit.tab.is_none()
        };
        let back = self.visits.iter().enumerate().take(self.at).rev();
        back.take_while(|(_, visit)| same(visit))
            .find(|(_, visit)| visit.piece.is_none())
            .map(|(at, _)| at)
    }

    /// The user went to `subject` in the settings, a machine's or a project's: each is a place of its
    /// own.
    pub fn show_subject(&mut self, subject: Option<&'static str>) {
        let Some(current) = self.current() else {
            return;
        };
        if !has_subjects(&current.selection) || current.subject == subject {
            return;
        }
        let (selection, machine) = (current.selection.clone(), current.machine.clone());
        self.push(Visit {
            selection,
            machine,
            agent: None,
            tab: None,
            subject,
            piece: None,
        });
    }

    /// The settings just opened show `subject`: the same place says it.
    pub fn stand_on_subject(&mut self, subject: Option<&'static str>) {
        if let Some(current) = self.visits.get_mut(self.at)
            && has_subjects(&current.selection)
        {
            current.subject = subject;
        }
    }

    /// The session `session`'s page shows `agent` (the session itself for its own conversation).
    pub fn show_agent(&mut self, session: &str, agent: &str) {
        let agent = (agent != session).then(|| agent.to_owned());
        let Some(current) = self.current() else {
            return;
        };
        if current.selection != Selection::Session(session.to_owned()) || current.agent == agent {
            return;
        }
        let (selection, machine) = (current.selection.clone(), current.machine.clone());
        self.push(Visit {
            selection,
            machine,
            agent,
            tab: None,
            subject: None,
            piece: None,
        });
    }

    /// The page `from` is `to`'s now, wherever the history holds it: a session that started in
    /// place of the page that stood in for it.
    pub fn rename(&mut self, from: &Selection, to: &Selection) {
        for visit in self.visits.iter_mut().filter(|v| &v.selection == from) {
            visit.selection = to.clone();
        }
    }

    /// Where the history last stood on `under` before what is shown now, when nothing but places
    /// `over` it was shown since.
    pub fn under(&self, under: &Selection, over: impl Fn(&Selection) -> bool) -> Option<usize> {
        let back = self.visits.iter().enumerate().take(self.at + 1).rev();
        back.take_while(|(_, visit)| visit.selection == *under || over(&visit.selection))
            .find(|(_, visit)| visit.selection == *under)
            .map(|(at, _)| at)
    }

    fn push(&mut self, visit: Visit) {
        self.visits
            .truncate(self.at + usize::from(!self.visits.is_empty()));
        self.visits.push(visit);
        self.at = self.visits.len() - 1;
    }

    /// The nearest place that way which `exists` (a forgotten session or a removed project is
    /// skipped), if any.
    pub fn find(&self, way: Way, exists: impl Fn(&Visit) -> bool) -> Option<usize> {
        match way {
            Way::Back => (0..self.at).rev().find(|&i| exists(&self.visits[i])),
            Way::Forward => (self.at + 1..self.visits.len()).find(|&i| exists(&self.visits[i])),
        }
    }

    /// Stands on the place `at` (found by [`History::find`]).
    /// The visit `at`, a place [`History::find`] gave.
    pub fn visit(&self, at: usize) -> &Visit {
        &self.visits[at]
    }

    pub fn move_to(&mut self, at: usize) -> Visit {
        self.at = at;
        self.visits[at].clone()
    }
}

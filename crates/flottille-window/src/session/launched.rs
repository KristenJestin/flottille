//! What a session launched, shown over it or read alone: who it answers, how it is stopped.

use crate::a11y::Told as _;
use crate::design::{Scale as _, radius};
use std::collections::HashMap;

use gpui_design_system::color::mix;
use gpui_design_system::motion::PANEL;
use gpui_design_system::{Button, Toast, fade, hoverable, palette, presence, space, toast};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, TestSupportExt as _, Window, div, px,
};

use super::conversation::ConversationView;
use super::follow::{Follow, Reader};
use super::reply::NOT_SENT;
use super::{Chose, SessionPage, THE_CONVERSATION};
use crate::actions::Command;
use crate::session_link::{self, SessionLink, TreeAgent};

/// A launch of another machine than the page's, as its row in the Agents list names it.
#[derive(Clone, Debug, PartialEq)]
pub struct Launch {
    /// Its row's key among the Agents: the page's `shown` while it is shown.
    pub key: String,
    /// Its id on its machine.
    pub agent: String,
    /// The agent of the page's tree that launched it.
    pub launcher: String,
    pub title: String,
    /// A session launched to last (a led session), which the user writes to, not a child.
    pub lasting: bool,
}

/// A launch of another machine shown in the page, and the link that reads it there.
pub(super) struct Aside {
    pub(super) launch: Launch,
    /// Its machine (`None`: this one), whose answers to what it asks are the page's.
    pub(super) machine: Option<String>,
    /// Its machine's actions, and where its conversation is read.
    asks: crate::actions::Actions,
    pub(super) follow: Follow,
    pub(super) link: SessionLink,
    /// It, as its machine's tree says it: its state and the questions it asks its launcher;
    /// `None` before it is read.
    pub(super) agent: Option<TreeAgent>,
    /// The decisions on requests its conversation says: numbers of its machine, never mixed
    /// with those of the page's.
    pub(super) decisions: HashMap<u64, String>,
}

impl SessionPage {
    /// The launch of another machine the page shows, as its row names it.
    pub fn aside(&self) -> Option<&Launch> {
        self.aside.as_ref().map(|aside| &aside.launch)
    }

    /// Shows `launch`, an agent the session launched on another machine than the page's, as an
    /// agent of its own tree is shown (#1537): the panel stays, its conversation is read on its
    /// machine (`asks` and `follow` are that machine's), and Stop goes there.
    pub fn show_launch(
        &mut self,
        machine: Option<String>,
        launch: Launch,
        (asks, follow): (crate::actions::Actions, Follow),
        cx: &mut Context<Self>,
    ) {
        if self
            .aside
            .as_ref()
            .is_some_and(|aside| aside.launch == launch)
        {
            return;
        }
        self.launches
            .insert(launch.key.clone(), (machine.clone(), launch.clone()));
        self.leave_panels(cx);
        self.unchecked = false;
        self.shown = launch.key.clone();
        self.pages = 1;
        self.read = false;
        let parent = Some(self.said_name(&launch.launcher));
        let page = cx.entity().downgrade();
        let (shown, name, project) = (
            launch.key.clone(),
            launch.title.clone(),
            self.opened.project.clone(),
        );
        self.conversation =
            cx.new(|cx| ConversationView::new(page, &shown, name, parent, project, cx));
        self.place_talk(cx);
        self.rail
            .update(cx, |rail, cx| rail.set_selected(shown.clone(), cx));
        // Its runs name it by its id on its machine, not by its row's key: they stay listed while
        // it is shown, as those of a session of this machine do.
        self.commands(cx)
            .update(cx, |list, cx| list.show_agent(&launch.agent, cx));
        let link = session_link::spawn_conversation(
            follow.connect.clone(),
            follow.updates.clone(),
            launch.agent.clone(),
            follow.ghost.clone(),
            follow.heard.clone(),
        );
        // What the link before said of its own follow is no longer what is shown.
        self.behind = None;
        self.unread.remove(&Reader::Aside);
        let key = launch.key.clone();
        self.aside = Some(Aside {
            launch,
            machine,
            asks,
            follow,
            link,
            agent: None,
            decisions: HashMap::new(),
        });
        self.refresh_conversation(cx);
        cx.emit(Chose(key));
        cx.notify();
    }

    /// The launch of another machine the page showed under `key`, and its machine: the window's
    /// history shows it again.
    pub fn launch_shown(&self, key: &str) -> Option<(Option<String>, Launch)> {
        self.launches.get(key).cloned()
    }

    /// Whether an answer of `machine` (`None`: this one) about `session` is for what the page
    /// shows in its place: the launch of another machine than its own it shows.
    pub fn shows_launch(&self, machine: Option<&str>, session: &str) -> bool {
        self.aside.as_ref().is_some_and(|aside| {
            aside.machine.as_deref() == machine && aside.launch.agent == session
        })
    }

    /// `machine` is no longer the user's: a launch of it shown gives its place to the root, and
    /// the history finds none of it.
    pub fn forget_launches_of(&mut self, machine: &str, cx: &mut Context<Self>) {
        self.launches
            .retain(|_, (of, _)| of.as_deref() != Some(machine));
        if self
            .aside
            .as_ref()
            .is_some_and(|aside| aside.machine.as_deref() == Some(machine))
        {
            let root = self.opened.id.clone();
            self.show(&root, cx);
        }
    }

    /// The actions that reach the agent shown, and its id there: those of its machine for a
    /// launch of another machine, the page's own otherwise.
    pub(crate) fn shown_there(&self) -> (&crate::actions::Actions, String) {
        match &self.aside {
            Some(aside) => (&aside.asks, aside.launch.agent.clone()),
            None => (&self.asks, self.shown.clone()),
        }
    }

    /// What the machine of the agent shown answered to its Stop: a refusal is said.
    pub fn stop_answered(&mut self, refused: Option<String>, cx: &mut Context<Self>) {
        if let Some(why) = refused {
            toast(Toast::failure(NOT_STOPPED).detail(why), cx);
        }
    }

    /// Whether a launch of `machine` whose id there is `session` is one whose requests the page
    /// holds: what its machine answers to them comes to the page.
    pub fn watches_launch(&self, machine: Option<&str>, session: &str) -> bool {
        self.watches
            .values()
            .any(|w| w.machine.as_deref() == machine && w.agent == session)
    }
}

impl SessionPage {
    /// The session launched to last shown in the page, which the user writes to (#1696): the row
    /// its composer is kept under, its id on its machine and that machine. `None` for the root
    /// and a child.
    pub(super) fn lasting_shown(&self) -> Option<(String, String, Option<String>)> {
        self.lasting_launch()
            .map(|(row, agent, machine, _)| (row, agent, machine))
    }

    /// [`SessionPage::lasting_shown`], with its project as its tree says it (empty before its tree
    /// is read).
    fn lasting_launch(&self) -> Option<(String, String, Option<String>, String)> {
        let (agent, machine, project) = match &self.aside {
            Some(aside) => {
                if !aside.launch.lasting {
                    return None;
                }
                let project = aside
                    .agent
                    .as_ref()
                    .map(|agent| agent.project.clone())
                    .unwrap_or_default();
                (aside.launch.agent.clone(), aside.machine.clone(), project)
            }
            None => {
                let found = self
                    .tree
                    .iter()
                    .find(|a| a.id == self.shown && a.lasting)
                    .filter(|_| self.shown != self.opened.id)?;
                (
                    self.shown.clone(),
                    self.machine.clone(),
                    found.project.clone(),
                )
            }
        };
        let row = match &machine {
            Some(machine) => crate::model::elsewhere_id(machine, &agent),
            None => agent.clone(),
        };
        Some((row, agent, machine, project))
    }

    /// The composer of the session launched to last shown, asked of the shell once it shows.
    pub(super) fn ask_launched_reply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((row, agent, machine, project)) = self.lasting_launch() else {
            return;
        };
        let made = self
            .launched_reply
            .as_ref()
            .is_some_and(|reply| reply.read(cx).session() == agent);
        if made || self.asking_reply {
            return;
        }
        self.asking_reply = true;
        let shell = self.shell.clone();
        cx.defer_in(window, move |this, window, cx| {
            this.asking_reply = false;
            let Ok(reply) = shell.update(cx, |shell, cx| {
                shell.launched_reply(&row, &agent, &project, machine, window, cx)
            }) else {
                return;
            };
            this._launched_reply = Some(cx.observe(&reply, |this, _, cx| {
                this.launched_sent(cx);
            }));
            let raised = this.over.is_some();
            reply.update(cx, |reply, cx| reply.set_raised(raised, cx));
            this.launched_reply = Some(reply);
            cx.notify();
        });
    }

    /// A message sent from the composer of a launched session leaves it once the daemon took it:
    /// the conversation shows it when it is recorded. One refused says why.
    fn launched_sent(&mut self, cx: &mut Context<Self>) {
        let Some(reply) = self.launched_reply.clone() else {
            return;
        };
        let answered: Vec<(u64, Option<String>)> = reply
            .read(cx)
            .pending()
            .iter()
            .filter(|p| p.accepted.is_some() || p.refused.is_some())
            .map(|p| (p.key, p.refused.clone()))
            .collect();
        for (key, refused) in answered {
            reply.update(cx, |reply, cx| reply.resolve(key, cx));
            if let Some(why) = refused {
                toast(Toast::failure(NOT_SENT).detail(why), cx);
            }
        }
    }

    /// The agent that launched the agent shown, by the name the page gives it: `None` while the
    /// root is shown.
    pub fn launcher(&self) -> Option<String> {
        if let Some(aside) = &self.aside {
            return Some(aside.launch.launcher.clone());
        }
        (self.shown != self.opened.id)
            .then(|| self.parent_of(&self.shown))
            .flatten()
    }

    pub(super) fn launcher_name(&self) -> String {
        self.launcher()
            .map(|id| self.said_name(&id))
            .unwrap_or_else(|| THE_CONVERSATION.to_owned())
    }

    /// Why Stop is not offered for the agent shown, `None` while it runs and can be stopped.
    pub fn stop_refusal(&self) -> Option<&'static str> {
        let state = match &self.aside {
            Some(aside) => aside.agent.as_ref()?.state.as_str(),
            None => self
                .tree
                .iter()
                .find(|a| a.id == self.shown)?
                .state
                .as_str(),
        };
        matches!(state, "ended" | "failed").then_some("It has ended.")
    }

    /// Stop in the bar of an agent the session launched: it is stopped, with what it launched,
    /// on its own machine, and its launcher is told.
    /// One of a bot's agents stopped from its "⋯" in the rail.
    pub fn stop_agent(&mut self, agent: &str, _: &mut Context<Self>) {
        self.asks.send(Command::Stop {
            session: agent.to_owned(),
        });
    }

    pub fn stop_shown(&mut self, _: &mut Context<Self>) {
        if self.shown == self.opened.id || self.stop_refusal().is_some() {
            return;
        }
        // A launch of another machine is stopped there, as one of the page's own machine is
        // here.
        let (asks, session) = self.shown_there();
        asks.send(Command::Stop { session });
    }

    /// "launched by <launcher>" in the header while an agent the session launched is shown: a
    /// link that opens its launcher. It unfolds and fades in, and folds away with the agent.
    pub(super) fn launched_by(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let launcher = self.launcher();
        let link = launcher.map(|id| {
            let said = SharedString::from(self.said_name(&id));
            let label = SharedString::from(format!("launched by {said}"));
            let link = div()
                .id("session-launched-by-link")
                .flex()
                .gap(space::XS)
                .mono_code()
                .cursor_pointer()
                .aria_label(SharedString::from(format!("launched by {said}")))
                .child(div().text_color(p.faint).child("launched by"))
                .child(
                    div()
                        .id("session-launched-by-name")
                        .text_ellipsis()
                        .overflow_hidden()
                        .child(said),
                )
                .presses(cx.listener(move |this, _, _, cx| this.select(&id, cx)));
            div()
                .id(LAUNCHED_BY)
                .noted(label)
                .child(hoverable(link, move |d, t| {
                    d.text_color(mix(p.mute, p.text, t))
                }))
                .test_support()
        });
        let shown = link.is_some();
        presence(
            "session-launched-by-block",
            shown,
            div().min_w_0().children(link),
        )
        .into_any_element()
    }

    /// What the bar in place of the composer says of a root that is a child of an agent of
    /// another machine: `None` for a session of the user's.
    pub fn child_text(&self) -> Option<String> {
        self.opened.child_of.as_ref().map(|parent| {
            format!(
                "This conversation is a helper of {parent}, which launched it from there: only \
                 its parent writes to it."
            )
        })
    }

    /// In place of the composer while a sub-agent is read: it belongs to the conversation. And
    /// while the conversation is a child of an agent of another machine: it belongs to that agent,
    /// and there is nothing here to go back to.
    pub(super) fn read_only(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let (said, back) = self.read_only_text().unwrap_or_default();
        let root = self.opened.id.clone();
        div()
            .id("read-only")
            .flex()
            .items_center()
            .gap(space::MD)
            .border_1()
            .border_dashed()
            .border_color(p.line2)
            .rounded(radius::CARD)
            .pl(space::LG)
            .pr(space::MD)
            .py(space::MD)
            .text_interface()
            .text_color(p.mute)
            .reads(said.clone())
            .child(div().flex_1().min_w_0().child(SharedString::from(said)))
            .when(!back.is_empty(), |d| {
                // Stop, secondary, says why it is not offered when the agent does not run.
                let mut stop = Button::secondary(STOP_SHOWN, "Stop")
                    .on_click(cx.listener(|this, _, _, cx| this.stop_shown(cx)));
                if let Some(why) = self.stop_refusal() {
                    stop = stop.disabled(true).tooltip(why);
                }
                d.child(stop)
                    .child(Button::quiet("back-to-root", back).on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.select(&root, cx);
                        },
                    )))
            })
            .test_support()
    }
}

/// The session of `tree`, whose root is `root`, an agent works in: the nearest session launched
/// to last at or above it, else the root's.
pub(super) fn session_of<'a>(tree: &'a [TreeAgent], root: &'a str, mut agent: &'a str) -> &'a str {
    for _ in 0..=tree.len() {
        if agent == root {
            break;
        }
        let Some(found) = tree.iter().find(|a| a.id == agent) else {
            break;
        };
        if found.lasting {
            return agent;
        }
        let Some(parent) = found.parent.as_deref() else {
            break;
        };
        agent = parent;
    }
    root
}

/// The element id of "launched by <launcher>" in the header of an agent the session launched.
pub const LAUNCHED_BY: &str = "session-launched-by";

/// What the bar of an agent the session launched adds while its question waits for its launcher.
pub const LAUNCHER_ANSWERS: &str =
    "Its launcher answers at the end of its turn; you can answer here too.";

/// The element id of Stop in the bar of an agent the session launched.
pub const STOP_SHOWN: &str = "stop-shown";

/// The toast of a Stop of an agent the session launched that its machine refused.
pub const NOT_STOPPED: &str = "The agent was not stopped";

/// What a led session's page says above its composer, before its pilot's name.
/// The line above a led session's composer: it names no session, whose title would make it a
/// paragraph.
pub const LED_NOTE: &str = "Your messages go straight to this session; its parent is not asked.";

impl SessionPage {
    /// Who leads the session (`reports to …`) or started it (`started by …`), small, beside its
    /// place; it fades and narrows away when the session is detached.
    pub(super) fn by_line(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let said = match (&self.opened.led_by, &self.opened.started_by) {
            (Some(by), _) => Some((by.clone(), "session-led-by")),
            (None, Some(by)) => Some((by.clone(), "session-started-by")),
            (None, None) => None,
        };
        if let Some((said, id)) = &said {
            self.by_said = (SharedString::from(said.clone()), id);
        }
        let t = fade("session-by-line", said.is_some(), PANEL, window, cx);
        if t <= 0.0 {
            return div().into_any_element();
        }
        let (said, id) = self.by_said.clone();
        let p = palette(cx);
        div()
            .min_w_0()
            .overflow_hidden()
            .opacity(t)
            .when(t < 1.0, |d| d.max_w(px(320. * t)))
            .text_detail()
            .text_color(p.faint)
            // The title on one line, cut, in emphasis: never a sentence wrapped around it.
            .child(gpui_design_system::quoted(
                id,
                match id {
                    "session-led-by" => "reports to ",
                    _ => "started by ",
                },
                &said,
                "",
                window,
                cx,
            ))
            .into_any_element()
    }
}

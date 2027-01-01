//! What came of something asked of the daemon, given to the page that asked.

use crate::state::{AgentState, Status};

use gpui_design_system::{Toast, toast};
use gpui_kit::{App, AppContext as _, Context, Entity, Window};

use super::sessions::JustStarted;
use super::{NOT_STARTED, Selection, Shell, now_ms};
use crate::actions::{Command, Goes, Outcome, RunFrom};
use crate::end_led::LedEnd;
use crate::kept::DraftKey;
use crate::sentences::say;

/// What says that `name` is hidden on this machine, `show` showing it again.
fn hidden_said(name: &str, show: impl Fn(&mut Window, &mut App) + 'static) -> Toast {
    Toast::success(say!("shell.hidden", name = name))
        .detail(say!("shell.hidden_where"))
        .icon(crate::glyphs::SHOW)
        .undo(say!("common.undo"), show)
}

/// A save of a project's settings that was refused: the project, what says so when its page is
/// gone, and why.
pub(super) fn refused_save(outcome: &Outcome) -> Option<(&str, String, String)> {
    let (project, said, why) = match outcome {
        Outcome::ProjectSettings {
            project,
            read: Err(why),
            saved: Some(asked),
            ..
        } => (project, asked.what.refused(project), why),
        Outcome::Convention {
            project,
            saved: Err(why),
            asked,
            ..
        } => (project, asked.what.refused(project), why),
        Outcome::CommitChecks {
            project,
            read: Err(why),
            saved: Some((repository, _)),
            ..
        } => (
            project,
            crate::commit_checks::refused(project, repository),
            why,
        ),
        Outcome::MessageChecks {
            project,
            saved: Err(why),
            ..
        } => (project, crate::message_checks::refused(project), why),
        Outcome::WorkspacesFolder {
            project: Some(project),
            written: Some(_),
            shown: Err(why),
            ..
        } => (
            project,
            crate::workspaces_folder::refused(Some(project.as_str())),
            why,
        ),
        Outcome::SetupWritten {
            project,
            asked,
            refused: Some(why),
            ..
        } => (project, asked.what.refused().to_owned(), why),
        _ => return None,
    };
    Some((project, said, why.clone()))
}

/// The key of the toast of notification `id` of `machine` (`None`: this one).
pub(super) fn toast_of(id: u64, machine: Option<&str>) -> String {
    match machine {
        Some(machine) => format!("notification-{id}@{machine}"),
        None => format!("notification-{id}"),
    }
}

/// The id a session of `machine` (`None`: this one) has there, from the one its row has here.
pub(super) fn own_id<'a>(session: &'a str, machine: Option<&str>) -> &'a str {
    machine
        .and_then(|machine| session.strip_suffix(machine)?.strip_suffix('@'))
        .unwrap_or(session)
}

impl Shell {
    /// The local services of the machine whose answer is taken.
    fn local_services(&self, cx: &App) -> Entity<crate::services::ServicesPage> {
        self.settings.read(cx).services().clone()
    }

    /// What came of something asked of the daemon.
    pub(super) fn done(&mut self, outcome: Outcome, window: &mut Window, cx: &mut Context<Self>) {
        // Its page gave way to another project's.
        if let Some((project, said, why)) = refused_save(&outcome)
            && self.settings_of_project(project, cx).is_none()
        {
            toast(Toast::failure(said).detail(why), cx);
            return;
        }
        match outcome {
            Outcome::Details(details) => {
                // Read by the project page in front (taken aside, they were dropped): its
                // machine's pull requests are not this machine's of the same name (#1271).
                self.read_pulls(self.front.clone(), &details, cx);
                if let Some(page) = self.main.read(cx).project_page().cloned() {
                    page.update(cx, |page, cx| page.set_details(&details, cx));
                }
            }
            // The session opens only if the user is still on the page they started it from.
            Outcome::Started {
                project,
                agent,
                title,
                stand_in,
            } => {
                let place = self
                    .composer_of(&project)
                    .and_then(|composer| composer.read(cx).sending_place());
                if let Some(composer) = self.composer_of(&project).cloned()
                    && let Some(used) =
                        composer.update(cx, |composer, cx| composer.started(window, cx))
                {
                    self.last_pick = Some(used);
                }
                // Another machine's session is a row of the one list: it is there at once.
                let row = match self.answering.clone() {
                    None => agent.clone(),
                    Some(machine) => {
                        let row = crate::model::elsewhere_id(&machine, &agent);
                        self.started_there.push((
                            machine,
                            crate::machines::Listed {
                                id: agent.clone(),
                                title: title.clone(),
                                project: project.clone(),
                                state: "running".to_owned(),
                                exchanged_at: now_ms(),
                                created_at: now_ms(),
                                pilot: None,
                                pilot_elsewhere: None,
                                line: serde_json::Value::Null,
                                subscriptions: serde_json::Value::Null,
                                sub_agents: serde_json::Value::Null,
                                routine: false,
                            },
                        ));
                        row
                    }
                };
                // The page that stood in for it is the session's now, the same page (#1579),
                // whichever machine's pages are in front: the user finds it again there.
                let standing = self.standing_in(stand_in.as_deref(), cx);
                let from_project = self.selected == Some(Selection::Project(project.clone()));
                let mut on_it = false;
                if standing.is_some() || (self.pages_shown() && from_project) {
                    let status = cx.new(|_| Status::new(AgentState::Running));
                    self.just_started = Some(JustStarted {
                        row: row.clone(),
                        title: title.clone(),
                        project: project.clone(),
                        place: place.flatten(),
                        status: status.clone(),
                    });
                    if let Some(page) = standing {
                        self.standing.retain(|standing| *standing != page);
                        let was = Selection::Session(page.read(cx).id().to_owned());
                        on_it = self.selected.as_ref() == Some(&was);
                        self.history.rename(&was, &Selection::Session(row.clone()));
                        let machine = page.read(cx).machine().map(str::to_owned);
                        let reply = self.reply_for(&row, &agent, &project, machine, window, cx);
                        // What the user typed meanwhile follows the session.
                        if let Some(typed) = page.read(cx).reply().cloned() {
                            reply.update(cx, |reply, cx| reply.take_from(&typed, window, cx));
                        }
                        let dock = page.read(cx).ask_dock().clone();
                        page.update(cx, |page, cx| {
                            page.set_title(&title, &title, cx);
                            page.started(&agent, reply, status, cx)
                        });
                        self.docks.insert(row.clone(), dock);
                        self.kept_pages.insert(row.clone(), page.clone());
                        self.chose_on(&page, &row, cx);
                    }
                }
                // Only on the page shown: one of a machine not in front is not left meanwhile.
                if self.pages_shown() && (on_it || from_project) {
                    if self.answering.is_some()
                        && let Some(last) = self.read.clone()
                    {
                        let merged = self.with_elsewhere(last, cx);
                        self.show(merged, window, cx);
                    }
                    self.open(Selection::Session(row), window, cx);
                }
            }
            Outcome::NotStarted {
                project,
                why,
                stand_in,
            } => {
                if let Some(composer) = self.composer_of(&project).cloned() {
                    composer.update(cx, |composer, cx| composer.not_started(&why, cx));
                }
                // The page that stood in for it says why, where the answer would have come, shown
                // or not: the user finds it there.
                if let Some(page) = self.standing_in(stand_in.as_deref(), cx) {
                    page.update(cx, |page, cx| page.not_started(&why, cx));
                    gpui_design_system::toast(
                        gpui_design_system::Toast::failure(NOT_STARTED).detail(why),
                        cx,
                    );
                }
            }
            Outcome::ImageRead {
                session,
                name,
                image,
            } => {
                // The page that asked: of the machine that answered, shown or kept.
                let machine = self.answering.clone();
                let page = self
                    .session_page
                    .iter()
                    .chain(self.kept_pages.values())
                    .find(|page| {
                        let page = page.read(cx);
                        page.machine() == machine.as_deref() && page.shown() == session
                    })
                    .cloned();
                if let Some(page) = page {
                    page.update(cx, |page, cx| page.picture_read(name, image, cx));
                }
            }
            Outcome::VaultAccepted { ask, done, refused } => {
                let toast = match refused {
                    // Refused (the Save's checks): Accept may be pressed again, or Edit.
                    Some(why) => {
                        self.dismissing.remove(&(self.pages_machine(), ask));
                        gpui_design_system::Toast::failure("The proposal was not accepted")
                            .detail(why)
                    }
                    // Taken, the card folds away.
                    None => gpui_design_system::Toast::success(done),
                };
                cx.notify();
                gpui_design_system::toast(toast, cx);
            }
            Outcome::VaultDismissed { ask, refused } => {
                if let Some(why) = refused {
                    // Refused: Dismiss may be pressed again. Taken, the card folds away.
                    self.dismissing.remove(&(self.pages_machine(), ask));
                    cx.notify();
                    gpui_design_system::toast(
                        gpui_design_system::Toast::failure("The request was not dismissed")
                            .detail(why),
                        cx,
                    );
                }
            }
            Outcome::QuestionAnswered {
                session,
                seq,
                delivery,
                refused,
            } => {
                // Kept by the window, not the page: a page opened again knows it was sent.
                if refused.is_none() {
                    crate::question_card::answers_sent(&session, seq, delivery, cx);
                }
                // The page of the session, or the one that shows the agent it launched that asked.
                if let Some(page) = self.session_page.clone().filter(|page| {
                    let page = page.read(cx);
                    page.id() == session || page.shown() == session
                }) {
                    page.update(cx, |page, cx| {
                        page.question_answered(seq, refused, window, cx)
                    });
                } else if let Some(why) = refused {
                    // Answered from its toast, its page not open.
                    let toast = gpui_design_system::Toast::failure("The question was not answered");
                    gpui_design_system::toast(toast.detail(why), cx);
                }
            }
            Outcome::Replied {
                session,
                key,
                answer,
            } => {
                if let Some(reply) = self.replies.get(&self.row_answered(&session)).cloned() {
                    reply.update(cx, |reply, cx| reply.replied(key, answer, cx));
                }
            }
            Outcome::FileForgotten => {}
            Outcome::Unqueued {
                session,
                delivery,
                edit,
                taken,
            } => {
                let queued = self
                    .session_page
                    .clone()
                    .filter(|page| page.read(cx).id() == session);
                let queued = queued.map(|page| page.read(cx).queued().clone());
                // Gone from the queue whether it was taken back, or the root read it first.
                let left = match &taken {
                    Ok(_) => true,
                    Err(why) => why == crate::queued::ALREADY_READ,
                };
                if let Some(queued) = queued {
                    queued.update(cx, |list, cx| list.answered(&delivery, left, cx));
                }
                match taken {
                    Ok((text, pictures, quotes)) if edit => {
                        if let Some(reply) = self.replies.get(&self.row_answered(&session)).cloned()
                        {
                            reply.update(cx, |reply, cx| {
                                reply.restore(&text, pictures, quotes, window, cx)
                            });
                        }
                    }
                    Ok(_) => {}
                    Err(why) => gpui_design_system::toast(
                        crate::queued::refused_toast(&why, "The message was not taken back"),
                        cx,
                    ),
                }
            }
            Outcome::SentNow {
                session,
                delivery,
                refused,
            } => {
                let queued = self
                    .session_page
                    .clone()
                    .filter(|page| page.read(cx).id() == session);
                if let Some(queued) = queued.map(|page| page.read(cx).queued().clone()) {
                    let left = refused.as_deref() == Some(crate::queued::ALREADY_READ);
                    queued.update(cx, |list, cx| list.answered(&delivery, left, cx));
                }
                if let Some(why) = refused {
                    gpui_design_system::toast(
                        crate::queued::refused_toast(&why, "The message was not sent now"),
                        cx,
                    );
                }
            }
            Outcome::Stopped { session, refused } => {
                self.sidebar.update(cx, |sidebar, cx| {
                    sidebar.answered(&session, refused.clone(), cx)
                });
                if let Some(page) = self.session_page.clone()
                    && page.read(cx).id() == session
                {
                    page.update(cx, |page, cx| page.end_answered(refused, cx));
                } else if let Some(page) = self.session_page.clone()
                    && page.read(cx).shown() == session
                {
                    // An agent the session launched, stopped from its page: the page says it.
                    page.update(cx, |page, cx| page.stop_answered(refused, cx));
                }
            }
            Outcome::EndingRead { session, read } => {
                // A read that failed lists nothing: the sentence says what ends.
                let led = read.map(|read| LedEnd::read(&read)).unwrap_or_default();
                self.sidebar.update(cx, |sidebar, cx| {
                    sidebar.led_read(&session, led.clone(), cx)
                });
                if let Some(page) = self.session_page.clone()
                    && page.read(cx).id() == session
                {
                    page.update(cx, |page, cx| page.led_read(led, cx));
                }
            }
            Outcome::Resumed { session, refused } => {
                self.sidebar.update(cx, |sidebar, cx| {
                    sidebar.answered(&session, refused.clone(), cx)
                });
                if let Some(page) = self.session_page.clone()
                    && page.read(cx).id() == session
                {
                    page.update(cx, |page, cx| page.resumed(refused, cx));
                }
            }
            Outcome::ProjectHidden { name, hide, result } => match result {
                Ok(hidden) => {
                    self.project_hides_pending = self.project_hides_pending.saturating_sub(1);
                    // Shown again, it is back in the list.
                    if hide {
                        let (shell, again) = (cx.entity().downgrade(), name.clone());
                        toast(
                            hidden_said(&name, move |window, cx| {
                                shell
                                    .update(cx, |shell, cx| shell.show_project(&again, window, cx))
                                    .ok();
                            }),
                            cx,
                        );
                    }
                    // The daemon's list is the truth (another window may have hidden another),
                    // once no hide or show of this window waits for its answer.
                    if self.project_hides_pending == 0 && self.hidden != hidden {
                        self.hidden = hidden;
                        self.rearrange(window, cx);
                        self.hidden_changed(window, cx);
                    }
                }
                Err(why) => {
                    self.project_hides_pending = self.project_hides_pending.saturating_sub(1);
                    // What the window showed at once is taken back.
                    match hide {
                        true => self.hidden.retain(|hidden| *hidden != name),
                        false if !self.is_hidden(&name) => self.hidden.push(name.clone()),
                        false => {}
                    }
                    self.rearrange(window, cx);
                    self.hidden_changed(window, cx);
                    gpui_design_system::toast(
                        gpui_design_system::Toast::failure(match hide {
                            true => "Not hidden",
                            false => "Not shown again",
                        })
                        .detail(why),
                        cx,
                    );
                }
            },
            Outcome::HiddenRead {
                serial,
                hidden,
                bots,
            } => {
                // While a hide or a show waits for its answer, that answer gives the list.
                let projects = hidden
                    .filter(|hidden| self.project_hides_pending == 0 && *hidden != self.hidden);
                let bots =
                    bots.filter(|bots| self.bot_hides_pending == 0 && *bots != self.hidden_bots);
                if serial == self.hidden_serial && (projects.is_some() || bots.is_some()) {
                    if let Some(hidden) = projects {
                        self.hidden = hidden;
                    }
                    let before = match bots {
                        Some(bots) => std::mem::replace(&mut self.hidden_bots, bots),
                        None => self.hidden_bots.clone(),
                    };
                    self.rearrange(window, cx);
                    self.hidden_changed(window, cx);
                    self.leave_newly_hidden_bot(&before, window, cx);
                }
            }
            Outcome::BotHidden {
                id,
                name,
                hide,
                quiet,
                result,
            } => match result {
                Ok(hidden) => {
                    self.bot_hides_pending = self.bot_hides_pending.saturating_sub(1);
                    if hide && !quiet {
                        let (shell, again) = (cx.entity().downgrade(), id.clone());
                        toast(
                            hidden_said(&name, move |window, cx| {
                                shell
                                    .update(cx, |shell, cx| shell.show_bot(&again, window, cx))
                                    .ok();
                            }),
                            cx,
                        );
                    }
                    // The daemon's list is the truth (another window may have hidden another),
                    // once no hide or show of this window waits for its answer.
                    if self.bot_hides_pending == 0 && self.hidden_bots != hidden {
                        let before = std::mem::replace(&mut self.hidden_bots, hidden);
                        self.hidden_changed(window, cx);
                        self.leave_newly_hidden_bot(&before, window, cx);
                    }
                }
                // A removed bot's id left behind is no row: nothing to take back or say.
                Err(_) if quiet => {
                    self.bot_hides_pending = self.bot_hides_pending.saturating_sub(1);
                }
                Err(why) => {
                    self.bot_hides_pending = self.bot_hides_pending.saturating_sub(1);
                    // What the window showed at once is taken back.
                    match hide {
                        true => self.hidden_bots.retain(|hidden| *hidden != id),
                        false if !self.is_bot_hidden(&id) => self.hidden_bots.push(id.clone()),
                        false => {}
                    }
                    self.hidden_changed(window, cx);
                    gpui_design_system::toast(
                        gpui_design_system::Toast::failure(match hide {
                            true => "Not hidden",
                            false => "Not shown again",
                        })
                        .detail(why),
                        cx,
                    );
                }
            },
            Outcome::WakeRemoved { refused } => {
                if let Some(why) = refused {
                    toast(Toast::failure(say!("coming.not_removed")).detail(why), cx);
                }
            }
            Outcome::WakeChanged { refused } => {
                if let Some(why) = refused {
                    toast(
                        Toast::failure(say!("coming.change.refused")).detail(why),
                        cx,
                    );
                }
            }
            Outcome::Listened { act, refused } => {
                if let Some(why) = refused {
                    toast(Toast::failure(act.refused()).detail(why), cx);
                }
            }
            // Its row shows it.
            Outcome::Renamed { refused } => {
                if let Some(why) = refused {
                    toast(Toast::failure("Session not renamed").detail(why), cx);
                }
            }
            Outcome::Pinned { pinned, refused } => {
                if let Some(why) = refused {
                    let said = match pinned {
                        true => "Session not pinned",
                        false => "Session not unpinned",
                    };
                    toast(Toast::failure(said).detail(why), cx);
                }
            }
            Outcome::Detached { from, refused } => gpui_design_system::toast(
                match refused {
                    None => {
                        gpui_design_system::Toast::success("Yours alone now, no longer tied to ")
                            .quoted_title(&from)
                    }
                    Some(why) => gpui_design_system::Toast::failure("Still tied to ")
                        .quoted_title(&from)
                        .detail(why),
                },
                cx,
            ),
            Outcome::ToolsReloaded {
                session,
                after_turn,
                refused,
            } => {
                if let Some(page) = self.session_page.clone()
                    && page.read(cx).id() == session
                {
                    page.update(cx, |page, cx| page.tools_reloaded(after_turn, refused, cx));
                } else if let Some(why) = refused {
                    gpui_design_system::toast(
                        gpui_design_system::Toast::failure(crate::session::NOT_RELOADED)
                            .detail(why),
                        cx,
                    );
                }
            }
            Outcome::QuotaResumed { session, refused } => {
                if let Some(reply) = self.replies.get(&self.row_answered(&session)) {
                    let limit = reply.read(cx).limit().clone();
                    limit.update(cx, |limit, cx| limit.chosen(refused, cx));
                }
            }
            Outcome::QuotaTried { session, refused } => {
                if let Some(reply) = self.replies.get(&self.row_answered(&session)) {
                    let limit = reply.read(cx).limit().clone();
                    limit.update(cx, |limit, cx| limit.tried(refused, cx));
                }
            }
            Outcome::GoesOn { session, went } => {
                if let Some(reply) = self.replies.get(&self.row_answered(&session)) {
                    let limit = reply.read(cx).limit().clone();
                    limit.update(cx, |limit, cx| limit.went_on(&went, cx));
                }
                let said = match went {
                    // Its bar says it.
                    Ok((_, Goes::Now)) => None,
                    Ok((on, Goes::NextTurn)) => Some(
                        gpui_design_system::Toast::success(format!("Continues on {on}"))
                            .detail("With its next turn"),
                    ),
                    Ok((on, Goes::Stays)) => {
                        Some(gpui_design_system::Toast::success(format!("Stays on {on}")))
                    }
                    Err(why) => Some(
                        gpui_design_system::Toast::failure(
                            flottille_protocol::usage_limits::NOT_CONTINUED,
                        )
                        .detail(why),
                    ),
                };
                if let Some(said) = said {
                    gpui_design_system::toast(said, cx);
                }
            }
            Outcome::WaitingRead { session, read } => {
                if let Some(reply) = self.replies.get(&self.row_answered(&session)) {
                    let limit = reply.read(cx).limit().clone();
                    limit.update(cx, |limit, cx| limit.waiting_read(read, cx));
                }
            }
            Outcome::ModeSet { session, refused } => {
                if let Some(reply) = self.replies.get(&self.row_answered(&session)) {
                    let mode = reply.read(cx).mode.clone();
                    mode.update(cx, |mode, cx| mode.answered(refused, cx));
                }
            }
            Outcome::OptionsSet { session, refused } => {
                if let Some(reply) = self.replies.get(&self.row_answered(&session)) {
                    let options = reply.read(cx).options().clone();
                    options.update(cx, |options, cx| options.answered(refused, cx));
                }
            }
            Outcome::RunAnswered { session, answer } => {
                if let Some(page) = self.session_page.clone()
                    && page.read(cx).id() == session
                {
                    page.update(cx, |page, cx| page.command_answered(answer, cx));
                }
            }
            Outcome::LineChecked { session, ask, read } => {
                if let Some(page) = self.session_page.clone()
                    && page.read(cx).id() == session
                {
                    page.update(cx, |page, cx| page.line_checked(ask, read, cx));
                }
            }
            Outcome::LineStarted {
                session,
                ask,
                started,
            } => {
                if let Some(page) = self.session_page.clone()
                    && page.read(cx).id() == session
                {
                    page.update(cx, |page, cx| page.line_started(ask, started, cx));
                }
            }
            // Asked once for each, unless the daemon could not: the next look asks again.
            Outcome::NotificationsRead { failed } => {
                if failed {
                    self.marked.clear();
                }
            }
            Outcome::BrowserRefreshed => {}
            Outcome::BrowserShown { session, refused } => {
                if let Some(page) = self.session_page.clone()
                    && page.read(cx).id() == session
                {
                    page.update(cx, |page, cx| page.browser_answered(refused, cx));
                }
            }
            Outcome::SubscriptionCancelled { session, refused } => {
                if let Some(page) = self.session_page.clone()
                    && page.read(cx).id() == session
                {
                    page.update(cx, |page, cx| page.subscription_answered(refused, cx));
                }
            }
            Outcome::ExceptionWithdrawn { session, refused } => {
                if let Some(page) = self.session_page.clone()
                    && page.read(cx).id() == session
                {
                    page.update(cx, |page, cx| page.exception_answered(refused, cx));
                }
            }
            Outcome::LeaveWithdrawn { session, refused } => {
                if let Some(page) = self.session_page.clone()
                    && page.read(cx).id() == session
                {
                    page.update(cx, |page, cx| page.leave_answered(refused, cx));
                }
            }
            Outcome::Interrupted { session, refused } => {
                if let Some(reply) = self.replies.get(&self.row_answered(&session)).cloned() {
                    reply.update(cx, |reply, cx| reply.interrupted(refused, cx));
                }
            }
            // Only for its own session's page: a page opened since has nothing to fold, and the
            // session's page, opened again, reads the decision from the daemon.
            Outcome::Answered {
                session,
                number,
                decision,
                refused,
            } => {
                if let Some(page) = self.session_page.clone()
                    && page.read(cx).id() == session
                {
                    let key = crate::session::RequestKey::page(number);
                    page.update(cx, |page, cx| page.answered(key, decision, refused, cx));
                }
            }
            Outcome::RequestShown {
                session,
                number,
                text,
            } => {
                if let Some(page) = self.session_page.clone()
                    && page.read(cx).id() == session
                {
                    let key = crate::session::RequestKey::page(number);
                    page.update(cx, |page, cx| page.request_shown(key, text, cx));
                }
            }
            Outcome::Allowing {
                session,
                number,
                at,
                step,
                why,
            } => {
                if let Some(page) = self.session_page.clone()
                    && page.read(cx).id() == session
                {
                    let key = crate::session::RequestKey::page(number);
                    page.update(cx, |page, cx| page.allowing(key, at, step, why, cx));
                }
            }
            Outcome::Providers(read, Some(providers)) => self.set_providers(read, providers, cx),
            Outcome::Providers(_, None) => {}
            Outcome::JudgeSet { refused } => {
                if refused.is_none() {
                    self.actions.send(Command::ReadProviders);
                }
                self.settings
                    .update(cx, |page, cx| page.judge_answered(refused, cx));
            }
            Outcome::NewSessionSet { refused } => {
                if refused.is_none() {
                    self.actions.send(Command::ReadProviders);
                }
                self.settings
                    .update(cx, |page, cx| page.new_session_answered(refused, cx));
            }
            Outcome::AccountWritten { asked, written } => {
                if written.is_ok() {
                    self.actions.send(Command::ReadProviders);
                }
                let section = self.settings.read(cx).accounts().clone();
                section.update(cx, |section, cx| section.written(asked, written, cx));
            }
            Outcome::TitleRule { saved, asked } => {
                if saved.is_ok() {
                    self.actions.send(Command::ReadProviders);
                }
                let section = self.settings.read(cx).title_rule().clone();
                section.update(cx, |section, cx| {
                    section.answered_global(&asked, saved, window, cx)
                });
            }
            Outcome::NewSessionModeSet { refused } => {
                if refused.is_none() {
                    // A read asked before this answer may say the mode of before: it is not taken.
                    self.providers_read = crate::providers::next_read();
                    self.actions.send(Command::ReadProviders);
                }
                self.settings
                    .update(cx, |page, cx| page.new_session_mode_answered(refused, cx));
            }
            Outcome::ProviderChecked { name, refused } => {
                if refused.is_none() {
                    self.actions.send(Command::ReadProviders);
                }
                self.settings
                    .update(cx, |page, cx| page.provider_checked(&name, refused, cx));
            }
            Outcome::ProviderSet { name, refused } => {
                // The change shows once the providers are read again: now, rather than only when
                // its event comes, since a change to what the file already said emits none.
                if refused.is_none() {
                    self.actions.send(Command::ReadProviders);
                }
                self.settings
                    .update(cx, |page, cx| page.answered(&name, refused, cx));
            }
            Outcome::ProjectSettings {
                project,
                asked_at,
                read,
                saved,
            } => {
                if let Some(page) = self.project_settings.clone()
                    && page.read(cx).name() == project
                {
                    page.update(cx, |page, cx| {
                        page.answered(asked_at, read, saved, window, cx)
                    });
                }
            }
            Outcome::Convention {
                project,
                key,
                saved,
                asked,
            } => {
                let section = self
                    .project_settings
                    .clone()
                    .filter(|page| page.read(cx).name() == project)
                    .map(|page| page.read(cx).convention(key).clone());
                if let Some(section) = section {
                    section.update(cx, |section, cx| {
                        section.answered(&asked, saved, window, cx)
                    });
                }
            }
            Outcome::CommitChecks {
                project,
                asked_at,
                read,
                saved,
            } => {
                let section = self
                    .project_settings
                    .clone()
                    .filter(|page| page.read(cx).name() == project)
                    .map(|page| page.read(cx).commit_checks().clone());
                if let Some(section) = section {
                    section.update(cx, |section, cx| {
                        section.answered(asked_at, read, saved, window, cx)
                    });
                }
            }
            Outcome::MessageChecks {
                project,
                saved,
                asked,
            } => {
                let section = self
                    .project_settings
                    .clone()
                    .filter(|page| page.read(cx).name() == project)
                    .map(|page| page.read(cx).message_checks().clone());
                if let Some(section) = section {
                    section.update(cx, |section, cx| {
                        section.answered(&asked, saved, window, cx)
                    });
                }
            }
            Outcome::Repositories {
                project,
                read,
                serial,
            } => {
                // The project settings list them when they are open on the project; the project
                // page reads them otherwise.
                let section = self
                    .settings_of_project(&project, cx)
                    .map(|page| page.read(cx).repositories().clone())
                    .or_else(|| {
                        let page = self.main.read(cx).project_page().cloned();
                        page.filter(|page| page.read(cx).name() == project)
                            .map(|page| page.read(cx).repositories().clone())
                    });
                // An answer to an older request than the last is no news, for the form either.
                if section
                    .as_ref()
                    .is_some_and(|section| !section.read(cx).is_latest(serial))
                {
                    return;
                }
                if let Ok(value) = &read
                    && let Some(form) = self.new_workspace_of(&project).cloned()
                {
                    let rules = crate::repositories::rules_of(
                        &crate::repositories::Repositories::of(value),
                    );
                    form.update(cx, |form, cx| form.set_rules(rules, cx));
                }
                if let Some(section) = section {
                    section.update(cx, |section, cx| section.answered(serial, read, window, cx));
                }
            }
            Outcome::Programs {
                project,
                read,
                serial,
            } => {
                if let Some(page) = self.settings_of_project(&project, cx) {
                    let checks = page.read(cx).programs().clone();
                    checks.update(cx, |checks, cx| checks.answered(serial, read, cx));
                }
            }
            // Detect again is the settings' own read of the repositories now.
            Outcome::ProjectChecked { .. } => {}
            Outcome::RemovalRead {
                project,
                serial,
                read,
            } => {
                if let Some(removal) = self.removal_of(&project, cx) {
                    removal.update(cx, |removal, cx| removal.answered(serial, read, cx));
                }
            }
            Outcome::ProjectRemoved { project, result } => {
                // The row of a project with no file asked it: no page is in front of it, and
                // none is left (the row folds away when the daemon no longer lists the project).
                let row_removal = self.removal_of_unconfigured(&project, cx);
                if let Some(removal) = &row_removal {
                    removal.update(cx, |removal, cx| removal.removed(result.clone(), cx));
                } else if let Some(page) = self.settings_of_project(&project, cx) {
                    let removal = page.read(cx).removal().clone();
                    removal.update(cx, |removal, cx| removal.removed(result.clone(), cx));
                } else if let Ok(done) = &result {
                    // The page was left meanwhile: what it did beside is said all the same.
                    if let Some(detail) = crate::project_removal::done_said(done) {
                        let said = format!("The project {project} was removed");
                        toast(Toast::success(said).detail(detail), cx);
                    }
                }
                // Another machine's project leaves that machine's copy, never this machine's list;
                // a page not shown is not left.
                if result.is_ok() && row_removal.is_none() {
                    self.forms.remove(&project);
                    let next = match self.answering.clone() {
                        None => {
                            self.snapshot.projects.retain(|p| p.name != project);
                            self.first_shown()
                        }
                        Some(machine) => self
                            .copies
                            .get_mut(&machine)
                            .and_then(|copy| copy.read.as_mut())
                            .and_then(|read| {
                                read.projects.retain(|p| p.name != project);
                                read.projects.first().map(|p| p.name.clone())
                            }),
                    };
                    // The machine in front's own project of that name.
                    if self.pages_shown() {
                        self.show_next(next, window, cx);
                    }
                }
            }
            Outcome::ProjectFolders { machine, read } => {
                self.add_project
                    .update(cx, |form, cx| form.folders_answered(machine, read, cx));
            }
            Outcome::ProjectDetected { seq, read, .. } => {
                self.add_project
                    .update(cx, |form, cx| form.detect_answered(seq, read, cx));
            }
            Outcome::ProjectPlaced { seq, read } => {
                self.add_project
                    .update(cx, |form, cx| form.place_answered(seq, read, cx));
            }
            Outcome::ProjectAdded { read, asked } => {
                let added = self
                    .add_project
                    .update(cx, |form, cx| form.add_answered(asked, read, window, cx));
                // Given to the form it was asked from; else its settings, on the machine it was
                // added on.
                if let Some((name, then)) = added {
                    let machine = self.answering.clone();
                    cx.defer_in(window, move |shell, window, cx| match then {
                        Some(then) => then(shell, name, window, cx),
                        None => shell.reach(machine, Selection::ProjectSettings(name), window, cx),
                    });
                }
            }
            Outcome::TicketPreview {
                project,
                ticket,
                read,
            } => {
                if let Some(form) = self.new_workspace_of(&project).cloned() {
                    form.update(cx, |form, cx| form.previewed(&ticket, read, cx));
                }
            }
            Outcome::TicketLinked {
                project,
                name,
                refused,
            } => {
                if let Some(page) = self.main.read(cx).project_page().cloned()
                    && page.read(cx).name() == project
                    && let Some(block) = page.read(cx).block(&Some(name.clone()), cx)
                {
                    block.update(cx, |block, cx| block.ticket_answered(refused.clone(), cx));
                    self.perform(Command::Details(project.clone()));
                }
                if let Some(page) = self.session_page.clone() {
                    page.update(cx, |page, cx| {
                        page.ticket_linked(&project, &name, refused, window, cx)
                    });
                }
            }
            Outcome::Commands { project, listed } => {
                // The `/` lists of the project's sessions.
                for reply in self.replies.values() {
                    reply.update(cx, |reply, cx| reply.commands_listed(&project, &listed, cx));
                }
                if let Some(page) = self.settings_of_project(&project, cx) {
                    let section = page.read(cx).commands().clone();
                    section.update(cx, |section, cx| section.listed(listed, cx));
                }
            }
            Outcome::CommandRead {
                project,
                name,
                asked,
                read,
            } => {
                if let Some(page) = self.settings_of_project(&project, cx) {
                    let section = page.read(cx).commands().clone();
                    section.update(cx, |section, cx| {
                        section.read_whole(&asked, &name, read, window, cx)
                    });
                }
            }
            Outcome::CommandWritten {
                project,
                asked,
                refused,
            } => {
                if let Some(page) = self.settings_of_project(&project, cx) {
                    let section = page.read(cx).commands().clone();
                    section.update(cx, |section, cx| section.written(asked, refused, cx));
                } else if let Some(why) = refused {
                    // Its page gave way to another project's.
                    toast(Toast::failure(asked.what.refused()).detail(why), cx);
                }
            }
            Outcome::SignIns(listed) => {
                let section = self.settings.read(cx).sign_in().clone();
                section.update(cx, |section, cx| section.listed(listed, cx));
            }
            Outcome::SignInChecked { program, answer } => {
                let section = self.settings.read(cx).sign_in().clone();
                section.update(cx, |section, cx| section.checked(&program, answer, cx));
            }
            Outcome::SignInStarted { login, answer } => {
                let section = self.settings.read(cx).sign_in().clone();
                section.update(cx, |section, cx| section.started(&login, answer, cx));
            }
            Outcome::SignInAnswered {
                login,
                what,
                refused,
            } => {
                let section = self.settings.read(cx).sign_in().clone();
                section.update(cx, |section, cx| {
                    section.answered(&login, what, refused, cx)
                });
            }
            Outcome::Vault { read, listed } => {
                // A project's Tracker offers the entries it sees to log time with.
                if let (Some(page), Ok(entries)) = (self.project_settings.clone(), &listed) {
                    page.update(cx, |page, cx| page.vault_listed(entries, cx));
                }
                let section = self.settings.read(cx).vault().clone();
                section.update(cx, |section, cx| section.listed(read, listed, window, cx));
            }
            Outcome::FeatureKeySet { feature, refused } => {
                self.settings.update(cx, |page, cx| {
                    page.feature_key_answered(&feature, refused, cx)
                });
                self.actions.send(Command::FeatureKeys);
            }
            Outcome::FeatureKeys { listed } => {
                if let Some(page) = self.project_settings.clone() {
                    let keys = listed.as_deref().ok();
                    page.update(cx, |page, cx| page.keys_listed(keys, window, cx));
                }
                let section = self.settings.read(cx).vault().clone();
                section.update(cx, |section, cx| section.keys_listed(listed, cx));
            }
            Outcome::ShareMachines { listed } => {
                let section = self.settings.read(cx).vault().clone();
                section.update(cx, |section, cx| section.share_machines(listed, cx));
            }
            Outcome::VaultShared {
                name,
                machine,
                asked,
                refused,
            } => {
                let section = self.settings.read(cx).vault().clone();
                section.update(cx, |section, cx| {
                    section.shared(asked, name, machine, refused, cx)
                });
            }
            Outcome::VaultWritten { asked, refused } => {
                let section = self.settings.read(cx).vault().clone();
                section.update(cx, |section, cx| {
                    section.written(asked, refused, window, cx)
                });
                // An entry made for an agent's request to write a connection: its dialog, still
                // open under the entry's, reads the request again.
                // The request is the vault's machine's, whichever machine is in front.
                if let Some((number, machine)) =
                    section.update(cx, |section, _| section.take_request_return())
                {
                    self.open_connection_request_on(number, machine, cx);
                }
            }
            // What is new is asked through the update's command. Its answer says nothing: every
            // change is told by `whatsnew.changed`, on a connection of its own, and an answer
            // that came after it would bring back what was true before (the page read again for
            // ever, #2346).
            Outcome::Update { method, .. } if method.starts_with("whatsnew.") => {}
            Outcome::Update { method, answer } => {
                self.version
                    .update(cx, |section, cx| section.answered(method, answer, cx));
            }
            Outcome::AllSettings { written, shown } => {
                let section = self.settings.read(cx).all_settings().clone();
                section.update(cx, |section, cx| {
                    section.answered(shown, written, window, cx)
                });
            }
            Outcome::About { written, shown } => {
                let editor = self.settings.read(cx).about().clone();
                editor.update(cx, |editor, cx| editor.answered(shown, written, window, cx));
            }
            Outcome::Developer { written, shown } => {
                if written {
                    self.actions.send(Command::TimingsFollow);
                }
                // The summary is read with the switch, and again each time it is said on.
                if shown.as_ref().is_ok_and(|developer| developer.timings) {
                    self.actions.send(Command::TimingsSummary { copy: false });
                }
                self.settings
                    .update(cx, |page, cx| page.developer_answered(shown, written, cx));
            }
            Outcome::TimingsSummary { copy, said } => {
                self.settings
                    .update(cx, |page, cx| page.timings_answered(copy, said, cx));
            }
            Outcome::TimingsFollowed => {}
            Outcome::Findings(listed) => {
                self.settings
                    .update(cx, |page, cx| page.findings_answered(listed, cx));
            }
            Outcome::FindingsIssues(states) => {
                self.settings
                    .update(cx, |page, cx| page.finding_states_answered(states, cx));
            }
            Outcome::FindingsExported(done) => {
                self.settings
                    .update(cx, |page, cx| page.findings_exported(done, cx));
            }
            Outcome::Tunnel(news) => self.tunnel_news(news, cx),
            Outcome::Asked {
                then: crate::extensions::Then::Connections(then),
                answer,
            } => {
                let section = self.settings.read(cx).connections().clone();
                section.update(cx, |section, cx| section.answered(then, answer, window, cx));
            }
            Outcome::Asked {
                then: crate::extensions::Then::Routines(then),
                answer,
            } => {
                if let Some(routines) = self.project_routines_of(then.project(), cx) {
                    routines.update(cx, |routines, cx| {
                        routines.answered(then, answer, window, cx)
                    });
                }
            }
            Outcome::RunStatus {
                project,
                run,
                asked,
                read,
            } => {
                if let Some(routines) = self.project_routines_of(&project, cx) {
                    routines.update(cx, |routines, cx| routines.statused(run, asked, read, cx));
                }
            }
            Outcome::Asked {
                then: crate::extensions::Then::ConnectionRequest(then),
                answer,
            } => {
                // An accepted request whose write succeeded and leaves the connection waiting for
                // its review leads into that review at once (#1031): the daemon's answer says so,
                // as the form's Save learns it. A write that failed opens nothing.
                let review = match (&then, &answer) {
                    (
                        crate::extensions::connection_request::Then::Decided {
                            accepted: true, ..
                        },
                        Ok(answer),
                    ) if answer["connection"]["review"] == true && answer["outcome"] == "done" => {
                        answer["connection"]["name"].as_str().map(str::to_owned)
                    }
                    _ => None,
                };
                // The dialog is the request's machine's: another's answer is not its own.
                let dialog = self.connection_request.clone();
                if dialog.read(cx).machine() == self.answering.as_deref() {
                    dialog.update(cx, |dialog, cx| dialog.answered(then, answer, cx));
                    if let Some(name) = review {
                        self.review_connection(&name, cx);
                    }
                }
            }
            Outcome::Asked {
                then: crate::extensions::Then::Findings(crate::findings::Then::Filed { id }),
                answer,
            } => {
                let filing = self.settings.read(cx).filing().clone();
                filing.update(cx, |filing, cx| filing.answered(id, answer, cx));
            }
            Outcome::Asked {
                then: crate::extensions::Then::Check(then),
                answer,
            } => {
                let check = self.settings.read(cx).check().clone();
                check.update(cx, |check, cx| check.answered(then, answer, cx));
            }
            Outcome::Asked {
                then: crate::extensions::Then::Usage(then),
                answer,
            } => {
                let usage = self.settings.read(cx).usage().clone();
                usage.update(cx, |usage, cx| usage.answered(then, answer, cx));
            }
            Outcome::Asked {
                then: crate::extensions::Then::Memory(then),
                answer,
            } => self.memory_answered(then, answer, window, cx),
            Outcome::Asked {
                then: crate::extensions::Then::Done(then),
                answer,
            } => {
                let tab = match &then.of {
                    crate::done::Of::Project(project) => self
                        .main
                        .read(cx)
                        .project_page()
                        .filter(|page| page.read(cx).name() == project)
                        .map(|page| page.read(cx).done().clone()),
                    of @ crate::done::Of::Bot { .. } => self
                        .bot_done
                        .read(cx)
                        .tab()
                        .filter(|tab| tab.read(cx).of() == of),
                };
                if let Some(tab) = tab {
                    tab.update(cx, |tab, cx| tab.answered(then, answer, cx));
                }
            }
            Outcome::Asked {
                then: crate::extensions::Then::Tunnels(then),
                answer,
            } => self
                .local_services(cx)
                .update(cx, |page, cx| page.tunnels_answered(then, answer, cx)),
            Outcome::Asked {
                then: crate::extensions::Then::Bot(then),
                answer,
            } => self.bot_answered(then, answer, window, cx),
            Outcome::Asked { then, answer } => self
                .extensions
                .update(cx, |registry, cx| registry.answered(then, answer, cx)),
            // A read that failed is not "no draft": the composer writes nothing, and the read is
            // asked again.
            Outcome::Draft { key, found } => match key {
                DraftKey::Session { agent: id, .. } => {
                    if let Some(reply) = self.replies.get(&self.row_answered(&id)).cloned() {
                        match found {
                            Ok(found) => {
                                reply.update(cx, |reply, cx| reply.draft_read(found, window, cx))
                            }
                            Err(_) => reply.update(cx, |reply, cx| reply.draft_read_failed(cx)),
                        }
                    }
                }
                DraftKey::Project { name, .. } => {
                    let composer = self.forms.get(&name).map(|(composer, _)| composer.clone());
                    if let Some(composer) = composer {
                        match found {
                            Ok(found) => composer
                                .update(cx, |composer, cx| composer.draft_read(found, window, cx)),
                            Err(_) => {
                                composer.update(cx, |composer, cx| composer.draft_read_failed(cx))
                            }
                        }
                    }
                }
            },
            Outcome::DraftWritten { key, result } => match key {
                DraftKey::Session { agent: id, .. } => {
                    if let Some(reply) = self.replies.get(&self.row_answered(&id)).cloned() {
                        reply.update(cx, |reply, cx| reply.draft_written(result, cx));
                    }
                }
                DraftKey::Project { name, .. } => {
                    let composer = self.forms.get(&name).map(|(composer, _)| composer.clone());
                    if let Some(composer) = composer {
                        composer.update(cx, |composer, cx| composer.draft_written(result, cx));
                    }
                }
            },
            // A bot's rail and a question's fold are kept under keys of their own: the window
            // keeps its choice either way.
            Outcome::WindowKept { key, value, result } if self.own_key_kept(&key).is_some() => {
                self.own_key_written(key, value, result, cx)
            }
            Outcome::WindowKept { value, result, .. } => self.kept_written(value, result, cx),
            Outcome::ArrangementKept {
                change,
                arrangement,
                result,
            } => self.arrangement_answered(change, arrangement, result, cx),
            Outcome::ToolResults { written, shown } => {
                self.settings.update(cx, |page, cx| {
                    page.tool_results_answered(shown, written, cx)
                });
            }
            Outcome::Sessions { written, shown } => {
                self.settings
                    .update(cx, |page, cx| page.sessions_answered(shown, written, cx));
            }
            // Only the answer to the latest request counts: an older one would take the window
            // back to a choice the user has since changed.
            // Every machine's Settings ask through one count: a read of another machine's that
            // this one's overtook still lets its Settings know what the window keeps, or their
            // choice would stay held (#1271). This machine's own wait for its latest answer.
            Outcome::Appearance {
                seq,
                written: false,
                shown: Ok(appearance),
            } if seq != self.appearance_asked && self.answering.is_some() => {
                if !self.settings.read(cx).appearance_known() {
                    self.settings.update(cx, |page, cx| {
                        page.appearance_answered(Ok(appearance), false, cx)
                    });
                }
            }
            // A choice not kept is said even when a read asked since overtook its answer: that
            // read shows what the daemon keeps, and the toast says why.
            Outcome::Appearance {
                seq,
                written: true,
                shown: Err(why),
            } if seq != self.appearance_asked => {
                self.settings
                    .update(cx, |page, cx| page.appearance_answered(Err(why), true, cx));
            }
            Outcome::Appearance { seq, .. } if seq != self.appearance_asked => {}
            Outcome::Appearance { written, shown, .. } => {
                match &shown {
                    Ok(appearance) => {
                        gpui_design_system::appearance::appear(appearance.clone(), cx);
                        // What the daemon keeps is the copy the next first frame is drawn in.
                        crate::look::remember(appearance, cx);
                    }
                    // A choice not kept: the window goes back to what the daemon keeps.
                    Err(_) if written => self.ask_appearance(None),
                    Err(_) => {}
                }
                self.settings
                    .update(cx, |page, cx| page.appearance_answered(shown, written, cx));
            }
            Outcome::Compaction {
                written,
                guidance,
                shown,
            } => {
                let compaction = shown
                    .as_ref()
                    .map(crate::settings::Compaction::of)
                    .map_err(Clone::clone);
                if let Ok(shown) = &compaction {
                    self.compaction_picked = shown.picked;
                    self.compactor_shown = shown
                        .compactor
                        .clone()
                        .map(|(provider, model, _)| (provider, model));
                }
                if guidance || !written {
                    let editor = self.settings.read(cx).compaction_guidance().clone();
                    let said = shown
                        .as_ref()
                        .map(|shown| crate::rules::Shown::of(&shown["guidance"]))
                        .map_err(Clone::clone);
                    editor.update(cx, |editor, cx| editor.answered(said, guidance, window, cx));
                }
                if !guidance {
                    self.settings.update(cx, |page, cx| {
                        page.compaction_answered(compaction, written, cx)
                    });
                }
                cx.notify();
            }
            Outcome::Compacting {
                session,
                after_turn,
                refused,
            } => {
                if let Some(page) = self.session_page.clone()
                    && page.read(cx).id() == session
                {
                    page.update(cx, |page, cx| page.compacting(after_turn, refused, cx));
                } else if let Some(why) = refused {
                    gpui_design_system::toast(
                        gpui_design_system::Toast::failure(crate::session::NOT_COMPACTED)
                            .detail(why),
                        cx,
                    );
                }
            }
            Outcome::Guidance {
                name,
                part,
                written,
                shown,
            } => {
                let registry = self.extensions.read(cx);
                let editor = match &part {
                    Some(part) => registry.check_guidance(&name, part),
                    None => registry.guidance(&name),
                }
                .cloned();
                if let Some(editor) = editor {
                    editor.update(cx, |editor, cx| editor.answered(shown, written, window, cx));
                }
            }
            Outcome::JudgeGuidance { written, shown } => {
                let editor = self.settings.read(cx).judge_guidance().clone();
                editor.update(cx, |editor, cx| editor.answered(shown, written, window, cx));
            }
            Outcome::Rules {
                project,
                written,
                shown,
            } => {
                let editor = match &project {
                    None => Some(self.rules.clone()),
                    Some(name) => self
                        .project_settings
                        .clone()
                        .filter(|page| page.read(cx).name() == name)
                        .map(|page| page.read(cx).rules().clone()),
                };
                if let Some(editor) = editor {
                    editor.update(cx, |editor, cx| editor.answered(shown, written, window, cx));
                }
            }
            Outcome::RulesSwitched { project, shown } => {
                let editor = self
                    .project_settings
                    .clone()
                    .filter(|page| page.read(cx).name() == project)
                    .map(|page| page.read(cx).rules().clone());
                if let Some(editor) = editor {
                    editor.update(cx, |editor, cx| editor.switched(shown, cx));
                }
            }
            Outcome::WorkspacesFolder {
                project,
                asked_at,
                written,
                shown,
            } => {
                let section = match &project {
                    None => Some(self.settings.read(cx).workspaces_folder().clone()),
                    Some(name) => self
                        .project_settings
                        .clone()
                        .filter(|page| page.read(cx).name() == name)
                        .map(|page| page.read(cx).workspaces_folder().clone()),
                };
                if let Some(section) = section {
                    section.update(cx, |section, cx| {
                        section.answered(asked_at, shown, written, window, cx)
                    });
                }
            }
            Outcome::NotificationSettings { written, shown } => {
                // As the machine shown says it: what another one said fills its own Settings only.
                if self.pages_shown() {
                    self.muted = shown.as_ref().is_ok_and(|shown| shown.muted);
                    self.tell_notices(cx);
                }
                let global = self.settings.read(cx).notifications().clone();
                let project = self
                    .project_settings
                    .clone()
                    .map(|page| page.read(cx).notifications().clone());
                for view in std::iter::once(global).chain(project) {
                    view.update(cx, |view, cx| view.answered(shown.clone(), written, cx));
                }
            }
            Outcome::TravelledFolder { written, shown } => {
                let section = self.settings.read(cx).travelled_folder().clone();
                section.update(cx, |section, cx| {
                    section.answered(shown, written, window, cx)
                });
            }
            Outcome::Skills { project, listed } => {
                if let Some(page) = self.settings_of_project(&project, cx) {
                    let section = page.read(cx).skills().clone();
                    section.update(cx, |section, cx| section.listed(listed, cx));
                }
            }
            Outcome::SkillRead {
                project,
                name,
                asked,
                read,
            } => {
                if let Some(page) = self.settings_of_project(&project, cx) {
                    let section = page.read(cx).skills().clone();
                    section.update(cx, |section, cx| {
                        section.read_whole(&asked, &name, read, window, cx)
                    });
                }
            }
            Outcome::ClaudeFound {
                project,
                kind,
                found,
            } => {
                if let Some(page) = self.settings_of_project(&project, cx) {
                    match kind {
                        crate::actions::ClaudeKind::Skill => {
                            let section = page.read(cx).skills().clone();
                            section.update(cx, |section, cx| section.found_listed(found, cx));
                        }
                        crate::actions::ClaudeKind::Command => {
                            let section = page.read(cx).commands().clone();
                            section.update(cx, |section, cx| section.found_listed(found, cx));
                        }
                    }
                }
            }
            Outcome::ClaudeImported {
                project,
                kind,
                read,
            } => {
                if let Some(page) = self.settings_of_project(&project, cx) {
                    match kind {
                        crate::actions::ClaudeKind::Skill => {
                            let section = page.read(cx).skills().clone();
                            section.update(cx, |section, cx| section.imported(read, cx));
                        }
                        crate::actions::ClaudeKind::Command => {
                            let section = page.read(cx).commands().clone();
                            section.update(cx, |section, cx| section.imported(read, cx));
                        }
                    }
                }
            }
            Outcome::SkillWritten {
                project,
                asked,
                refused,
            } => {
                if let Some(page) = self.settings_of_project(&project, cx) {
                    let section = page.read(cx).skills().clone();
                    section.update(cx, |section, cx| section.written(asked, refused, cx));
                } else if let Some(why) = refused {
                    // Its page gave way to another project's.
                    toast(Toast::failure(asked.what.refused()).detail(why), cx);
                }
            }
            Outcome::Tasks {
                project,
                read,
                listed,
            } => {
                if let Some(page) = self.settings_of_project(&project, cx) {
                    let section = page.read(cx).tasks().clone();
                    section.update(cx, |section, cx| {
                        section.listed(read, listed.clone(), window, cx)
                    });
                }
                // The rail of a session of the project offers them to run.
                if let Some(page) = self.session_page.clone()
                    && page.read(cx).project() == project
                    && let Ok(tasks) = &listed
                {
                    let list = page.read(cx).commands(cx);
                    list.update(cx, |list, cx| list.set_tasks(tasks.clone(), cx));
                }
                if let Some(tasks) = self.project_tasks_of(&project, cx) {
                    tasks.update(cx, |tasks, cx| tasks.listed(listed, cx));
                }
            }
            Outcome::Items {
                project,
                asked,
                read,
            } => {
                if let Some(items) = self.project_items_of(&project, cx) {
                    items.update(cx, |items, cx| items.listed(asked, read, cx));
                }
            }
            Outcome::Progress {
                project,
                asked,
                read,
            } => {
                if let Some(page) = self.main.read(cx).progress_page(cx)
                    && page.read(cx).project() == project
                {
                    page.update(cx, |page, cx| page.listed(asked, read, cx));
                }
            }
            Outcome::Item {
                project,
                kind,
                key,
                repository,
                asked,
                shown,
            } => {
                if let Some(items) = self.project_items_of(&project, cx) {
                    items.update(cx, |items, cx| {
                        items.shown(&kind, &key, repository, asked, shown, cx)
                    });
                }
            }
            Outcome::TaskWritten {
                project,
                asked,
                refused,
            } => {
                if let Some(page) = self.settings_of_project(&project, cx) {
                    let section = page.read(cx).tasks().clone();
                    section.update(cx, |section, cx| section.written(asked, refused, cx));
                } else if let Some(why) = refused {
                    // Its page gave way to another project's.
                    toast(Toast::failure(asked.what.refused()).detail(why), cx);
                }
            }
            Outcome::TaskRun {
                project,
                name,
                from,
                refused,
            } => match from {
                RunFrom::Page { .. } => {
                    if let Some(tasks) = self.project_tasks_of(&project, cx) {
                        tasks.update(cx, |tasks, cx| tasks.started(refused, cx));
                    }
                }
                RunFrom::Settings => crate::tasks::ran(&name, false, refused, cx),
                RunFrom::Session { .. } => {
                    crate::tasks::ran(&name, true, refused, cx);
                }
            },
            Outcome::ProjectRuns {
                project,
                listed,
                output,
            } => {
                if let Some(tasks) = self.project_tasks_of(&project, cx) {
                    tasks.update(cx, |tasks, cx| {
                        tasks.runs_listed(listed, output.map(|o| *o), cx)
                    });
                }
            }
            Outcome::ProjectRunAnswered { project, answer } => {
                if let Some(tasks) = self.project_tasks_of(&project, cx) {
                    tasks.update(cx, |tasks, cx| tasks.run_answered(answer, cx));
                }
            }
            Outcome::Services { read, listed } => {
                // The open task form offers them as what a task may need, or says why it cannot.
                if let Some(page) = self.project_settings.clone() {
                    let names = listed
                        .as_ref()
                        .map(|services| {
                            services
                                .iter()
                                .map(|s| (s.name.clone(), s.line.clone()))
                                .collect()
                        })
                        .map_err(Clone::clone);
                    let section = page.read(cx).tasks().clone();
                    section.update(cx, |section, cx| section.set_services(names, cx));
                }
                let services = self.local_services(cx);
                if !services.read(cx).knows(&listed, cx) {
                    services.update(cx, |page, cx| page.listed(read, listed, window, cx));
                }
            }
            Outcome::ServiceWritten { asked, refused } => {
                self.local_services(cx)
                    .update(cx, |page, cx| page.written(asked, refused, cx));
            }
            Outcome::ServiceActed {
                name,
                start,
                answer,
                needed,
            } => {
                self.local_services(cx)
                    .update(cx, |page, cx| page.acted(&name, start, answer, needed, cx));
            }
            Outcome::ServiceOutput { output } => {
                let services = self.local_services(cx);
                if let Some(output) = output
                    && services.read(cx).hears(&output, cx)
                {
                    services.update(cx, |page, cx| page.output(Some(*output), cx));
                }
            }
            Outcome::Setup {
                project,
                read,
                listed,
            } => {
                if let Some(page) = self.settings_of_project(&project, cx) {
                    let section = page.read(cx).setup().clone();
                    let teardown = page.read(cx).teardown().clone();
                    let (steps, steps_of_teardown) = match listed {
                        Ok((steps, teardown)) => (Ok(steps), Ok(teardown)),
                        Err(why) => (Err(why.clone()), Err(why)),
                    };
                    section.update(cx, |section, cx| section.listed(read, steps, window, cx));
                    teardown.update(cx, |section, cx| {
                        section.listed_teardown(read, steps_of_teardown, window, cx)
                    });
                }
            }
            Outcome::SetupWritten {
                project,
                teardown,
                asked,
                refused,
            } => {
                if let Some(page) = self.settings_of_project(&project, cx) {
                    let section = match teardown {
                        true => page.read(cx).teardown().clone(),
                        false => page.read(cx).setup().clone(),
                    };
                    section.update(cx, |section, cx| section.written(asked, refused, cx));
                }
            }
            Outcome::WorkspaceCreated {
                project,
                name,
                refused,
                asked,
            } => {
                if let Some(form) = self.new_workspace_of(&project).cloned() {
                    let for_composer = form.update(cx, |form, cx| {
                        form.answered(asked, &name, refused, window, cx)
                    });
                    if for_composer && let Some(composer) = self.composer_of(&project).cloned() {
                        composer.update(cx, |composer, cx| composer.choose_when_listed(name, cx));
                    }
                }
            }
            Outcome::WorkspaceDone {
                project,
                name,
                warned,
                left,
            } => {
                let done = crate::session::Removed {
                    warned: warned.as_deref(),
                    left: left.as_deref(),
                };
                self.workspace_answered(&project, &name, None, done, cx)
            }
            Outcome::WorkspaceRefused { project, name, why } => {
                let done = crate::session::Removed::default();
                self.workspace_answered(&project, &name, Some(&why), done, cx)
            }
        }
    }
}

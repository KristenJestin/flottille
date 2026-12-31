//! Agents, new sessions: the model, the effort and the mode they start with.

use gpui_design_system::{
    Chosen, ModelChoice, Section, Segmented, Skeleton, Toast, awaiting, palette, presence_of,
    space, toast,
};
use gpui_kit::{
    Context, InteractiveElement, IntoElement, ParentElement, SharedString, Styled,
    TestSupportExt as _, div, px,
};

use super::SettingsPage;
use crate::a11y::Told as _;
use crate::actions::Command;
use crate::design::{Scale as _, radius};
use crate::providers::NewSession;
use crate::sentences::say;

/// The modes of a new session, in the order of the choice: the daemon's word and the word said.
fn modes() -> [(&'static str, &'static str); 3] {
    [
        ("ask", say!("mode.ask")),
        ("auto", say!("mode.auto")),
        ("full", say!("mode.full")),
    ]
}

impl SettingsPage {
    /// Asks the daemon for what new sessions start on: the provider, and its model and effort,
    /// or `None` for what each provider proposes.
    pub fn choose_new_session(&mut self, chosen: Option<NewSession>, cx: &mut Context<Self>) {
        if self.new_session_pending || chosen == self.providers.new_session {
            cx.notify();
            return;
        }
        self.new_session_pending = true;
        let (provider, model, effort) = match chosen {
            Some((provider, model, effort)) => (Some(provider), model, effort),
            None => (None, None, None),
        };
        self.shell.perform(
            Command::SetNewSession {
                provider,
                model,
                effort,
            },
            cx,
        );
        cx.notify();
    }

    /// The mode new sessions start in as the page shows it: the one asked for while the daemon
    /// has not listed it, else what the machine keeps (Auto until it said).
    fn new_session_mode_shown(&self) -> &str {
        self.new_session_mode_pending
            .as_deref()
            .or(self.providers.new_session_mode.as_deref())
            .unwrap_or("auto")
    }

    /// Asks the daemon for the mode a new session starts in.
    pub fn choose_new_session_mode(&mut self, mode: &str, cx: &mut Context<Self>) {
        if self.new_session_mode_pending.is_some() || self.new_session_mode_shown() == mode {
            return;
        }
        self.new_session_mode_pending = Some(mode.to_owned());
        let mode = mode.to_owned();
        self.shell.perform(Command::SetNewSessionMode { mode }, cx);
        cx.notify();
    }

    /// The daemon's answer to what new sessions start on: a toast says it.
    pub fn new_session_answered(&mut self, refused: Option<String>, cx: &mut Context<Self>) {
        self.new_session_pending = false;
        match refused {
            Some(why) => toast(
                Toast::failure(say!("settings.new_sessions.not_changed")).detail(why),
                cx,
            ),
            None => toast(
                Toast::success(say!("settings.new_sessions.saved"))
                    .detail(say!("settings.new_sessions.saved_when")),
                cx,
            ),
        }
        cx.notify();
    }

    /// The daemon's answer to the mode new sessions start in: a toast of its own says it.
    pub fn new_session_mode_answered(&mut self, refused: Option<String>, cx: &mut Context<Self>) {
        // Taken, the mode stays on the choice while the providers are read again: it never slides
        // back to the old one and forward once more.
        let asked = self.new_session_mode_pending.take();
        if let (None, Some(mode)) = (&refused, asked) {
            self.providers.new_session_mode = Some(mode);
        }
        match refused {
            Some(why) => toast(
                Toast::failure(say!("settings.new_sessions.mode_not_changed")).detail(why),
                cx,
            ),
            None => toast(
                Toast::success(say!("settings.new_sessions.mode_saved"))
                    .detail(say!("settings.new_sessions.mode_saved_when")),
                cx,
            ),
        }
        cx.notify();
    }

    /// What the page says once when what new sessions start on is no longer offered by its
    /// provider: they start on what the provider proposes instead.
    pub fn new_session_fallback(&self) -> Option<String> {
        let (name, model, effort) = self.providers.new_session.as_ref()?;
        let provider = self.providers.get(name)?;
        let offers_model = model
            .as_ref()
            .is_none_or(|model| provider.models.is_none() || provider.model(model).is_some());
        let gone = if !offers_model {
            model.clone()?
        } else {
            let effort = effort.as_ref()?;
            let efforts = crate::composer::efforts_of(provider, model.as_deref())?;
            if efforts.contains(effort) {
                return None;
            }
            effort.clone()
        };
        Some(say!(
            "settings.new_sessions.no_longer_offered",
            provider = provider.title,
            gone = gone
        ))
    }

    /// What new sessions start on as the pickers show it: what the daemon holds, less a model or
    /// an effort its provider no longer offers, which is what a session starts without.
    fn new_session_shown(&self) -> Option<NewSession> {
        let (name, model, effort) = self.providers.new_session.clone()?;
        let provider = self.providers.get(&name)?;
        let model =
            model.filter(|model| provider.models.is_none() || provider.model(model).is_some());
        let effort = effort.filter(|effort| {
            crate::composer::efforts_of(provider, model.as_deref())
                .is_none_or(|efforts| efforts.contains(effort))
        });
        Some((name, model, effort))
    }

    /// "New sessions": the provider, model and effort a session starts on, from the same model
    /// choice as everywhere. Left alone, each is what the provider proposes, selected and marked.
    pub(super) fn new_sessions_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let shown = self.new_session_shown();
        let chosen = match &shown {
            Some((provider, model, _)) => self.providers.chosen(provider, model.as_deref()),
            None => Chosen::First,
        };
        let this = cx.entity().downgrade();
        let choice = ModelChoice::new(
            "new-sessions-on",
            say!("settings.new_sessions.start_on"),
            chosen,
        );
        let choice = self
            .dressed(choice)
            .follows()
            .models(self.providers.model_entries())
            .effort(
                shown
                    .as_ref()
                    .and_then(|(_, _, effort)| effort.clone().map(Into::into)),
            )
            .disabled(self.new_session_pending)
            .on_choose(move |chosen, effort, _, cx| {
                let chosen = match chosen {
                    Chosen::Model(provider, model) => Some((
                        provider.to_string(),
                        model.map(|m| m.to_string()),
                        effort.map(|e| e.to_string()),
                    )),
                    _ => None,
                };
                this.update(cx, |this, cx| this.choose_new_session(chosen, cx))
                    .ok();
            });
        let notice = presence_of(
            "new-sessions-fallback-line",
            self.new_session_fallback().map(SharedString::from),
            move |said| {
                div()
                    .id("new-sessions-fallback")
                    .reads(said.clone())
                    .pt(space::SM)
                    .text_detail()
                    .text_color(p.mute)
                    .child(said)
                    .test_support()
                    .into_any_element()
            },
        );
        // The mode: one visible label, the state said once by the choice; the note under it is
        // there only while Full is chosen, and unfolds and folds away with its gap.
        let shown_mode = self.new_session_mode_shown().to_owned();
        let mode = Segmented::new(
            "new-sessions-mode",
            say!("settings.new_sessions.mode"),
            modes(),
            modes()
                .iter()
                .position(|(key, _)| *key == shown_mode)
                .unwrap_or(1),
        )
        .alarm(2)
        .disabled(!self.providers.known)
        .on_choose({
            let this = cx.entity().downgrade();
            move |index, _, cx| {
                let (mode, _) = modes()[index];
                this.update(cx, |this, cx| this.choose_new_session_mode(mode, cx))
                    .ok();
            }
        });
        let mode_row = div()
            .flex()
            .items_center()
            .justify_between()
            // In a narrow window the choice goes under its words, never squeezing them.
            .flex_wrap()
            .gap(space::LG)
            .child(
                div()
                    .flex_1()
                    .min_w(px(160.))
                    .flex()
                    .flex_col()
                    .gap(space::XS)
                    .child(
                        div()
                            .text_interface()
                            .child(say!("settings.new_sessions.mode")),
                    )
                    .child(
                        div()
                            .id("new-sessions-mode-hint")
                            .reads(say!("settings.new_sessions.mode_hint"))
                            .text_detail()
                            .text_color(p.mute)
                            .child(say!("settings.new_sessions.mode_hint"))
                            .test_support(),
                    ),
            )
            .child(mode);
        let full_note = presence_of(
            "new-sessions-full-note-line",
            (shown_mode == "full")
                .then(|| SharedString::from(say!("settings.new_sessions.full_lends"))),
            move |said| {
                div()
                    .id("new-sessions-full-note")
                    .reads(said.clone())
                    .text_detail()
                    .text_color(p.wait_ink())
                    .child(said)
                    .test_support()
                    .into_any_element()
            },
        )
        .space(space::MD);
        let card = div()
            .id("new-sessions")
            .p(space::LG)
            .flex()
            .flex_col()
            .rounded(radius::CARD)
            .bg(p.card)
            .border_1()
            .border_color(p.card)
            .child(choice)
            .child(notice)
            .child(
                div()
                    .mt(space::MD)
                    .pt(space::MD)
                    .border_t_1()
                    .border_color(p.line)
                    .child(mode_row),
            )
            .child(full_note)
            .test_support();
        // Its models are the providers': the card crossfades in from a skeleton once they are known.
        self.scoped(
            Section::new("new-sessions", say!("settings.new_sessions.title")),
            "new-sessions",
            cx,
        )
        .sentence(say!("settings.new_sessions.sentence"))
        .child(awaiting(
            "new-sessions-waiting",
            !self.providers.known,
            Skeleton::new("new-sessions-skeleton").h(px(96.)),
            card,
        ))
    }
}

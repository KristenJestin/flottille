//! The line under the composer: what the agent runs on.

use crate::a11y::Told as _;
use crate::design::Scale as _;
use std::time::Duration;

use gpui_design_system::motion::{Motion, PANEL};
use gpui_design_system::{changing, palette, space, tipped_when_cut};
use gpui_kit::{
    AnyElement, App, Context, ElementId, InteractiveElement, IntoElement, ParentElement, Render,
    SharedString, Styled, TestSupportExt as _, Window, div, px,
};

use crate::providers::Providers;
use crate::session_link::TreeAgent;

/// What the root does while its turn runs (`Thinking…`, `Writing…`, `Running <tool>…`), in the
/// composer's bar. A change of words cross-fades: the old ones fade out as the new fade in.
pub struct StatusLine {
    current: Option<SharedString>,
    leaving: Option<SharedString>,
    /// How far the change is, 0 to 1.
    motion: Motion,
}

impl StatusLine {
    pub(super) fn new() -> Self {
        Self {
            current: None,
            leaving: None,
            motion: Motion::settled(1.0),
        }
    }

    pub(super) fn set(&mut self, status: Option<SharedString>, cx: &mut Context<Self>) {
        if self.current == status {
            return;
        }
        self.leaving = self.current.take();
        self.current = status;
        let now = cx.background_executor().now();
        self.motion
            .play(0.0, 1.0, Duration::ZERO, PANEL, now, cx.reduce_motion());
        cx.notify();
    }

    /// The words shown now.
    pub fn shown(&self) -> Option<&str> {
        self.current.as_deref()
    }
}

impl Render for StatusLine {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let now = cx.background_executor().now();
        let t = self.motion.value(now);
        if self.motion.is_running(now) {
            window.request_animation_frame();
        } else {
            self.leaving = None;
        }
        let line = |id: &'static str,
                    text: SharedString,
                    opacity: f32,
                    window: &mut Window,
                    cx: &mut App| {
            tipped_when_cut(
                div()
                    .id(id)
                    .reads(text.clone())
                    .text_detail()
                    .text_color(p.faint)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .opacity(opacity)
                    .child(text.clone()),
                text,
                window,
                cx,
            )
        };
        // The new words take the room; the old ones leave over them, from the same edge.
        let current = self
            .current
            .clone()
            .map(|text| line("reply-status", text, t, window, cx));
        div()
            .relative()
            .flex()
            .justify_end()
            .children(current)
            .children(self.leaving.clone().map(|text| {
                let leaving = line("reply-status-leaving", text, 1.0 - t, window, cx);
                match self.current.is_some() {
                    true => div().absolute().right_0().child(leaving).into_any_element(),
                    false => leaving.into_any_element(),
                }
            }))
    }
}

/// What the conversation says of the session itself, between two rules: its words fade as they change.
pub(super) fn ruled(row: ElementId, words: ElementId, said: SharedString, cx: &App) -> AnyElement {
    let p = palette(cx);
    let rule = || div().flex_1().h(px(1.)).bg(p.line);
    div()
        .id(row)
        .flex()
        .items_center()
        .gap(space::MD)
        .text_detail()
        .text_color(p.faint)
        .reads(said.clone())
        .child(rule())
        .child(changing(words, said, |said| {
            div().child(said).into_any_element()
        }))
        .child(rule())
        .test_support()
        .into_any_element()
}

/// What an agent runs on, as a line: its provider and its model.
pub fn runs_on(providers: &Providers, provider: &str, model: Option<&str>) -> String {
    format!("{provider} · {}", providers.model_line(provider, model))
}

/// What a session runs on, as its root's line: its provider and its model, then the account
/// it keeps (`docs/agents.md`, "Accounts") once there is one to tell apart: it is not the first, or
/// the machine has several.
pub fn root_runs_on(providers: &Providers, root: &TreeAgent) -> String {
    let line = runs_on(providers, &root.provider, root.model.as_deref());
    // A program that has none listed is given the account of another one of its tree.
    let accounts = providers
        .get(&root.provider)
        .and_then(|provider| provider.accounts.as_ref());
    match (root.account.as_deref(), accounts) {
        (Some(account), Some(accounts))
            if accounts.len() > 1 || account != flottille_core::provider::DEFAULT_ACCOUNT =>
        {
            let account = flottille_protocol::accounts::said(account);
            format!("{line} · {account}")
        }
        _ => line,
    }
}

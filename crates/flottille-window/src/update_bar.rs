//! The update in the top bar (#1574): one icon button left of Search, there only while there is
//! something to say (a build to download, downloading, ready, waiting for no agent to run, a check
//! that failed, or what is new and unread), and a popover under it that says the state and offers
//! its action. The button is always the same icon; its state is a dot on its corner, or a ring
//! that fills while a build downloads, and its tooltip says it in words. Up to date with nothing
//! unread, there is no button (the version stays in Settings, General, Version).
//!
//! What moves: the button unfolds sideways and fades in when something comes and folds away when
//! nothing is left, the bar's other controls sliding over it (`update-slot`); the dot scales and
//! fades in and out and cross-fades between kinds, the ring eases to the share received (the
//! kit's, `Button::badge`, `Button::ring`); the popover rises and fades in, and fades out (the
//! kit's `Popover`); its panel's lines are `VersionSection::panel`'s.

use std::cell::OnceCell;
use std::rc::Rc;

use gpui_design_system::motion::{Motion, PANEL};
use gpui_design_system::{Align, Badge, Button, Popover, ProgressRing, space};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Styled as _, Subscription, TestSupportExt as _, WeakEntity, Window,
    div, px,
};

use crate::design;
use crate::glyphs;
use crate::version::{Mark, News, VersionSection};
use crate::whats_new::WhatsNew;

/// What the panel does to close itself: it does when the user goes somewhere from it.
pub type Close = Rc<dyn Fn(&mut Window, &mut App)>;

/// The top bar's update: its popover, and the motion of its slot in the bar.
pub struct UpdateBar {
    version: Entity<VersionSection>,
    whats_new: Entity<WhatsNew>,
    popover: Entity<Popover>,
    /// Whether the button is there, and how far it has unfolded.
    wanted: bool,
    slot: Motion,
    _follows: Vec<Subscription>,
}

impl UpdateBar {
    pub fn new(
        version: Entity<VersionSection>,
        whats_new: Entity<WhatsNew>,
        cx: &mut Context<Self>,
    ) -> Self {
        let this: Rc<OnceCell<WeakEntity<Popover>>> = Rc::default();
        let close: Close = {
            let this = this.clone();
            Rc::new(move |window, cx| {
                if let Some(popover) = this.get().and_then(WeakEntity::upgrade) {
                    popover.update(cx, |popover, cx| popover.close(window, cx));
                }
            })
        };
        let (button_version, button_news) = (version.clone(), whats_new.clone());
        let (panel_version, panel_news) = (version.clone(), whats_new.clone());
        let popover = cx.new(|cx| {
            Popover::new(
                "update-popover",
                move |open, toggle, _, cx| {
                    let mark = mark_of(&button_version, &button_news, cx);
                    let tooltip = match &mark {
                        Some(mark) => mark.tooltip.clone(),
                        None => up_to_date(&button_version, cx),
                    };
                    let mut button = Button::icon("update", glyphs::UPDATE, tooltip)
                        .tooltip_hidden(open)
                        .track_focus(toggle.focus())
                        .on_click(move |_, window, cx| toggle.call(window, cx));
                    if let Some(dot) = mark.as_ref().and_then(|mark| mark.dot) {
                        button = button.badge(Badge::dot(dot));
                    }
                    // A download that is done fills its ring as its bar fills.
                    let section = button_version.read(cx);
                    let share = mark
                        .as_ref()
                        .and_then(|mark| mark.share)
                        .or(section.finishing().then_some(1.0));
                    if let Some(share) = share {
                        // A download starts from nothing: its ring is its own.
                        let download = section.downloads();
                        button = button
                            .ring(ProgressRing::new(format!("update-ring-{download}"), share));
                    }
                    button.into_any_element()
                },
                move |window, cx| {
                    let news = news_of(&panel_news, cx);
                    let close = close.clone();
                    panel_version.update(cx, |section, cx| section.panel(news, close, window, cx))
                },
                cx,
            )
            .align(Align::End)
        });
        this.set(popover.downgrade()).ok();
        // The button and its panel say what the update and the notes say; the bar's slot follows
        // the button, which stays while its panel is open.
        let subscriptions = vec![
            follow(cx, &version, &popover),
            follow(cx, &whats_new, &popover),
            cx.observe(&popover, |_, _, cx| cx.notify()),
        ];
        Self {
            version,
            whats_new,
            popover,
            wanted: false,
            slot: Motion::settled(0.0),
            _follows: subscriptions,
        }
    }
}

impl UpdateBar {
    /// Whether its button is there: something is to be said of the update, or its panel is open.
    pub fn is_wanted(&self, cx: &App) -> bool {
        mark_of(&self.version, &self.whats_new, cx).is_some() || self.popover.read(cx).is_open()
    }
}

/// The popover and the bar say again what `model` says.
fn follow<T: 'static>(
    cx: &mut Context<UpdateBar>,
    model: &Entity<T>,
    popover: &Entity<Popover>,
) -> Subscription {
    let popover = popover.clone();
    cx.observe(model, move |_, _, cx| {
        popover.update(cx, |_, cx| cx.notify());
        cx.notify();
    })
}

/// What the button says of the update and of what is new: none when nothing is there to say.
fn mark_of(
    version: &Entity<VersionSection>,
    whats_new: &Entity<WhatsNew>,
    cx: &App,
) -> Option<Mark> {
    let unread = whats_new.read(cx).notes().and_then(|notes| notes.unread());
    version
        .read(cx)
        .shown()
        .and_then(|shown| shown.mark(unread.as_deref()))
}

/// The tooltip of a button that stays while its panel is open with nothing left to say.
fn up_to_date(version: &Entity<VersionSection>, cx: &App) -> String {
    let build = version
        .read(cx)
        .shown()
        .map(|shown| shown.version.as_str())
        .unwrap_or_default();
    format!("Flottille {build} · up to date")
}

/// The panel's What's new row: there while something is new since the version last run.
fn news_of(whats_new: &Entity<WhatsNew>, cx: &App) -> Option<News> {
    let notes = whats_new.read(cx).notes()?;
    let since = notes.since.as_ref()?;
    Some(News {
        line: format!("{} · since {since}", notes.title()).into(),
        unread: !notes.seen,
    })
}

impl Render for UpdateBar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let wanted = self.is_wanted(cx);
        let now = cx.background_executor().now();
        if wanted != self.wanted {
            self.wanted = wanted;
            let to = if wanted { 1.0 } else { 0.0 };
            self.slot.animate(to, PANEL, now, cx.reduce_motion());
        }
        if self.slot.is_running(now) {
            window.request_animation_frame();
        } else {
            self.slot.settle(now);
        }
        let t = self.slot.value(now);
        // The bar puts its gap before each control: it folds with the button.
        let gap = f32::from(space::MD);
        div()
            .flex_none()
            .when(!wanted && t == 0.0, |d| d.hidden())
            .ml(px(-gap * (1.0 - t)))
            .child(
                div()
                    .id("update-slot")
                    .flex_none()
                    .when(t < 1.0, |d| {
                        d.w(design::BUTTON * t).overflow_hidden().opacity(t)
                    })
                    .child(self.popover.clone())
                    .test_support(),
            )
    }
}

/// The id of the restart's confirmation, in the window's one host of dialogs.
pub const RESTART_DIALOG: &str = "version-restart";

/// The restart's confirmation, drawn by the window's host of dialogs (`modals.rs`) over any page:
/// the Version section of Settings and the top bar's panel both ask it, and Settings may not be
/// open.
pub struct RestartAsk {
    version: Entity<VersionSection>,
    open: bool,
    _follows: Subscription,
}

impl RestartAsk {
    pub fn new(version: Entity<VersionSection>, cx: &mut Context<Self>) -> Self {
        let follows = cx.observe(&version, |this, version, cx| {
            this.open = version.read(cx).is_confirming();
            cx.notify();
        });
        Self {
            version,
            open: false,
            _follows: follows,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }
}

impl Render for RestartAsk {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let version = self.version.clone();
        version.update(cx, |section, cx| section.confirm(cx))
    }
}

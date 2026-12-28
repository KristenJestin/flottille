//! The bar over a composer at a usage limit (`docs/design.md` §5.9), a session's or a bot's: that
//! the limit is reached and when it goes on, the user's choice for it, or `Try now` when nobody
//! knows when. For a moment it says that the limit is over, then folds away. Near the limit, it is
//! one quiet line that can be closed. Its words are `flottille_protocol::usage_limits`', and what it
//! says when is `flottille_protocol::limit_bar`'s, as the phone's.
//!
//! What moves: the bar unfolds from the composer and folds back into it, its last words with it;
//! its ground, its edge and its icon's ink go from one state to another, and its words and its
//! button fade in as they change. What waits is one line over it, which comes and goes the same.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use flottille_protocol::Event;
use flottille_protocol::limit_bar::{Bar, Ends, Folding, Line, Moved, OVER_MS};
use flottille_protocol::usage_limits::{
    self, Clock, DONT_RESUME, NOT_CHOSEN, NOT_TRIED, Near, RESUME, TRY_NOW, Wait,
};
use gpui_design_system::color::mix;
use gpui_design_system::motion::PANEL;
use gpui_design_system::{
    Button, Icon, Menu, Toast, Type as _, changing, fade, icon, palette, presence, presence_of,
    space, tipped_when_cut, toast,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, Global, InteractiveElement as _,
    IntoElement, ParentElement as _, Pixels, Render, SharedString, Styled as _, Task,
    TestSupportExt as _, WeakEntity, Window, div, px,
};

use crate::a11y::Told as _;
use crate::actions::{Actions, Command};
use crate::glyphs::GAUGE;
use crate::settings::Reveal;
use crate::shell::{Shell, now_ms};
use crate::state::{AgentState, StateIcon, Status};

/// Narrower than this, what follows the title goes under it.
const NARROW: f32 = 560.;

/// This machine's clock, as the words of a limit are said on it.
pub(crate) fn clock_now() -> Clock<'static> {
    Clock {
        now: now_ms(),
        offset: &crate::session::local_offset,
        twelve: crate::message_times::twelve_hours(),
    }
}

/// The lines of a limit near the user closed, each as `Near::closing` says it: the shell keeps them
/// (`kept::Folds::limits`), every page reads them.
#[derive(Default)]
pub struct ClosedLimits(pub HashMap<String, u64>);

impl Global for ClosedLimits {}

pub struct LimitBar {
    asks: Actions,
    shell: WeakEntity<Shell>,
    session: String,
    /// Whom what came waits for: `it`, or the bot by its name.
    whom: String,
    is_bot: bool,
    /// The composer's width, as last drawn.
    width: Rc<Cell<Pixels>>,
    bar: Bar,
    /// What was last drawn, which folds away with the bar.
    last: Option<Line>,
    menu: Entity<Menu>,
    /// The menu leads to the bot's account too.
    offers_account: bool,
    spinner: Entity<StateIcon>,
    folding: Option<Task<()>>,
}

/// The menu of the bar: for a `bot` (its id, its name) that may run on another account, where it is
/// chosen, then the setting of what happens at a reset.
fn more(shell: WeakEntity<Shell>, bot: Option<(String, String)>, cx: &mut App) -> Entity<Menu> {
    cx.new(|cx| {
        let mut menu = Menu::new("limit-more", "More", cx);
        if let Some((id, name)) = bot {
            let shell = shell.clone();
            menu = menu
                .entry(
                    "limit-account",
                    format!("{name}'s settings"),
                    Some(crate::glyphs::BOT),
                    move |window, cx| {
                        shell
                            .update(cx, |shell, cx| shell.open_bot_account(&id, window, cx))
                            .ok();
                    },
                )
                .detail(format!("Another account for {name}"));
        }
        menu.entry(
            "limit-settings",
            "Usage limit settings",
            Some(Icon::Settings),
            move |window, cx| {
                shell
                    .update(cx, |shell, cx| {
                        shell.open_settings_at(Reveal::Sessions, window, cx)
                    })
                    .ok();
            },
        )
    })
}

impl LimitBar {
    pub fn new(
        asks: Actions,
        shell: WeakEntity<Shell>,
        session: String,
        width: Rc<Cell<Pixels>>,
        cx: &mut Context<Self>,
    ) -> Self {
        let menu = more(shell.clone(), None, cx);
        let status = cx.new(|_| Status::new(AgentState::Running));
        Self {
            asks,
            shell,
            session,
            whom: "it".to_owned(),
            is_bot: false,
            width,
            bar: Bar::default(),
            last: None,
            menu,
            offers_account: false,
            spinner: cx.new(|cx| StateIcon::new(status, cx)),
            folding: None,
        }
    }

    /// It is a bot's: what came waits for it by its name.
    pub fn of_bot(&mut self, name: &str) {
        self.whom = name.to_owned();
        self.is_bot = true;
    }

    /// What the tree says of the session: its wait, the limit it comes near, whether its turn runs.
    pub fn set(
        &mut self,
        wait: Option<Wait>,
        near: Option<Near>,
        running: bool,
        cx: &mut Context<Self>,
    ) {
        let moved = self.bar.set(wait, near, running);
        self.moved(moved, cx);
    }

    /// Takes an event of the session as it comes.
    pub fn hear(&mut self, event: &Event, cx: &mut Context<Self>) {
        let moved = self.bar.hear(&event.name, &event.data, now_ms());
        self.moved(moved, cx);
    }

    fn moved(&mut self, moved: Moved, cx: &mut Context<Self>) {
        match moved.folding {
            Folding::Kept => {}
            Folding::Soon => self.fold_soon(cx),
            Folding::Dropped => self.folding = None,
        }
        if moved.drawn {
            cx.notify();
        }
    }

    /// What it says now is over in a moment, unless something says otherwise.
    fn fold_soon(&mut self, cx: &mut Context<Self>) {
        self.folding = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(OVER_MS))
                .await;
            this.update(cx, |this, cx| {
                this.bar.fold();
                cx.notify();
            })
            .ok();
        }));
    }

    /// Another day began: a reset of tomorrow is today's.
    pub(crate) fn new_day(&mut self, cx: &mut Context<Self>) {
        if self.bar.wait().is_some() || self.bar.near().is_some() {
            cx.notify();
        }
    }

    /// The user's choice of what happens at the reset, as shown. `None` while there is no reset to
    /// choose for.
    pub fn choice(&self) -> Option<bool> {
        self.bar.choice()
    }

    fn choose(&mut self, resume: bool, cx: &mut Context<Self>) {
        if !self.bar.choose(resume) {
            return;
        }
        self.asks.send(Command::QuotaResume {
            session: self.session.clone(),
            resume,
        });
        cx.notify();
    }

    /// The daemon's answer to a choice: taken, the tree says it next; refused, it goes back and a
    /// toast says why.
    pub fn chosen(&mut self, refused: Option<String>, cx: &mut Context<Self>) {
        self.bar.chosen(refused.is_none());
        if let Some(why) = refused {
            toast(Toast::failure(NOT_CHOSEN).detail(why), cx);
        }
        cx.notify();
    }

    fn try_now(&mut self, cx: &mut Context<Self>) {
        let Some(moved) = self.bar.try_now() else {
            return;
        };
        self.moved(moved, cx);
        self.asks.send(Command::QuotaTry {
            session: self.session.clone(),
        });
    }

    /// The daemon's answer to `Try now`: refused, nothing tries.
    pub fn tried(&mut self, refused: Option<String>, cx: &mut Context<Self>) {
        if let Some(why) = refused {
            self.bar.untried();
            toast(Toast::failure(NOT_TRIED).detail(why), cx);
            cx.notify();
        }
    }

    /// The line of a limit near is closed, for every session of its account, until it resets.
    fn close(&mut self, cx: &mut Context<Self>) {
        let Some(near) = self.bar.near() else {
            return;
        };
        let (key, at) = near.closing(now_ms());
        self.shell
            .update(cx, |shell, cx| shell.close_limit(key, at, cx))
            .ok();
        cx.notify();
    }

    fn line(&self, clock: &Clock, cx: &App) -> Option<Line> {
        let closed = cx.try_global::<ClosedLimits>().map(|closed| &closed.0);
        self.bar.line(clock, closed)
    }

    /// The words the bar shows now: what a client reads of it.
    pub fn said(&self, cx: &App) -> Option<String> {
        self.line(&clock_now(), cx).map(|line| line.words())
    }

    /// The menu leads to the bot's account while there is another to choose, as the window's list of
    /// bots says it: read again as an account is added, which the page's tree is not. One that is
    /// open stays as it is.
    fn follow_accounts(&mut self, cx: &mut Context<Self>) {
        if !self.is_bot || self.menu.read(cx).is_open() {
            return;
        }
        let Some(shell) = self.shell.upgrade() else {
            return;
        };
        let bot = shell.read(cx).snapshot().bot(&self.session);
        let Some(wait) = bot.and_then(|bot| bot.quota.as_ref()) else {
            return;
        };
        let offers = wait.other_accounts;
        if offers != self.offers_account {
            self.offers_account = offers;
            let bot = offers.then(|| (self.session.clone(), self.whom.clone()));
            self.menu = more(self.shell.clone(), bot, cx);
        }
    }

    fn button(&self, ends: Ends, cx: &mut Context<Self>) -> Option<AnyElement> {
        let this = cx.entity().downgrade();
        let (id, label, off) = match ends {
            Ends::Choice(true) => ("limit-dont-resume", DONT_RESUME, self.bar.choosing()),
            Ends::Choice(false) => ("limit-resume", RESUME, self.bar.choosing()),
            Ends::Try(runs) => ("limit-try", TRY_NOW, runs),
            Ends::Closes | Ends::Nothing => return None,
        };
        let button = Button::quiet(id, label)
            .disabled(off)
            .on_click(move |_, _, cx| {
                this.update(cx, |this, cx| match ends {
                    Ends::Choice(resume) => this.choose(!resume, cx),
                    _ => this.try_now(cx),
                })
                .ok();
            });
        // Its words are another button's as the choice changes: it fades in.
        Some(changing("limit-button", label, move |_| button.into_any_element()).into_any_element())
    }

    fn drawn(&self, line: &Line, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let quiet = fade("limit-quiet", line.quiet, PANEL, window, cx);
        let over = fade("limit-over", line.over, PANEL, window, cx);
        let tone = mix(p.pend, p.ok, over);
        let narrow = {
            let width = self.width.get();
            width > px(0.) && width < px(NARROW)
        };
        let words = SharedString::from(line.words());
        let title = div()
            .flex_none()
            .map(|d| match line.ends {
                Ends::Closes => d.text_color(p.mute),
                _ => d.medium().text_color(p.text),
            })
            .child(SharedString::from(line.title.clone()));
        let detail = (!line.detail.is_empty()).then(|| {
            let said = match narrow {
                true => SharedString::from(line.detail.clone()),
                false => SharedString::from(format!("· {}", line.detail)),
            };
            tipped_when_cut(
                div()
                    .id("limit-detail")
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_color(p.mute)
                    .child(said),
                SharedString::from(line.detail.clone()),
                window,
                cx,
            )
        });
        let said = div()
            .id("limit-said")
            .flex_1()
            .min_w_0()
            .flex()
            .map(|d| match narrow {
                true => d.flex_col().py(space::XS),
                false => d.gap(space::XS),
            })
            .reads(words)
            .child(title)
            .children(detail)
            .test_support();
        let lead = match line.trying {
            true => self.spinner.clone().into_any_element(),
            false => icon(if line.over { Icon::Check } else { GAUGE })
                .size(px(15.))
                .flex_none()
                .text_color(mix(tone, p.faint, quiet))
                .into_any_element(),
        };
        let closes = (line.ends == Ends::Closes).then(|| {
            Button::icon("limit-close", Icon::Close, "Dismiss")
                .on_click(cx.listener(|this, _, _, cx| this.close(cx)))
        });
        // The setting is there for as long as it waits, whatever its machine takes.
        let more = (!line.over && line.ends != Ends::Closes).then(|| self.menu.clone());
        div()
            .id("limit-bar")
            .mx(space::MD)
            .min_h(px(38.))
            .pl(space::MD)
            .pr(space::XS)
            .flex()
            .items_center()
            .gap(space::SM)
            .text_size(px(13.))
            .rounded_t(px(10.))
            .border_1()
            .border_b_0()
            .border_color(mix(mix(p.line, tone, 0.32), p.line2, quiet))
            .bg(mix(mix(p.bg, tone, 0.09), p.card, quiet))
            .child(lead)
            .child(said)
            .children(self.button(line.ends, cx))
            .children(more)
            .children(closes)
            .test_support()
            .into_any_element()
    }
}

impl Render for LimitBar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::timings::built::<Self>(cx);
        self.follow_accounts(cx);
        let now = self.line(&clock_now(), cx);
        let shown = now.is_some();
        if now.is_some() {
            self.last = now;
        }
        let waiting = self
            .bar
            .wait()
            .and_then(|wait| wait.waiting_said(&self.whom))
            .map(SharedString::from);
        let ink = palette(cx).mute;
        let drawn = match self.last.clone() {
            Some(line) => self.drawn(&line, window, cx),
            None => div().into_any_element(),
        };
        div()
            .flex()
            .flex_col()
            .child(presence_of("limit-waiting-line", waiting, move |said| {
                div()
                    .pb(space::SM)
                    .flex()
                    .justify_center()
                    .text_size(px(12.5))
                    .text_color(ink)
                    .child(changing("limit-waiting-words", said, |said| {
                        div()
                            .id("limit-waiting")
                            .reads(said.clone())
                            .child(said)
                            .test_support()
                            .into_any_element()
                    }))
                    .into_any_element()
            }))
            .child(presence("limit-bar-block", shown, drawn))
    }
}

/// The line of a wait the conversation keeps.
pub(crate) fn kept_said(refused: bool, at: u64, over: Option<(u64, bool)>) -> SharedString {
    let title = match refused {
        true => usage_limits::REFUSED,
        false => usage_limits::REACHED,
    };
    usage_limits::kept(title, at, over, &clock_now()).into()
}

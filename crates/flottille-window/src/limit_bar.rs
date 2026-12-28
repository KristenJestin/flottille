//! The bar over a composer at a usage limit (`docs/design.md` §5.9), a session's or a bot's: that
//! the limit is reached and when it goes on, the user's choice for it, or `Try now` when nobody
//! knows when. For a moment it says that the limit is over, then folds away. Near the limit, it is
//! one quiet line that can be closed. Its words are `flottille_protocol::usage_limits`'.
//!
//! What moves: the bar unfolds from the composer and folds back into it, its last words with it;
//! its ground, its edge and its icon's ink go from one state to another, and its words and its
//! button fade in as they change. What waits is one line over it, which comes and goes the same.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use flottille_protocol::Event;
use flottille_protocol::usage_limits::{
    self, Clock, DONT_RESUME, LIFTED, Near, RESET, RESUME, RESUMING, TRY_NOW, Wait,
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

/// How long the bar says that the limit is over.
const OVER: Duration = Duration::from_millis(1700);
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

/// What the bar shows beside what its session waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum News {
    /// A turn tries: the user wrote, asked it, or nobody knew when it resets.
    Trying,
    /// The limit is over, before its reset (`early`); the session goes on by itself (`resuming`).
    Over { early: bool, resuming: bool },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Ends {
    /// The choice of what happens at the reset, and what it is now.
    Choice(bool),
    /// `Try now`, and whether a try runs.
    Try(bool),
    /// Near the limit: it is closed.
    Closes,
    Nothing,
}

#[derive(Clone, PartialEq)]
struct Line {
    title: SharedString,
    detail: SharedString,
    ends: Ends,
    /// Drawn quiet, in no colour: near the limit, or nothing goes on by itself.
    quiet: bool,
    over: bool,
    trying: bool,
}

pub struct LimitBar {
    asks: Actions,
    shell: WeakEntity<Shell>,
    session: String,
    /// Whom what came waits for: `it`, or the bot by its name.
    whom: String,
    is_bot: bool,
    /// The composer's width, as last drawn.
    width: Rc<Cell<Pixels>>,
    wait: Option<Wait>,
    /// The last wait, whose words a try and the end of the limit still need.
    kept: Option<Wait>,
    near: Option<Near>,
    news: Option<News>,
    /// The turn that tries was seen running.
    ran: bool,
    /// The choice asked, until the daemon answers.
    asked: Option<bool>,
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
            wait: None,
            kept: None,
            near: None,
            news: None,
            ran: false,
            asked: None,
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
        let before = (self.wait.clone(), self.near.clone(), self.news);
        if self.news == Some(News::Trying) {
            // Its events may be another page's to hear: the tree says how the try ended too.
            let refused_since = |wait: &Wait| {
                let kept = self.kept.as_ref();
                kept.is_none_or(|kept| kept.limited_at != wait.limited_at)
            };
            match &wait {
                Some(wait) if refused_since(wait) => self.news = None,
                _ if self.ran && !running => self.news = None,
                // Over before it was seen running, or not started yet: a moment tells.
                None if !running => self.fold_soon(cx),
                _ if running => self.folding = None,
                _ => {}
            }
            self.ran |= running;
        }
        if wait.is_some() {
            self.kept = wait.clone();
        }
        self.wait = wait;
        self.near = near;
        if (self.wait.clone(), self.near.clone(), self.news) != before {
            cx.notify();
        }
    }

    /// Takes an event of the session as it comes: its wait began again, or ended and why, and the
    /// first sign that a try is answered.
    pub fn hear(&mut self, event: &Event, cx: &mut Context<Self>) {
        let data = &event.data;
        let Some(kept) = &self.kept else { return };
        let early = kept.reset_at.is_none_or(|at| now_ms() < at);
        let unsure = kept.reset_at.is_none();
        let trying = self.news == Some(News::Trying);
        match event.name.as_str() {
            "agent.quota" if data["limited"] == true => {
                if trying {
                    self.news = None;
                    // Until the tree says it again.
                    self.wait = self.wait.take().or_else(|| self.kept.clone());
                    cx.notify();
                }
            }
            "agent.quota" => match data["why"].as_str() {
                Some("the user wrote") => self.tries(cx),
                Some("resumed") if unsure => self.tries(cx),
                Some("resumed") => self.over(early, true, cx),
                Some("a turn ran" | "the quota reset") => self.over(early, false, cx),
                _ => {}
            },
            "agent.message" | "agent.thought" | "agent.tool_call" if trying => {
                self.over(early, false, cx);
            }
            "agent.turn_ended" if trying => match data["stop_reason"].as_str() {
                // It says nothing of the limit.
                Some("failed" | "cancelled" | "interrupted") => {
                    self.news = None;
                    cx.notify();
                }
                _ => self.over(early, false, cx),
            },
            _ => {}
        }
    }

    fn tries(&mut self, cx: &mut Context<Self>) {
        self.news = Some(News::Trying);
        self.ran = false;
        self.folding = None;
        cx.notify();
    }

    fn over(&mut self, early: bool, resuming: bool, cx: &mut Context<Self>) {
        self.news = Some(News::Over { early, resuming });
        self.wait = None;
        self.fold_soon(cx);
        cx.notify();
    }

    /// What it says now is over in a moment, unless something says otherwise.
    fn fold_soon(&mut self, cx: &mut Context<Self>) {
        self.folding = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(OVER).await;
            this.update(cx, |this, cx| {
                this.news = None;
                cx.notify();
            })
            .ok();
        }));
    }

    /// Another day began: a reset of tomorrow is today's.
    pub(crate) fn new_day(&mut self, cx: &mut Context<Self>) {
        if self.wait.is_some() || self.near.is_some() {
            cx.notify();
        }
    }

    /// The user's choice of what happens at the reset, as shown: what was asked while the daemon has
    /// not answered. `None` while there is no reset to choose for.
    pub fn choice(&self) -> Option<bool> {
        let wait = self.wait.as_ref()?;
        wait.reset_at?;
        Some(self.asked.unwrap_or(wait.resume))
    }

    fn choose(&mut self, resume: bool, cx: &mut Context<Self>) {
        if self.asked.is_some() || self.choice() == Some(resume) {
            return;
        }
        self.asked = Some(resume);
        self.asks.send(Command::QuotaResume {
            session: self.session.clone(),
            resume,
        });
        cx.notify();
    }

    /// The daemon's answer to a choice: taken, the tree says it next; refused, it goes back and a
    /// toast says why.
    pub fn chosen(&mut self, refused: Option<String>, cx: &mut Context<Self>) {
        let asked = self.asked.take();
        match refused {
            None => {
                if let (Some(wait), Some(asked)) = (&mut self.wait, asked) {
                    wait.resume = asked;
                }
            }
            Some(why) => toast(
                Toast::failure("The resume at the reset was not changed").detail(why),
                cx,
            ),
        }
        cx.notify();
    }

    fn try_now(&mut self, cx: &mut Context<Self>) {
        if self.news.is_some() {
            return;
        }
        self.tries(cx);
        self.asks.send(Command::QuotaTry {
            session: self.session.clone(),
        });
    }

    /// The daemon's answer to `Try now`: refused, nothing tries.
    pub fn tried(&mut self, refused: Option<String>, cx: &mut Context<Self>) {
        if let Some(why) = refused {
            if self.news == Some(News::Trying) {
                self.news = None;
            }
            toast(Toast::failure("Not tried").detail(why), cx);
            cx.notify();
        }
    }

    /// The line of a limit near is closed, for every session of its account, until it resets.
    fn close(&mut self, cx: &mut Context<Self>) {
        let Some(near) = &self.near else { return };
        let (key, at) = near.closing(now_ms());
        self.shell
            .update(cx, |shell, cx| shell.close_limit(key, at, cx))
            .ok();
        cx.notify();
    }

    fn line(&self, clock: &Clock, cx: &App) -> Option<Line> {
        let plain = |title: String, detail: String| Line {
            title: title.into(),
            detail: detail.into(),
            ends: Ends::Nothing,
            quiet: false,
            over: false,
            trying: false,
        };
        match self.news {
            Some(News::Over { early, resuming }) => {
                let title = if early { LIFTED } else { RESET };
                let detail = if resuming { RESUMING } else { "" };
                return Some(Line {
                    over: true,
                    ..plain(title.to_owned(), detail.to_owned())
                });
            }
            Some(News::Trying) => {
                let wait = self.kept.as_ref()?;
                return Some(Line {
                    ends: Ends::Try(true),
                    trying: true,
                    ..plain(wait.title().to_owned(), wait.trying())
                });
            }
            None => {}
        }
        if let Some(wait) = &self.wait {
            let mut wait = wait.clone();
            wait.resume = self.choice().unwrap_or(wait.resume);
            let ends = match self.choice() {
                Some(resume) => Ends::Choice(resume),
                None => Ends::Try(false),
            };
            return Some(Line {
                ends,
                quiet: ends == Ends::Choice(false),
                ..plain(wait.title().to_owned(), wait.detail(clock))
            });
        }
        let closed = cx.try_global::<ClosedLimits>();
        let near = self
            .near
            .as_ref()
            .filter(|near| !closed.is_some_and(|closed| near.is_closed(&closed.0, clock.now)))?;
        Some(Line {
            ends: Ends::Closes,
            quiet: true,
            ..plain(near.title(), near.detail(clock))
        })
    }

    /// The words the bar shows now: what a client reads of it.
    pub fn said(&self, cx: &App) -> Option<String> {
        self.line(&clock_now(), cx).map(|line| words(&line))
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
            Ends::Choice(true) => ("limit-dont-resume", DONT_RESUME, self.asked.is_some()),
            Ends::Choice(false) => ("limit-resume", RESUME, self.asked.is_some()),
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
        let words = SharedString::from(words(line));
        let title = div()
            .flex_none()
            .map(|d| match line.ends {
                Ends::Closes => d.text_color(p.mute),
                _ => d.medium().text_color(p.text),
            })
            .child(line.title.clone());
        let detail = (!line.detail.is_empty()).then(|| {
            let said = match narrow {
                true => line.detail.clone(),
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
                line.detail.clone(),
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
        let more = matches!(line.ends, Ends::Choice(_) | Ends::Try(_)).then(|| self.menu.clone());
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

fn words(line: &Line) -> String {
    match line.detail.is_empty() {
        true => line.title.to_string(),
        false => format!("{} · {}", line.title, line.detail),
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
            .wait
            .as_ref()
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

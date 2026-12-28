//! The bar over a composer at a usage limit (`docs/design.md` §5.9), a session's or a bot's: that
//! the limit is reached and when it goes on, the user's choice for it, or `Try now` when nobody
//! knows when. For a moment it says that the limit is over, then folds away. Near the limit, it is
//! one quiet line that can be closed. Its words are `flottille_protocol::usage_limits`'.
//!
//! What moves: the bar unfolds from the composer and folds back into it, its last words with it;
//! its ground, its edge and its icon's ink go from one state to another, and its words and its
//! button fade in as they change. What waits is one line over it, which comes and goes the same, and
//! unfolds to the list of it, whose rows come and go one by one.
//!
//! Its menu names each account and each provider the session's work can go on in (#2573): chosen, the
//! bar says so while the summary is written, then the new session opens.

use std::cell::Cell;
use std::collections::HashMap;
use std::f32::consts::FRAC_PI_2;
use std::rc::Rc;
use std::time::Duration;

use flottille_protocol::Event;
use flottille_protocol::usage_limits::{
    self, Clock, DONT_RESUME, LIFTED, Near, RESET, RESUME, RESUMING, Room, TRY_NOW, Wait, Waiting,
};
use gpui_design_system::color::mix;
use gpui_design_system::motion::PANEL;
use gpui_design_system::{
    Button, Icon, Item, Listing, Menu, Toast, Type as _, changing, fade, hoverable, icon, palette,
    presence, presence_of, space, tipped_when_cut, toast, turning,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, Global, InteractiveElement as _,
    IntoElement, ParentElement as _, Pixels, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Task, TestSupportExt as _, Transformation, WeakEntity, Window, div, px, radians,
};

use crate::a11y::Told as _;
use crate::actions::{Actions, Command};
use crate::glyphs::GAUGE;
use crate::settings::Reveal;
use crate::shell::{Shell, now_ms};
use crate::state::{AgentState, StateIcon, Status};

/// How long the bar says that the limit is over.
const OVER: Duration = Duration::from_millis(1700);
/// The icon of each place its work can go on in, each its own; one past them has none.
const PLACES: [Icon; 5] = [
    Icon::Change,
    Icon::Lucide("circle-user-round"),
    Icon::Lucide("arrow-right-left"),
    Icon::Lucide("users-round"),
    Icon::Lucide("route"),
];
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
    /// The places the menu names, as it was last made.
    offered: Vec<Room>,
    /// The place asked, until the work went on there or could not.
    going: Option<String>,
    /// What waits is unfolded, what of it was read, and how many there were then.
    unfolded: bool,
    waiting: Listing<Waiting>,
    read: Option<u64>,
    spinner: Entity<StateIcon>,
    folding: Option<Task<()>>,
}

impl LimitBar {
    pub fn new(
        asks: Actions,
        shell: WeakEntity<Shell>,
        session: String,
        width: Rc<Cell<Pixels>>,
        cx: &mut Context<Self>,
    ) -> Self {
        let menu = Self::menu_of(&[], &shell, cx);
        let status = cx.new(|_| Status::new(AgentState::Running));
        Self {
            asks,
            shell,
            session,
            whom: "it".to_owned(),
            width,
            wait: None,
            kept: None,
            near: None,
            news: None,
            ran: false,
            asked: None,
            last: None,
            menu,
            offered: Vec::new(),
            going: None,
            unfolded: false,
            waiting: Listing::default(),
            read: None,
            spinner: cx.new(|cx| StateIcon::new(status, cx)),
            folding: None,
        }
    }

    /// The bar's menu: a place each for the session's work to go on in, then its settings.
    fn menu_of(
        offered: &[Room],
        shell: &WeakEntity<Shell>,
        cx: &mut Context<Self>,
    ) -> Entity<Menu> {
        let this = cx.entity().downgrade();
        let settings = shell.clone();
        cx.new(|cx| {
            let mut menu = Menu::new("limit-more", "More", cx);
            for (at, room) in offered.iter().enumerate() {
                let (label, detail) = room.entry();
                let id = format!("limit-continue-{}-{}", room.provider, room.account);
                let (this, room) = (this.clone(), room.clone());
                menu = menu
                    .entry(
                        SharedString::from(id),
                        label,
                        PLACES.get(at).copied(),
                        move |_, cx| {
                            this.update(cx, |this, cx| this.go_on(&room, cx)).ok();
                        },
                    )
                    .detail(detail);
            }
            menu.entry(
                "limit-settings",
                "Usage limit settings",
                Some(Icon::Settings),
                move |window, cx| {
                    settings
                        .update(cx, |shell, cx| {
                            shell.open_settings_at(Reveal::Sessions, window, cx)
                        })
                        .ok();
                },
            )
        })
    }

    fn go_on(&mut self, room: &Room, cx: &mut Context<Self>) {
        if self.going.is_some() {
            return;
        }
        self.going = Some(room.title.clone());
        self.asks.send(Command::Continue {
            session: self.session.clone(),
            provider: room.provider.clone(),
            account: room.account.clone(),
        });
        cx.notify();
    }

    /// The daemon's answer: its events say what comes of it, unless it refused.
    pub fn continuing(&mut self, refused: Option<String>, cx: &mut Context<Self>) {
        if let Some(why) = refused {
            self.not_continued(why, cx);
        }
    }

    fn not_continued(&mut self, why: String, cx: &mut Context<Self>) {
        self.going = None;
        toast(Toast::failure("Not continued elsewhere").detail(why), cx);
        cx.notify();
    }

    /// Whether the work that just went on elsewhere was asked from here: said once.
    pub(crate) fn take_asked(&mut self) -> bool {
        self.going.take().is_some()
    }

    fn unfold(&mut self, open: bool, cx: &mut Context<Self>) {
        self.unfolded = open;
        self.read = None;
        self.read_waiting();
        cx.notify();
    }

    /// Reads what waits, while it is unfolded and is not what was read.
    fn read_waiting(&mut self) {
        let now = self.wait.as_ref().map(|wait| wait.waiting);
        if self.unfolded && now.is_some_and(|now| now > 0) && now != self.read {
            self.read = now;
            self.asks.send(Command::Waiting {
                session: self.session.clone(),
            });
        }
    }

    /// What waits, as the daemon lists it.
    pub fn waiting_read(&mut self, read: Result<Vec<Waiting>, String>, cx: &mut Context<Self>) {
        match read {
            Ok(things) => {
                let now = cx.background_executor().now();
                let things = things.into_iter().map(|thing| (thing.id.clone(), thing));
                self.waiting.sync(things, now, cx.reduce_motion());
            }
            Err(why) => {
                self.unfolded = false;
                self.read = None;
                toast(Toast::failure("What waits was not read").detail(why), cx);
            }
        }
        cx.notify();
    }

    /// What waits, unfolded: who or what each thing is from, its first words and when it came.
    fn waiting_list(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let clock = clock_now();
        let mut rows = Vec::new();
        for row in self.waiting.rows() {
            let thing = &row.value;
            let part = |part: &str| {
                gpui_kit::ElementId::Name(format!("limit-waiting-{part}-{}", row.key).into())
            };
            let when = thing.when(&clock);
            let said = SharedString::from(thing.said.clone());
            let line = div()
                .id(part("row"))
                .flex()
                .items_center()
                .gap(space::SM)
                .py(space::XS)
                .text_size(px(12.5))
                .reads(format!("{}: {}, {when}", thing.who, thing.said))
                .child(
                    div()
                        .flex_none()
                        .medium()
                        .text_color(p.text)
                        .child(SharedString::from(thing.who.clone())),
                )
                .child(tipped_when_cut(
                    div()
                        .id(part("said"))
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_color(p.mute)
                        .child(said.clone()),
                    said,
                    window,
                    cx,
                ))
                .child(
                    div()
                        .flex_none()
                        .text_color(p.faint)
                        .child(SharedString::from(when)),
                )
                .test_support();
            rows.push(Item::new(part("item"), row.placement, line));
        }
        div()
            .id("limit-waiting-list")
            .w_full()
            .px(space::MD)
            .py(space::XS)
            .rounded(px(8.))
            .border_1()
            .border_color(p.line)
            .bg(p.card)
            .children(rows)
            .test_support()
            .into_any_element()
    }

    /// It is a bot's: what came waits for it by its name.
    pub fn of_bot(&mut self, name: &str) {
        self.whom = name.to_owned();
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
        let offered: Vec<Room> = wait
            .iter()
            .flat_map(|wait| wait.accounts.iter().filter(|room| room.continues))
            .cloned()
            .collect();
        // Never under the pointer: an open menu keeps the places it opened with.
        if offered != self.offered && !self.menu.read(cx).is_open() {
            self.menu = Self::menu_of(&offered, &self.shell, cx);
            self.offered = offered;
        }
        self.wait = wait;
        self.near = near;
        self.read_waiting();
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
                // Its work goes on in another session: nothing is over, and nothing is left to say.
                Some("went on elsewhere") => {
                    (self.wait, self.kept, self.news) = (None, None, None);
                    cx.notify();
                }
                _ => {}
            },
            "agent.continue_failed" if self.going.is_some() => {
                let why = data["reason"].as_str().unwrap_or_default().to_owned();
                self.not_continued(why, cx);
            }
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
            // Asked here, or from another window.
            if let Some(there) = self.going.as_ref().or(wait.continuing.as_ref()) {
                return Some(Line {
                    trying: true,
                    ..plain(wait.title().to_owned(), wait.continuing(there))
                });
            }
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
        let (ink, lit) = (palette(cx).mute, palette(cx).text);
        let unfolded = self.unfolded;
        let turned = turning("limit-waiting-chevron", unfolded, window, cx);
        let listed = unfolded && waiting.is_some() && !self.waiting.is_empty();
        let list = self.waiting_list(window, cx);
        let this = cx.entity().downgrade();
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
                    .child(changing("limit-waiting-words", said, move |said| {
                        let line = div()
                            .id("limit-waiting")
                            .aria_label(said.clone())
                            .aria_expanded(unfolded)
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap(space::XS)
                            .text_size(px(12.5))
                            .child(said)
                            .child(
                                icon(Icon::Chevron)
                                    .size(px(12.))
                                    .text_color(ink)
                                    .with_transformation(Transformation::rotate(radians(
                                        -FRAC_PI_2 * turned,
                                    ))),
                            )
                            .presses(move |_, _, cx| {
                                this.update(cx, |this, cx| this.unfold(!unfolded, cx)).ok();
                            });
                        hoverable(line, move |d, t| d.text_color(mix(ink, lit, t)))
                            .into_any_element()
                    }))
                    .into_any_element()
            }))
            .child(presence(
                "limit-waiting-block",
                listed,
                div().pb(space::SM).child(list),
            ))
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

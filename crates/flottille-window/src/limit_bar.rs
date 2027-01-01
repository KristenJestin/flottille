//! The bar over a composer at a usage limit (`docs/design.md` §5.9), a session's or a bot's: that
//! the limit is reached and when it goes on, the user's choice for it, or `Try now` when nobody
//! knows when. For a moment it says that the limit is over, then folds away. Near the limit, it is
//! one quiet line that can be closed. Its words are `flottille_protocol::usage_limits`', and what it
//! says when is `flottille_protocol::limit_bar`'s, as the phone's.
//!
//! What moves: the bar unfolds from the composer and folds back into it, its last words with it;
//! its ground, its edge and its icon's ink go from one state to another, and its words and its
//! button fade in as they change. What waits is one line over it, which comes and goes the same, and
//! unfolds to the list of it, whose rows come and go one by one.
//!
//! Its menu names each account and each provider the session can go on on (#2573): chosen, the bar
//! says so until the session is there.

use std::cell::Cell;
use std::collections::HashMap;
use std::f32::consts::FRAC_PI_2;
use std::rc::Rc;
use std::time::Duration;

use flottille_protocol::Event;
use flottille_protocol::limit_bar::{Bar, Ends, Folding, Line, Moved, OVER_MS};
use flottille_protocol::usage_limits::{
    self, Clock, DONT_RESUME, NOT_CHOSEN, NOT_TRIED, Near, RESUME, Room, TRY_NOW, WAITING_UNREAD,
    Wait, Waiting,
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
use crate::actions::{Actions, Command, Goes};
use crate::design::{Scale as _, radius};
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
    /// The places the menu names, as it was last made.
    offered: Vec<Room>,
    /// What waits is unfolded, what of it was read, and how many there were then.
    unfolded: bool,
    waiting: Listing<Waiting>,
    read: Option<u64>,
    spinner: Entity<StateIcon>,
    folding: Option<Task<()>>,
    raised: bool,
}

/// `menu` with an entry for each of `places` the session may go to (#2573), each named by `prefix`;
/// `waits`: it goes there at once, waiting at its usage limit.
pub(crate) fn place_entries(
    mut menu: Menu,
    prefix: &str,
    places: &[Room],
    waits: bool,
    goes: impl Fn(&Room, &mut App) + 'static,
) -> Menu {
    let goes = Rc::new(goes);
    for place in places.iter().filter(|place| place.continues) {
        let (label, detail) = place.entry(waits);
        let id = format!("{prefix}-continue-{}-{}", place.provider, place.account);
        let (goes, place) = (goes.clone(), place.clone());
        menu = menu
            .entry(SharedString::from(id), label, None, move |_, cx| {
                goes(&place, cx)
            })
            .detail(detail);
    }
    menu
}

/// Has `session` go on on `place`.
pub(crate) fn goes_on(session: String, place: &Room) -> Command {
    Command::GoOn {
        session,
        provider: place.provider.clone(),
        account: place.account.clone(),
    }
}

/// The menu of the bar: for a `bot` (its id, its name) that may run on another account, where it is
/// chosen; for a session, each of the `places` it may go to; then the setting of what happens at a
/// reset.
fn more(
    shell: WeakEntity<Shell>,
    bot: Option<(String, String)>,
    places: &[Room],
    cx: &mut Context<LimitBar>,
) -> Entity<Menu> {
    let bar = cx.entity().downgrade();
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
        menu = place_entries(menu, "limit", places, true, move |place, cx| {
            bar.update(cx, |bar, cx| bar.go_on(place, cx)).ok();
        });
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
        let menu = more(shell.clone(), None, &[], cx);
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
            offered: Vec::new(),
            unfolded: false,
            waiting: Listing::default(),
            read: None,
            spinner: cx.new(|cx| StateIcon::new(status, cx)),
            folding: None,
            raised: false,
        }
    }

    /// Whether its page is a panel, whose ground is raised.
    pub(crate) fn set_raised(&mut self, raised: bool, cx: &mut Context<Self>) {
        self.raised = raised;
        cx.notify();
    }

    fn palette(&self, cx: &gpui_kit::App) -> gpui_design_system::Palette {
        match self.raised {
            true => crate::design::on_raised(palette(cx)),
            false => palette(cx),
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
        self.follow_places(cx);
        self.read_waiting();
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
            self.menu = more(self.shell.clone(), bot, &[], cx);
        }
    }

    /// The menu names the places the session may go to, as they are now. One that is open stays as it
    /// is.
    fn follow_places(&mut self, cx: &mut Context<Self>) {
        let places = self.bar.wait().map_or(&[][..], |wait| &wait.places);
        let offered = places.iter().filter(|place| place.continues);
        let offered: Vec<Room> = offered.cloned().collect();
        if !self.is_bot && offered != self.offered && !self.menu.read(cx).is_open() {
            self.menu = more(self.shell.clone(), None, &offered, cx);
            self.offered = offered;
        }
    }

    fn go_on(&mut self, place: &Room, cx: &mut Context<Self>) {
        if self.bar.go_on(&place.title) {
            self.asks.send(goes_on(self.session.clone(), place));
            cx.notify();
        }
    }

    /// The daemon's answer to it, whatever menu asked it: refused, it waits as before.
    pub fn went_on(&mut self, went: &Result<(String, Goes), String>, cx: &mut Context<Self>) {
        self.bar.went_on(matches!(went, Ok((_, Goes::Now))));
        cx.notify();
    }

    fn unfold(&mut self, open: bool, cx: &mut Context<Self>) {
        self.unfolded = open;
        self.read = None;
        self.read_waiting();
        cx.notify();
    }

    /// Reads what waits, while it is unfolded and is not what was read.
    fn read_waiting(&mut self) {
        let now = self.bar.wait().map(|wait| wait.waiting);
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
                toast(Toast::failure(WAITING_UNREAD).detail(why), cx);
            }
        }
        cx.notify();
    }

    /// What waits, unfolded: who or what each thing is from, its first words and when it came.
    fn waiting_list(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette(cx);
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
                .text_detail()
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
            .rounded(radius::CONTROL)
            .border_1()
            .border_color(p.card)
            .bg(p.card)
            .children(rows)
            .test_support()
            .into_any_element()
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
        let p = self.palette(cx);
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
            .text_interface()
            .rounded_t(radius::CARD)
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
                            .text_detail()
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

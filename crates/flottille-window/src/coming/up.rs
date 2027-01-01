//! All that is coming for a bot (#2690), in the panel of what is behind it: its dates, each at its
//! day as in a diary, five then how many more; under them what comes back, its routines, each with
//! its rhythm, those on an event after those with a next run, and the paused ones last. Both are on
//! the same three columns: when, what, the hour. "Plan something" is over the whole list. What is
//! listed and in what order is the daemon's (`bot.coming`); a routine's line, once open, reads the
//! rest of it where it runs (`routine.show`).
//!
//! What moves: a day, a date, a rhythm and a routine unfold as they come, fold away as they go and
//! slide as they move; a line opens and folds what it holds; the words that change fade; what says
//! that nothing is planned takes the place of the list, and gives it back.

use std::collections::{HashMap, HashSet};

use gpui_design_system::listing::Placement;
use gpui_design_system::{
    Button, Icon, Item, ListRow, Listing, Menu, Palette, Skeleton, Unfolding, awaiting, changing,
    icon, palette, presence, space,
};
use gpui_kit::{
    AnyElement, AppContext as _, Context, ElementId, Entity, InteractiveElement, IntoElement,
    ParentElement, Render, ScrollAnchor, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled, TestSupportExt as _, Window, div,
};
use jiff::civil::Date;
use serde_json::{Value, json};

use super::asks::{Act, Asked, Then};
use super::{Comes, ComingDialogs, ComingList, ComingRow, Heard};
use crate::a11y::Told as _;
use crate::design::{self, Scale as _, radius, step};
use crate::message_times;
use crate::month::{day_of, in_full, name_of, short_day};
use crate::routines::{Routine, Run, mode_said};
use crate::sentences::{say, say_count};
use crate::shell::now_ms;

/// The list, its "Plan something", the same under the words that say nothing is planned, and those.
pub const ALL: &str = "coming-all";
pub const PLAN_BUTTON: &str = "coming-plan";
pub const FIRST_PLAN: &str = "coming-plan-first";
pub const EMPTY: &str = "coming-none";
/// What shows the dates past the first ones.
pub const ALL_DATES: &str = "coming-all-dates";
/// The name of the second part: the routines.
pub const COMES_BACK: &str = "coming-comes-back";
/// The confirmation of a routine's removal.
pub const ROUTINE_REMOVAL: &str = "coming-routine-removal";

/// How many dates are shown at first, when there are more than [`ALL_AT_ONCE`].
const FIRST: usize = 5;
const ALL_AT_ONCE: usize = 6;
/// How many runs of a routine are shown at first.
const RUNS: usize = 3;

/// The part `part` of the row of `key`, a date or a routine: `row`, `rest`, `hour`, `line`, and its
/// buttons.
pub fn all_id(key: &str, part: &str) -> ElementId {
    ElementId::Name(format!("{ALL}-{key}-{part}").into())
}

/// What was read of a routine whose line is open.
struct Read {
    routine: Routine,
    runs: Vec<Run>,
}

/// A line of the list: its key, its name, what is under it, its hour, all it says to a screen
/// reader, and what it holds.
struct Line<'a> {
    key: &'a str,
    name: &'a str,
    under: Option<String>,
    hour: AnyElement,
    said: String,
    body: AnyElement,
}

/// A rhythm as the list holds it: the paused ones are apart, last.
#[derive(Clone, Debug, PartialEq)]
struct Rhythm {
    paused: bool,
    said: &'static str,
}

impl Rhythm {
    fn key(&self) -> String {
        format!("{}-{}", self.paused, self.said)
    }
}

pub struct ComingUp {
    asked: Asked,
    name: SharedString,
    list: Entity<ComingList>,
    dialogs: Entity<ComingDialogs>,
    /// The lines open.
    unfolded: HashSet<String>,
    /// All the dates are shown, past the first ones.
    every: bool,
    days: Listing<Date>,
    dates: HashMap<Date, Listing<ComingRow>>,
    rhythms: Listing<Rhythm>,
    routines: HashMap<String, Listing<Comes>>,
    read: HashMap<String, Read>,
    menus: HashMap<String, Entity<Menu>>,
    /// The routines whose every run is shown.
    runs: HashSet<String>,
    /// The routine whose removal is asked, kept while the dialog fades out.
    removing: Option<Comes>,
    asking: bool,
    /// The line to bring into sight: one opened from elsewhere.
    sought: Option<(String, ScrollAnchor)>,
}

impl ComingUp {
    pub(crate) fn new(
        asked: Asked,
        name: SharedString,
        list: Entity<ComingList>,
        dialogs: Entity<ComingDialogs>,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&list, |this, list, cx| {
            let gone: Vec<String> = {
                let list = list.read(cx);
                let known = |key: &String| {
                    list.find(key).is_some() || list.routines().iter().any(|one| one.id == *key)
                };
                this.unfolded
                    .iter()
                    .filter(|key| !known(key))
                    .cloned()
                    .collect()
            };
            for key in gone {
                this.unfolded.remove(&key);
            }
            cx.notify();
        })
        .detach();
        // What an open line says of its routine may have changed with it.
        cx.subscribe(&list, |this, _, _: &Heard, cx| this.read_again(cx))
            .detach();
        Self {
            asked,
            name,
            list,
            dialogs,
            unfolded: HashSet::new(),
            every: false,
            days: Listing::default().at_rest(),
            dates: HashMap::new(),
            rhythms: Listing::default().at_rest(),
            routines: HashMap::new(),
            read: HashMap::new(),
            menus: HashMap::new(),
            runs: HashSet::new(),
            removing: None,
            asking: false,
            sought: None,
        }
    }

    /// The list it draws, of the page it was made with.
    pub(crate) fn of(&self, list: &Entity<ComingList>) -> bool {
        self.list == *list
    }

    /// Reads again the routines whose lines are open.
    pub(crate) fn read_again(&mut self, cx: &mut Context<Self>) {
        let routines = self.list.read(cx).routines().iter();
        let open = routines.filter(|one| self.unfolded.contains(&one.id));
        let open: Vec<Comes> = open.cloned().collect();
        for routine in open {
            self.read_routine(&routine, cx);
        }
    }

    /// Shows the line `key` open, in sight of `scroll`.
    pub(crate) fn seek(&mut self, key: String, scroll: &ScrollHandle, cx: &mut Context<Self>) {
        self.sought = Some((key.clone(), ScrollAnchor::for_handle(scroll.clone())));
        self.unfold(key, true, cx);
    }

    fn unfold(&mut self, key: String, open: bool, cx: &mut Context<Self>) {
        if open {
            let routine = self
                .list
                .read(cx)
                .routines()
                .iter()
                .find(|one| one.id == key);
            if let Some(routine) = routine.cloned() {
                self.read_routine(&routine, cx);
            }
            self.unfolded.insert(key);
        } else {
            self.unfolded.remove(&key);
        }
        cx.notify();
    }

    fn read_routine(&self, routine: &Comes, cx: &mut Context<Self>) {
        let then = Then::Shown {
            id: routine.id.clone(),
        };
        let params = json!({"routine": routine.id});
        self.asked
            .ask(routine.machine.clone(), "routine.show", params, then, cx);
    }

    /// `routine.show` was answered for the line of `id`.
    pub(crate) fn read(&mut self, id: &str, answer: &Value, cx: &mut Context<Self>) {
        let Some(routine) = Routine::of(&answer["routine"]) else {
            return;
        };
        let runs = answer["runs"].as_array().into_iter().flatten();
        let runs = runs.filter_map(Run::of).collect();
        self.read.insert(id.to_owned(), Read { routine, runs });
        cx.notify();
    }

    fn act(&self, routine: &Comes, what: Act, cx: &mut Context<Self>) {
        let then = Then::Acted {
            what,
            name: routine.name.clone(),
        };
        let params = json!({"routine": routine.id});
        self.asked
            .ask(routine.machine.clone(), what.method(), params, then, cx);
    }

    /// Its session opens in the same panel, and what it found is read by the user from now on.
    fn open_run(
        &mut self,
        routine: &Comes,
        run: &Run,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if run.unread() {
            let then = Then::Acted {
                what: Act::Open,
                name: routine.name.clone(),
            };
            let machine = routine.machine.clone();
            let params = json!({"run": run.id});
            self.asked
                .ask(machine, Act::Open.method(), params, then, cx);
        }
        let Some(session) = run.session.clone() else {
            return;
        };
        let (asked, machine) = (self.asked.clone(), routine.machine.clone());
        window.defer(cx, move |window, cx| {
            asked
                .shell
                .update(cx, |shell, cx| {
                    shell.open_listed_session(&session, machine.as_deref(), window, cx)
                })
                .ok();
        });
    }

    fn plan(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let asked = self.asked.clone();
        window.defer(cx, move |window, cx| {
            asked
                .shell
                .update(cx, |shell, cx| shell.plan_for_bot(&asked.bot, window, cx))
                .ok();
        });
    }

    /// The form of `routine` opens once it is read as it is now.
    fn change(&mut self, routine: &Comes, cx: &mut Context<Self>) {
        self.dialogs
            .update(cx, |dialogs, _| dialogs.await_routine(&routine.id));
        let then = Then::Change {
            id: routine.id.clone(),
            machine: routine.machine.clone(),
        };
        let params = json!({"routine": routine.id});
        self.asked
            .ask(routine.machine.clone(), "routine.show", params, then, cx);
    }

    fn ask_removal(&mut self, routine: &Comes, cx: &mut Context<Self>) {
        self.removing = Some(routine.clone());
        self.asking = true;
        cx.notify();
    }

    fn menu(&mut self, routine: &Comes, cx: &mut Context<Self>) -> Entity<Menu> {
        let id = routine.id.clone();
        let (changes, removes) = (cx.entity().downgrade(), cx.entity().downgrade());
        let (a, b) = (routine.clone(), routine.clone());
        let made = self.menus.entry(id.clone()).or_insert_with(|| {
            cx.new(|cx| {
                Menu::new(all_id(&id, "more"), say!("common.more"), cx)
                    .entry(
                        all_id(&id, "change"),
                        say!("common.change"),
                        Some(crate::glyphs::SLIDERS),
                        move |_, cx| {
                            changes.update(cx, |this, cx| this.change(&a, cx)).ok();
                        },
                    )
                    .danger(
                        all_id(&id, "remove"),
                        say!("coming.remove_asks"),
                        move |_, cx| {
                            removes.update(cx, |this, cx| this.ask_removal(&b, cx)).ok();
                        },
                    )
            })
        });
        made.clone()
    }

    /// A line: what it says at the left, its hour at the right, what it holds under it once it is
    /// open.
    fn line(&self, line: Line, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let Line {
            key,
            name,
            under,
            hour,
            said,
            body,
        } = line;
        let under_id = all_id(key, "line");
        let under = gpui_design_system::presence_of(
            all_id(key, "line-shown"),
            under.map(SharedString::from),
            move |said| {
                div()
                    .id(under_id.clone())
                    .text_detail()
                    .text_color(p.faint)
                    .reads(said.clone())
                    .child(said)
                    .test_support()
                    .into_any_element()
            },
        );
        let line = div()
            .min_w_0()
            .min_h(design::SETTING)
            .flex()
            .items_center()
            .gap(space::MD)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_interface()
                            .text_color(p.text)
                            .child(name.to_owned()),
                    )
                    .child(under),
            )
            .child(hour);
        let (toggles, at) = (cx.entity().downgrade(), key.to_owned());
        let row = Unfolding::new(all_id(key, "row"), self.unfolded.contains(key))
            .label(said)
            .line(line)
            .body(body)
            .on_toggle(move |open, _, cx| {
                let key = at.clone();
                toggles
                    .update(cx, |this, cx| this.unfold(key, open, cx))
                    .ok();
            });
        let sought = (self.sought.as_ref()).filter(|(sought, _)| sought == key);
        div()
            .id(all_id(key, "place"))
            .anchor_scroll(sought.map(|(_, anchor)| anchor.clone()))
            .child(row)
            .into_any_element()
    }

    /// The hour at the right of a line.
    fn hour(key: &str, said: String, p: Palette) -> AnyElement {
        let id = all_id(key, "hour");
        changing(
            all_id(key, "hour-fade"),
            SharedString::from(said),
            move |said| {
                div()
                    .id(id)
                    .flex_none()
                    .text_interface()
                    .text_color(p.mute)
                    .reads(said.clone())
                    .child(said)
                    .test_support()
                    .into_any_element()
            },
        )
        .into_any_element()
    }

    /// A date: its first sentence and its hour; once open, the rest, Change and Remove….
    fn date(&self, row: &ComingRow, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let key = &row.key;
        let machine = self.list.read(cx).machine.clone();
        let late = row.late_said(machine.as_deref());
        let when = match &late {
            Some(late) => late.clone(),
            None => message_times::in_full(row.at),
        };
        let hour = match row.late {
            true => {
                let mark = self.list.update(cx, |list, cx| list.at_work(cx));
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(step::TIGHT)
                    .child(mark)
                    .child(Self::hour(key, say!("coming.now").to_owned(), p))
                    .into_any_element()
            }
            false => Self::hour(key, message_times::clock(row.at), p),
        };
        let rest = SharedString::from(match row.rest.is_empty() {
            true => say!("coming.nothing_more").to_owned(),
            false => row.rest.clone(),
        });
        let (changes, removes) = (self.dialogs.downgrade(), self.list.downgrade());
        let (a, b) = (key.clone(), key.clone());
        let ends = div()
            .flex()
            .gap(space::SM)
            .child(
                Button::secondary(all_id(key, "change"), say!("coming.change.open")).on_click(
                    move |_, window, cx| {
                        changes
                            .update(cx, |dialogs, cx| dialogs.change(&a, window, cx))
                            .ok();
                    },
                ),
            )
            .child(
                Button::quiet(all_id(key, "remove"), say!("coming.remove_asks")).on_click(
                    move |_, _, cx| {
                        removes.update(cx, |list, cx| list.ask_removal(&b, cx)).ok();
                    },
                ),
            );
        let body = div()
            .flex()
            .flex_col()
            .gap(space::SM)
            .child(
                div()
                    .id(all_id(key, "rest"))
                    .text_interface()
                    .text_color(p.mute)
                    .reads(rest.clone())
                    .child(rest)
                    .test_support(),
            )
            .child(presence(all_id(key, "ends"), row.wake.is_some(), ends))
            .into_any_element();
        let said = say!("coming.said", what = row.what, when = when);
        let line = Line {
            key,
            name: &row.what,
            under: late,
            hour,
            said,
            body,
        };
        self.line(line, p, cx)
    }

    /// A routine: its name and its hour; once open, what it is asked, how it runs and its last
    /// times.
    fn routine(&mut self, routine: &Comes, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let key = &routine.id;
        let hour = match routine.hour() {
            Some(hour) => Self::hour(key, hour, p),
            None => div().into_any_element(),
        };
        let menu = self.menu(routine, cx);
        let body = div()
            .flex()
            .flex_col()
            .gap(space::LG)
            .child(awaiting(
                all_id(key, "awaiting"),
                !self.read.contains_key(key),
                Skeleton::new(all_id(key, "skeleton")).h(design::SETTING),
                self.facts(routine, p, cx),
            ))
            .child(self.ends(routine, menu, cx))
            .into_any_element();
        let when = match routine.hour().filter(|_| routine.at.is_some()) {
            Some(hour) => say!("coming.rhythm_at", rhythm = routine.rhythm(), hour = hour),
            None => routine.said().unwrap_or_default(),
        };
        let said = say!("coming.said", what = routine.name, when = when);
        let line = Line {
            key,
            name: &routine.name,
            under: routine.said(),
            hour,
            said,
            body,
        };
        self.line(line, p, cx)
    }

    /// Run now, Pause or Resume, and the "⋯".
    fn ends(&self, routine: &Comes, menu: Entity<Menu>, cx: &mut Context<Self>) -> AnyElement {
        let key = &routine.id;
        let (runs, pauses) = (routine.clone(), routine.clone());
        let (label, what) = match routine.paused {
            true => (say!("coming.routine.resume"), Act::Resume),
            false => (say!("coming.routine.pause"), Act::Pause),
        };
        div()
            .flex()
            .items_center()
            .gap(space::SM)
            .child(
                Button::secondary(all_id(key, "run"), say!("coming.routine.run"))
                    .leading(Icon::Play)
                    .on_click(cx.listener(move |this, _, _, cx| this.act(&runs, Act::Run, cx))),
            )
            .child(
                Button::quiet(all_id(key, "pause"), label)
                    .on_click(cx.listener(move |this, _, _, cx| this.act(&pauses, what, cx))),
            )
            .child(div().flex_1())
            .child(menu)
            .into_any_element()
    }

    /// What was read of a routine: what it is asked, four facts, and its last times.
    fn facts(&self, routine: &Comes, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let key = &routine.id;
        let Some(Read {
            routine: read,
            runs,
        }) = self.read.get(key)
        else {
            return div().into_any_element();
        };
        let asks = SharedString::from(read.prompt.clone());
        let next = match (routine.paused, routine.at) {
            (true, _) => say!("coming.paused").to_owned(),
            (false, Some(at)) => message_times::in_full(at),
            (false, None) => read.trigger(),
        };
        let next_named = match &read.event {
            Some(_) => say!("coming.routine.runs_when"),
            None => say!("coming.routine.next_time"),
        };
        let rings = match read.rings.as_str() {
            "never" => say!("coming.routine.rings_never"),
            "new" => say!("coming.routine.rings_new"),
            _ => say!("coming.routine.rings_something"),
        };
        let facts = [
            ("next", next_named, next),
            (
                "mode",
                say!("coming.routine.may"),
                mode_said(&read.mode).to_owned(),
            ),
            ("agent", say!("coming.routine.runs_on"), read.agent()),
            ("rings", say!("coming.routine.rings"), rings.to_owned()),
        ];
        let tiles = facts.map(|(part, name, said)| {
            let said = SharedString::from(said);
            let id = all_id(key, part);
            div()
                .flex_1()
                .min_w(design::coming::TILE)
                .flex()
                .flex_col()
                .gap(space::XS)
                .px(step::WIDE)
                .py(space::MD)
                .rounded(radius::CARD)
                .bg(p.card)
                .child(
                    div()
                        .text_small()
                        .text_color(p.mute)
                        .child(SharedString::from(name)),
                )
                .child(changing(
                    all_id(key, &format!("{part}-fade")),
                    said,
                    move |said| {
                        div()
                            .id(id)
                            .text_heading()
                            .text_color(p.text)
                            .reads(said.clone())
                            .child(said)
                            .test_support()
                            .into_any_element()
                    },
                ))
        });
        div()
            .flex()
            .flex_col()
            .gap(space::LG)
            .child(
                div()
                    .id(all_id(key, "rest"))
                    .text_interface()
                    .text_color(p.mute)
                    .reads(asks.clone())
                    .child(asks)
                    .test_support(),
            )
            .child(div().flex().flex_wrap().gap(space::SM).children(tiles))
            .child(self.last_times(routine, runs, p, cx))
            .into_any_element()
    }

    /// The last times a routine ran, each of which opens its session.
    fn last_times(
        &self,
        routine: &Comes,
        runs: &[Run],
        p: Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = &routine.id;
        let now = now_ms();
        let shown = match self.runs.contains(key) {
            true => runs.len(),
            false => runs.len().min(RUNS),
        };
        let rows = runs.iter().enumerate().map(|(at, run)| {
            let id = all_id(key, &format!("run-{}", run.id));
            let (mark, ink) = match run.outcome.as_str() {
                "failed" => (Icon::Close, p.fail),
                "nothing" | "skipped" | "running" => (Icon::Clock, p.faint),
                _ => (Icon::Check, p.ok),
            };
            let when = SharedString::from(message_times::brief(run.started_at, now));
            let mut row = ListRow::new(id.clone(), run.said())
                .leading(icon(mark).size(design::list::PICTURE).text_color(ink))
                .trailing(
                    div()
                        .id(all_id(key, &format!("run-{}-when", run.id)))
                        .text_small()
                        .text_color(p.faint)
                        .reads(when.clone())
                        .child(when)
                        .test_support(),
                );
            if run.unread() {
                row = row.tag(say!("coming.routine.unread"));
            }
            if run.session.is_some() {
                let (routine, run) = (routine.clone(), run.clone());
                row = row.on_click(cx.listener(move |this, _, window, cx| {
                    this.open_run(&routine, &run, window, cx)
                }));
            }
            presence(
                all_id(key, &format!("run-{}-shown", run.id)),
                at < shown,
                div().pb(design::list::BETWEEN).child(row),
            )
        });
        let rows: Vec<_> = rows.collect();
        let none = div()
            .id(all_id(key, "no-run"))
            .text_interface()
            .text_color(p.faint)
            .reads(say!("coming.routine.no_run"))
            .child(say!("coming.routine.no_run"))
            .test_support();
        let more = runs.len() - shown;
        let all = key.clone();
        let more = (more > 0).then(|| {
            Button::quiet(
                all_id(key, "runs-more"),
                say_count!("coming.more", more as u64),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.runs.insert(all.clone());
                cx.notify();
            }))
        });
        div()
            .flex()
            .flex_col()
            .gap(space::XS)
            .child(
                div()
                    .text_heading()
                    .text_color(p.text)
                    .child(say!("coming.routine.last_times")),
            )
            .child(presence(all_id(key, "no-run-shown"), runs.is_empty(), none))
            .child(div().flex().flex_col().children(rows))
            .child(div().flex().children(more))
            .into_any_element()
    }

    /// The groups of a part, one under the other: the gap is theirs as they come and go.
    fn groups(items: Vec<AnyElement>) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(step::WIDE)
            .children(items)
            .into_any_element()
    }

    /// What is at a side of the list and the card beside it: on the same columns for both parts.
    fn beside(side: AnyElement, rows: Vec<AnyElement>, p: Palette) -> AnyElement {
        div()
            .flex()
            .items_start()
            .gap(step::SNUG)
            .child(
                div()
                    .flex_none()
                    .w(design::coming::WHEN)
                    .min_h(design::PANEL_LINE + space::XS + space::XS)
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .text_center()
                    .child(side),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .rounded(radius::CARD)
                    .bg(design::on_raised(p).card)
                    .p(space::XS)
                    .child(crate::tree::lines(rows)),
            )
            .into_any_element()
    }

    /// A day as in a diary: the name of the day over its number.
    fn day(day: Date, today: Date, p: Palette) -> AnyElement {
        let ahead = day.duration_since(today).as_hours() / 24;
        let (word, ink) = match ahead {
            0 => (say!("coming.today"), p.text),
            1 => (say!("coming.tomorrow"), p.mute),
            _ => (short_day(day), p.mute),
        };
        let said = in_full(day);
        div()
            .id(all_id(&day.to_string(), "day"))
            .reads(said)
            .flex()
            .flex_col()
            .items_center()
            .child(div().text_small().text_color(ink).child(word))
            .child(
                div()
                    .text_title()
                    .text_color(p.text)
                    .child(day.day().to_string()),
            )
            .test_support()
            .into_any_element()
    }

    /// The name of a part, over its card: a month, or what comes back.
    fn heading(id: ElementId, said: &'static str, p: Palette) -> AnyElement {
        div()
            .id(id)
            .pl(design::coming::WHEN + step::SNUG)
            .pt(space::SM)
            .pb(space::XS)
            .text_heading()
            .text_color(p.mute)
            .reads(said)
            .child(said)
            .test_support()
            .into_any_element()
    }

    /// The dates shown, each at its day.
    fn diary(&mut self, rows: Vec<ComingRow>, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let (clock, reduce) = (cx.background_executor().now(), cx.reduce_motion());
        let mut days: Vec<(Date, Vec<ComingRow>)> = Vec::new();
        for row in rows {
            let day = day_of(row.at);
            match days.last_mut().filter(|(last, _)| *last == day) {
                Some((_, rows)) => rows.push(row),
                None => days.push((day, vec![row])),
            }
        }
        // A day twice: what came late, then a date of the same day after one of another.
        let mut once: Vec<(Date, Vec<ComingRow>)> = Vec::new();
        for (day, rows) in days {
            match once.iter_mut().find(|(known, _)| *known == day) {
                Some((_, known)) => known.extend(rows),
                None => once.push((day, rows)),
            }
        }
        self.days.sync(
            once.iter().map(|(day, _)| (day.to_string(), *day)),
            clock,
            reduce,
        );
        for (day, rows) in once {
            // A day comes whole: what is in it at first does not unfold by itself.
            let side = (self.dates.entry(day)).or_insert_with(|| Listing::default().at_rest());
            let rows = rows.into_iter().map(|row| (row.key.clone(), row));
            side.sync(rows, clock, reduce);
        }
        let drawn: Vec<(Date, Placement)> = self
            .days
            .rows()
            .map(|row| (*row.value, row.placement))
            .collect();
        self.dates
            .retain(|day, _| drawn.iter().any(|(drawn, _)| drawn == day));
        let today = day_of(now_ms());
        let mut month = today.month();
        let mut items = Vec::new();
        for (day, placement) in drawn {
            let rows: Vec<(ComingRow, Placement)> = (self.dates.get(&day))
                .map(|side| {
                    let rows = side.rows();
                    rows.map(|row| (row.value.clone(), row.placement)).collect()
                })
                .unwrap_or_default();
            let lines = rows
                .into_iter()
                .map(|(row, placement)| {
                    let line = self.date(&row, p, cx);
                    Item::new(all_id(&row.key, "item"), placement, line)
                        .gap(design::list::BETWEEN)
                        .into_any_element()
                })
                .collect();
            let key = day.to_string();
            let named = std::mem::replace(&mut month, day.month()) != day.month();
            let content = div()
                .flex()
                .flex_col()
                .child(presence(
                    all_id(&key, "month-shown"),
                    named,
                    Self::heading(all_id(&key, "month"), name_of(day.month()), p),
                ))
                .child(Self::beside(Self::day(day, today, p), lines, p));
            items.push(
                Item::new(all_id(&key, "day-item"), placement, content)
                    .gap(step::WIDE)
                    .into_any_element(),
            );
        }
        Self::groups(items)
    }

    /// What comes back, those of one rhythm together.
    fn comes_back(
        &mut self,
        routines: Vec<Comes>,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (clock, reduce) = (cx.background_executor().now(), cx.reduce_motion());
        let mut groups: Vec<(Rhythm, Vec<Comes>)> = Vec::new();
        for routine in routines {
            let rhythm = Rhythm {
                paused: routine.paused,
                said: routine.rhythm(),
            };
            match groups.iter_mut().find(|(known, _)| *known == rhythm) {
                Some((_, known)) => known.push(routine),
                None => groups.push((rhythm, vec![routine])),
            }
        }
        self.rhythms.sync(
            groups
                .iter()
                .map(|(rhythm, _)| (rhythm.key(), rhythm.clone())),
            clock,
            reduce,
        );
        for (rhythm, routines) in groups {
            let side = self.routines.entry(rhythm.key());
            let side = side.or_insert_with(|| Listing::default().at_rest());
            let rows = routines.into_iter().map(|one| (one.id.clone(), one));
            side.sync(rows, clock, reduce);
        }
        let drawn: Vec<(Rhythm, Placement)> = self
            .rhythms
            .rows()
            .map(|row| (row.value.clone(), row.placement))
            .collect();
        self.routines
            .retain(|key, _| drawn.iter().any(|(rhythm, _)| rhythm.key() == *key));
        let mut items = Vec::new();
        for (rhythm, placement) in drawn {
            let key = rhythm.key();
            let rows: Vec<(Comes, Placement)> = (self.routines.get(&key))
                .map(|side| {
                    let rows = side.rows();
                    rows.map(|row| (row.value.clone(), row.placement)).collect()
                })
                .unwrap_or_default();
            let lines = rows
                .into_iter()
                .map(|(routine, placement)| {
                    let line = self.routine(&routine, p, cx);
                    Item::new(all_id(&routine.id, "item"), placement, line)
                        .gap(design::list::BETWEEN)
                        .into_any_element()
                })
                .collect();
            let side = div()
                .id(all_id(&key, "rhythm"))
                .text_small()
                .text_color(p.mute)
                .reads(rhythm.said)
                .child(rhythm.said)
                .test_support()
                .into_any_element();
            items.push(
                Item::new(
                    all_id(&key, "rhythm-item"),
                    placement,
                    Self::beside(side, lines, p),
                )
                .gap(step::WIDE)
                .into_any_element(),
            );
        }
        Self::groups(items)
    }

    /// The confirmation of a routine's removal.
    fn removal(&self, cx: &mut Context<Self>) -> gpui_design_system::Confirm {
        let name = self.removing.as_ref().map_or("", |one| one.name.as_str());
        let (removes, closes) = (cx.entity().downgrade(), cx.entity().downgrade());
        let title = say!("coming.routine.removal.title", name = name);
        crate::dialogs::confirm(ROUTINE_REMOVAL, title, self.asking, cx)
            .sentence(say!("coming.routine.removal.sentence"))
            .action(say!("coming.remove"))
            .on_confirm(move |_, cx| {
                removes
                    .update(cx, |this, cx| {
                        if let Some(routine) = this.removing.clone().filter(|_| this.asking) {
                            this.asking = false;
                            this.act(&routine, Act::Remove, cx);
                        }
                        cx.notify();
                    })
                    .ok();
            })
            .on_cancel(move |_, cx| {
                closes
                    .update(cx, |this, cx| {
                        this.asking = false;
                        cx.notify();
                    })
                    .ok();
            })
    }
}

impl Render for ComingUp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let list = self.list.read(cx);
        let waits = !list.read;
        let mut dates: Vec<ComingRow> = list.dates().cloned().collect();
        let routines = list.routines().to_vec();
        let none = dates.is_empty() && routines.is_empty();
        // One past the first ones is opened from elsewhere, or was: they are all shown.
        let past = dates.iter().skip(FIRST);
        let sought = past.into_iter().any(|row| self.unfolded.contains(&row.key));
        self.every |= sought;
        let rest = match self.every || dates.len() <= ALL_AT_ONCE {
            true => 0,
            false => dates.len() - FIRST,
        };
        dates.truncate(dates.len() - rest);
        let returns = !routines.is_empty();
        let diary = self.diary(dates, p, cx);
        let comes_back = self.comes_back(routines, p, cx);
        if let Some((_, anchor)) = self.sought.take_if(|_| !waits) {
            anchor.scroll_to(window, cx);
        }
        let plan = |id: &'static str, cx: &mut Context<Self>| {
            Button::secondary(id, say!("coming.plan.title"))
                .leading(Icon::Plus)
                .on_click(cx.listener(|this, _, window, cx| this.plan(window, cx)))
        };
        let top = div()
            .flex()
            .items_center()
            .gap(step::WIDE)
            .pl(space::MD)
            .pb(space::LG)
            .child(
                div()
                    .flex_1()
                    .text_interface()
                    .text_color(p.mute)
                    .child(say!("coming.all", bot = self.name)),
            )
            .child(plan(PLAN_BUTTON, cx));
        let empty = say!("coming.none", bot = self.name);
        let empty = div()
            .flex()
            .flex_col()
            .items_start()
            .gap(space::LG)
            .pt(step::WIDE)
            .child(
                div()
                    .id(EMPTY)
                    .text_interface()
                    .text_color(p.faint)
                    .reads(SharedString::from(empty.clone()))
                    .child(empty)
                    .test_support(),
            )
            .child(plan(FIRST_PLAN, cx));
        let more = gpui_design_system::presence_of(
            "coming-all-dates-shown",
            (rest > 0).then(|| say_count!("coming.more_dates", rest as u64).into()),
            {
                let this = cx.entity().downgrade();
                move |said: SharedString| {
                    let this = this.clone();
                    div()
                        .flex()
                        .pl(design::coming::WHEN)
                        .pt(step::WIDE)
                        .child(Button::quiet(ALL_DATES, said).on_click(move |_, _, cx| {
                            this.update(cx, |this, cx| {
                                this.every = true;
                                cx.notify();
                            })
                            .ok();
                        }))
                        .into_any_element()
                }
            },
        );
        let listed = div()
            .flex()
            .flex_col()
            .child(presence("coming-top-shown", !none, top))
            .child(diary)
            .child(more)
            .child(presence(
                "coming-comes-back-shown",
                returns,
                Self::heading(COMES_BACK.into(), say!("coming.comes_back"), p),
            ))
            .child(comes_back)
            .child(presence("coming-none-shown", none, empty));
        div()
            .id(ALL)
            .child(awaiting(
                "coming-all-awaiting",
                waits,
                Skeleton::new("coming-all-skeleton").h(design::PANEL_LINE + design::PANEL_LINE),
                listed,
            ))
            .child(self.removal(cx))
            .test_support()
    }
}

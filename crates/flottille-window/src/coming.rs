//! What is coming (`docs/bots.md`, "What is coming"). Beside a bot's talk, the next three of the
//! dates it keeps and of its routines together, by their hour, then how many more, which opens them
//! all (`coming/dialogs.rs`), in two parts: its dates, then what comes back, each with its rhythm. In
//! the rail of a session's page, the dates its agent keeps, each with its Remove, which asks first.
//! The agent sets them, in the conversation; without any, the section is not there.

mod dialogs;

pub use dialogs::{ALL, CHANGE, COMES_BACK, ComingDialogs, all_id};

use gpui_design_system::{
    Button, Confirm, Group, Icon, Item, ListRow, Listing, Palette, Placement, ScrollArea, changing,
    icon, palette, presence, presence_of, space, tipped_when_cut,
};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, InteractiveElement, IntoElement,
    ParentElement, Render, ScrollHandle, SharedString, Styled, TestSupportExt as _, WeakEntity,
    Window, div, px,
};
use jiff::tz::{Offset, TimeZone};
use serde_json::Value;

use crate::a11y::Told as _;
use crate::design::{self, Scale as _, step};
use crate::message_times;
use crate::routines::next_said;
use crate::sentences::{say, say_count};
use crate::session::{RAIL_LIST_MAX, SessionPage};
use crate::shell::now_ms;
use crate::state::{AgentState, StateIcon, Status};
use crate::subscriptions::SubscriptionRow;

/// The heading of the section, its name in what the window keeps, and its scroll area.
pub const HEADING: &str = "rail-coming-heading";
pub const SECTION: &str = "coming";
pub const AREA: &str = "rail-coming-area";
/// What says how many more are coming than those beside the talk, and opens them all.
pub const MORE: &str = "coming-more";
/// How many are beside the talk when there are more than [`ALL_BESIDE`], which are all there.
const BESIDE: usize = 3;
const ALL_BESIDE: usize = 4;
/// The confirmation of a removal, one for each kind of page.
pub const REMOVAL: &str = "coming-removal";

/// The part `part` of the row of `key` (a wake's subscription, or a routine): `row`, `what`,
/// `when`, `remove`.
pub fn part_id(key: &str, part: &str) -> ElementId {
    ElementId::Name(format!("coming-{key}-{part}").into())
}

/// Something that is coming.
#[derive(Clone, Debug, PartialEq)]
pub struct ComingRow {
    /// What it is known by however it is changed: the id a wake was first set under, or the routine.
    pub key: String,
    /// The wake as it is now, which its change and its removal name; none for a routine, nor for a
    /// wake that came.
    pub wake: Option<String>,
    pub at: u64,
    /// What for, on one line: of a bot's date the first sentence, `rest` being what follows it.
    pub what: String,
    pub rest: String,
    /// The whole text of a date, as its change takes it up.
    pub why: String,
    /// The days a routine comes back on (`every day`), none for a date the agent keeps.
    pub days: Option<String>,
    /// The other machine the routine runs on.
    pub machine: Option<String>,
    /// Its hour passed while nothing could wake the bot, which is at it now.
    pub late: bool,
}

/// What is coming for an agent, and whose clocks the hours it is asked are read on.
#[derive(Clone, Debug, PartialEq)]
pub struct Coming {
    pub rows: Vec<ComingRow>,
    pub zone: TimeZone,
}

/// `text` with none of its characters hiding from who reads it.
fn unhidden(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_whitespace() || !flottille_link::hidden(*c))
        .collect()
}

/// The same on one line.
fn shown(text: &str) -> String {
    let words = unhidden(text);
    words.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The first sentence of `text`, or its first line, and what follows it.
fn first_sentence(text: &str) -> (String, String) {
    let text = unhidden(text);
    let text = text.trim();
    let mut ends = text.char_indices().peekable();
    let mut end = text.len();
    while let Some((at, c)) = ends.next() {
        let over = ends.peek().is_none_or(|(_, next)| next.is_whitespace());
        if c == '\n' {
            end = at;
            break;
        }
        if matches!(c, '.' | '!' | '?') && over {
            end = at + c.len_utf8();
            break;
        }
    }
    let (first, rest) = text.split_at(end);
    let first = first.strip_suffix('.').unwrap_or(first);
    (shown(first), rest.trim().to_owned())
}

impl Coming {
    /// `bot.coming`'s answer: what came late, the dates the bot keeps, then its routines.
    pub fn of(answer: &Value) -> Coming {
        let text = |value: &Value| value.as_str().map(str::to_owned);
        let part = |part: &str| answer[part].as_array().into_iter().flatten();
        let date = |wake: &Value, late: bool| {
            let id = text(&wake["wake"])?;
            let why = unhidden(wake["why"].as_str().unwrap_or_default());
            let (what, rest) = first_sentence(&why);
            Some(ComingRow {
                key: text(&wake["first"]).unwrap_or_else(|| id.clone()),
                wake: (!late).then_some(id),
                at: wake["at"].as_u64()?,
                what,
                rest,
                why,
                days: None,
                machine: None,
                late,
            })
        };
        let routine = |routine: &Value| {
            let schedule = routine["schedule"].as_str().unwrap_or_default();
            let days = schedule.rsplit_once(' ').map_or(schedule, |(days, _)| days);
            Some(ComingRow {
                key: text(&routine["routine"])?,
                wake: None,
                at: routine["at"].as_u64()?,
                what: shown(routine["name"].as_str().unwrap_or_default()),
                rest: String::new(),
                why: String::new(),
                days: Some(days.to_owned()),
                machine: text(&routine["machine"]),
                late: false,
            })
        };
        let rows = part("late").filter_map(|wake| date(wake, true));
        let rows = rows.chain(part("wakes").filter_map(|wake| date(wake, false)));
        let rows = rows.chain(part("routines").filter_map(routine)).collect();
        let zone = &answer["zone"];
        // A zone this machine does not know by its name is as far from UTC as it is now.
        let named = zone["name"].as_str().and_then(|n| TimeZone::get(n).ok());
        let fixed = || {
            let seconds = i32::try_from(zone["offset"].as_i64()?).ok()?;
            Some(TimeZone::fixed(Offset::from_seconds(seconds).ok()?))
        };
        let zone = named.or_else(fixed).unwrap_or_else(TimeZone::system);
        Coming { rows, zone }
    }

    /// The wakes among the subscriptions of a session's tree, the next one first.
    pub fn wakes_of(subscriptions: &[SubscriptionRow]) -> Coming {
        let mut rows: Vec<ComingRow> = subscriptions
            .iter()
            .filter(|row| row.wake)
            .map(|row| ComingRow {
                key: row.id.clone(),
                wake: Some(row.id.clone()),
                at: row.expires_at,
                what: shown(&row.pull),
                rest: String::new(),
                why: row.pull.clone(),
                days: None,
                machine: None,
                late: false,
            })
            .collect();
        rows.sort_by_key(|row| row.at);
        let zone = TimeZone::system();
        Coming { rows, zone }
    }
}

impl ComingRow {
    /// When, in the few letters a line beside the talk has room for: `Mon 08:30`, `now`.
    pub fn due(&self, now: u64) -> String {
        match self.late {
            true => say!("coming.now").to_owned(),
            false => message_times::due(self.at, now),
        }
    }

    /// Why it is done now, for one that came late to a bot of `machine`, none for this one: `Doing it
    /// now: This PC was off at 14:00`.
    pub fn late_said(&self, machine: Option<&str>) -> Option<String> {
        self.late.then(|| {
            let at = message_times::clock(self.at);
            match machine {
                Some(machine) => say!("coming.late_there", machine = machine, at = at),
                None => say!("coming.late", at = at),
            }
        })
    }

    /// `Monday 08:30` at `now`, or `every day, next on Tuesday 07:00`. The days are the daemon's
    /// words, those a schedule is written with.
    pub fn when(&self, now: u64) -> String {
        let at = next_said(self.at, now);
        let Some(days) = &self.days else {
            return at;
        };
        let often = match days.trim_end_matches('s') {
            "weekday" => say!("coming.days.weekdays"),
            "weekend" => say!("coming.days.weekends"),
            "monday" => say!("coming.days.mondays"),
            "tuesday" => say!("coming.days.tuesdays"),
            "wednesday" => say!("coming.days.wednesdays"),
            "thursday" => say!("coming.days.thursdays"),
            "friday" => say!("coming.days.fridays"),
            "saturday" => say!("coming.days.saturdays"),
            "sunday" => say!("coming.days.sundays"),
            _ => say!("coming.days.every"),
        };
        match &self.machine {
            Some(machine) => say!(
                "coming.next_there",
                often = often,
                at = at,
                machine = machine
            ),
            None => say!("coming.next", often = often, at = at),
        }
    }
}

/// The card of the date `row` in the conversation of the bot that set it, whose parts are `id` of
/// `date`, `date-said`, `date-what`, `date-remove` and `date-change`.
pub(crate) fn card(
    id: &dyn Fn(&str) -> ElementId,
    row: &ComingRow,
    page: WeakEntity<SessionPage>,
    p: Palette,
) -> AnyElement {
    let said = SharedString::from(message_times::in_full(row.at));
    let what = SharedString::from(row.what.clone());
    let (changes, removes) = (page.clone(), page);
    let (a, b) = (row.key.clone(), row.key.clone());
    let (said_id, what_id) = (id("date-said"), id("date-what"));
    div()
        .id(id("date"))
        .flex()
        .items_center()
        .gap(space::MD)
        .p(step::WIDE)
        .rounded(design::radius::CARD)
        .bg(p.card)
        .child(
            icon(Icon::Clock)
                .flex_none()
                .size(design::list::PICTURE)
                .text_color(p.mute),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(changing(id("date-said-fade"), said, move |said| {
                    div()
                        .id(said_id)
                        .text_heading()
                        .reads(said.clone())
                        .child(said)
                        .test_support()
                        .into_any_element()
                }))
                .child(changing(id("date-what-fade"), what, move |what| {
                    div()
                        .id(what_id)
                        .text_detail()
                        .text_color(p.faint)
                        .reads(what.clone())
                        .child(what)
                        .test_support()
                        .into_any_element()
                })),
        )
        .child(
            Button::quiet(id("date-remove"), say!("coming.remove_asks")).on_click(
                move |_, _, cx| {
                    let list = removes.read_with(cx, |page, _| page.coming().clone());
                    if let Ok(list) = list {
                        list.update(cx, |list, cx| list.ask_removal(&b, cx));
                    }
                },
            ),
        )
        .child(
            Button::secondary(id("date-change"), say!("coming.change.open")).on_click(
                move |_, window, cx| {
                    changes
                        .update(cx, |page, cx| page.change_date(&a, window, cx))
                        .ok();
                },
            ),
        )
        .test_support()
        .into_any_element()
}

/// The dates of a page's agent, in its rail.
pub struct ComingList {
    page: WeakEntity<SessionPage>,
    /// The bot whose page it is; a session's draws its own heading and scrolls by itself, where the
    /// sections of a bot's rail share its height (`rail_layout`).
    bot: Option<String>,
    /// The machine the bot runs on when it is another.
    machine: Option<String>,
    rows: Vec<ComingRow>,
    /// Whose clocks an hour given to a wake is read on.
    zone: TimeZone,
    listing: Listing<ComingRow>,
    /// The mark of what the bot is at now.
    at_work: Option<Entity<StateIcon>>,
    /// The instant the dates are said at: it moves on only when one of their words changes.
    now: u64,
    /// Whether a session's section is unfolded.
    open: bool,
    scroll: ScrollHandle,
    /// The row whose removal is asked, kept while the dialog fades out.
    removing: Option<ComingRow>,
    asking: bool,
}

impl ComingList {
    pub fn new(page: WeakEntity<SessionPage>) -> Self {
        Self {
            page,
            bot: None,
            machine: None,
            rows: Vec::new(),
            zone: TimeZone::system(),
            listing: Listing::default(),
            at_work: None,
            now: now_ms(),
            open: true,
            scroll: ScrollHandle::new(),
            removing: None,
            asking: false,
        }
    }

    pub fn set_bot(&mut self, name: &str, machine: Option<String>, cx: &mut Context<Self>) {
        if self.bot.as_deref() != Some(name) || self.machine != machine {
            self.bot = Some(name.to_owned());
            self.machine = machine;
            cx.notify();
        }
    }

    pub fn is_bot(&self) -> bool {
        self.bot.is_some()
    }

    pub fn rows(&self) -> &[ComingRow] {
        &self.rows
    }

    /// The one known by `key`, while it is coming.
    pub fn find(&self, key: &str) -> Option<&ComingRow> {
        self.rows.iter().find(|row| row.key == key)
    }

    /// Those beside a bot's talk: what it is at now, then its dates and its routines together, by
    /// their hour.
    fn beside(&self) -> Vec<ComingRow> {
        let mut rows = self.rows.clone();
        rows.sort_by_key(|row| (!row.late, row.at));
        if rows.len() > ALL_BESIDE {
            rows.truncate(BESIDE);
        }
        rows
    }

    pub fn set(&mut self, coming: Coming, cx: &mut Context<Self>) {
        self.zone = coming.zone;
        let rows = coming.rows;
        if self.rows == rows {
            return;
        }
        // Gone meanwhile (it came, or the agent dropped it): there is nothing left to confirm.
        self.asking &= self
            .removing
            .as_ref()
            .is_some_and(|asked| rows.iter().any(|row| row.key == asked.key));
        self.rows = rows;
        self.now = now_ms();
        cx.notify();
    }

    /// A day that passes changes how a date is said: drawn again only then.
    pub fn tick(&mut self, now: u64, cx: &mut Context<Self>) {
        if self
            .rows
            .iter()
            .any(|row| row.when(now) != row.when(self.now) || row.due(now) != row.due(self.now))
        {
            self.now = now;
            cx.notify();
        }
    }

    /// "Remove" on a row: its confirmation opens.
    pub fn ask_removal(&mut self, key: &str, cx: &mut Context<Self>) {
        if let Some(row) = self.find(key).filter(|row| row.wake.is_some()) {
            self.removing = Some(row.clone());
            self.asking = true;
            cx.notify();
        }
    }

    /// The confirmation of a removal, which a bot's page draws (`ComingDialogs`), and the rail of a
    /// session's.
    pub fn confirm<T: 'static>(list: &Entity<Self>, cx: &mut Context<T>) -> Confirm {
        let this = list.read(cx);
        let open = this.asking;
        let (what, at) = match &this.removing {
            Some(row) => (row.what.clone(), next_said(row.at, this.now)),
            None => Default::default(),
        };
        let sentence = match &this.bot {
            Some(bot) => say!("coming.removal.of_a_bot", bot = bot, what = what, at = at),
            None => say!("coming.removal.of_an_agent", what = what, at = at),
        };
        let (removes, closes) = (list.downgrade(), list.downgrade());
        crate::dialogs::confirm(REMOVAL, say!("coming.removal.title"), open, cx)
            .sentence(sentence)
            .action(say!("coming.remove"))
            .on_confirm(move |_, cx| {
                removes
                    .update(cx, |list, cx| {
                        let asked = list.removing.as_ref().and_then(|row| row.wake.clone());
                        if let Some(wake) = asked.filter(|_| std::mem::take(&mut list.asking)) {
                            list.page
                                .update(cx, |page, cx| page.remove_wake(&wake, cx))
                                .ok();
                        }
                        cx.notify();
                    })
                    .ok();
            })
            .on_cancel(move |_, cx| {
                closes
                    .update(cx, |list, cx| {
                        list.asking = false;
                        cx.notify();
                    })
                    .ok();
            })
    }

    /// The mark of what the bot is at now: that of a task in progress.
    fn at_work(&mut self, cx: &mut App) -> Entity<StateIcon> {
        let made = self.at_work.get_or_insert_with(|| {
            let status = cx.new(|_| Status::new(AgentState::Running));
            cx.new(|cx| StateIcon::new(status, cx))
        });
        made.clone()
    }

    /// Those beside a bot's talk, a line each, a click on which opens it among them all, then how many
    /// more there are.
    fn beside_the_talk(&mut self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let beside = self.beside();
        let more = self.rows.len() - beside.len();
        self.listing.sync(
            beside.into_iter().map(|row| (row.key.clone(), row)),
            cx.background_executor().now(),
            cx.reduce_motion(),
        );
        let drawn: Vec<(ComingRow, Placement)> = self
            .listing
            .rows()
            .map(|row| (row.value.clone(), row.placement))
            .collect();
        let page = self.page.clone();
        let opens = |key: Option<String>| {
            let page = page.clone();
            move |window: &mut Window, cx: &mut App| {
                let key = key.clone();
                page.update(cx, |page, cx| page.open_coming(key, window, cx))
                    .ok();
            }
        };
        let mark = match drawn.iter().any(|(row, _)| row.late) {
            true => Some(self.at_work(cx)),
            false => None,
        };
        let mut lines: Vec<AnyElement> = Vec::new();
        for (row, placement) in drawn {
            let open = opens(Some(row.key.clone()));
            let when_id = part_id(&row.key, "when");
            let due = changing(
                part_id(&row.key, "when-fade"),
                SharedString::from(row.due(self.now)),
                move |said| {
                    div()
                        .id(when_id)
                        .text_small()
                        .text_color(p.faint)
                        .reads(said.clone())
                        .child(said)
                        .test_support()
                        .into_any_element()
                },
            );
            let line = ListRow::new(part_id(&row.key, "row"), row.what.clone())
                .leading(match mark.clone().filter(|_| row.late) {
                    Some(mark) => mark.into_any_element(),
                    None => icon(Icon::Clock)
                        .size(design::list::PICTURE)
                        .text_color(p.faint)
                        .into_any_element(),
                })
                .trailing(due)
                .on_click(move |_, window, cx| open(window, cx));
            let line = match row.late_said(self.machine.as_deref()) {
                Some(why) => line.line(why),
                None => line,
            };
            lines.push(
                Item::new(part_id(&row.key, "item"), placement, line)
                    .gap(design::list::BETWEEN)
                    .into_any_element(),
            );
        }
        // It folds away with the last it said.
        let more = (more > 0).then(|| say_count!("coming.more", more as u64).into());
        let open = opens(None);
        let rest = presence_of("coming-more-shown", more, move |said| {
            ListRow::new(MORE, said)
                .on_click(move |_, window, cx| open(window, cx))
                .into_any_element()
        });
        div()
            .id("bot-coming")
            .w_full()
            .child(crate::tree::lines(lines))
            .child(rest.space(design::list::BETWEEN))
            .test_support()
            .into_any_element()
    }

    /// A row of a session's: what for, whole in its tooltip, then when and how often under it.
    fn row(
        &self,
        row: &ComingRow,
        p: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let part = |name: &str| part_id(&row.key, name);
        let what = div()
            .id(part("what"))
            .text_interface()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis()
            .reads(SharedString::from(row.what.clone()))
            .child(SharedString::from(row.what.clone()));
        let what = tipped_when_cut(what, row.what.clone(), window, cx);
        let when_id = part("when");
        let when = changing(
            part("when-fade"),
            SharedString::from(row.when(self.now)),
            move |said| {
                div()
                    .id(when_id)
                    .text_detail()
                    .text_color(p.faint)
                    .reads(said.clone())
                    .child(said)
                    .test_support()
                    .into_any_element()
            },
        );
        let (list, key) = (cx.entity().downgrade(), row.key.clone());
        let remove = Button::icon(part("remove"), Icon::Close, say!("coming.remove")).on_click(
            move |_, _, cx| {
                list.update(cx, |list, cx| list.ask_removal(&key, cx)).ok();
            },
        );
        div()
            .id(part("row"))
            .flex()
            .items_start()
            .gap(space::SM)
            .min_w_0()
            .p(space::SM)
            .child(
                icon(Icon::Clock)
                    .flex_none()
                    .mt(step::HAIR)
                    .size(px(14.))
                    .text_color(p.faint),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(what)
                    .child(when),
            )
            .child(remove)
            .test_support()
            .into_any_element()
    }
}

impl Render for ComingList {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        if self.is_bot() {
            return self.beside_the_talk(p, cx);
        }
        self.listing.sync(
            self.rows.iter().map(|row| (row.key.clone(), row.clone())),
            cx.background_executor().now(),
            cx.reduce_motion(),
        );
        let drawn: Vec<(ComingRow, Placement)> = self
            .listing
            .rows()
            .map(|row| (row.value.clone(), row.placement))
            .collect();
        let present = !drawn.is_empty();
        let rows: Vec<AnyElement> = drawn
            .into_iter()
            .map(|(row, placement)| {
                let content = self.row(&row, p, window, cx);
                Item::new(part_id(&row.key, "item"), placement, content).into_any_element()
            })
            .collect();
        let this = cx.entity().downgrade();
        let section = div()
            .id("rail-coming")
            .flex()
            .flex_col()
            .border_t_1()
            .border_color(p.line)
            .pt(space::SM)
            .pb(space::MD)
            .child(
                Group::new(HEADING, say!("coming.title"), self.rows.len())
                    .header_height(px(32.))
                    .open(self.open)
                    .on_toggle(move |open, _, cx: &mut App| {
                        this.update(cx, |list, cx| {
                            list.open = open;
                            cx.notify();
                        })
                        .ok();
                    })
                    .child(ScrollArea::new(AREA, &self.scroll, px(RAIL_LIST_MAX)).children(rows)),
            )
            .test_support();
        presence("rail-coming-presence", present, section).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_row_says_when_and_how_often() {
        let coming = Coming::of(&json!({
        "wakes": [{"wake": "sub-2", "first": "sub-1", "number": 1, "at": 0,
            "why": "The demo.\nRead notes/demo.md"}],
        "routines": [
            {"routine": "r1", "at": 0, "name": "Reviews", "schedule": "every day 07:00",
                "machine": null},
            {"routine": "r2", "at": 0, "name": "Pages", "schedule": "mondays 09:00",
                "machine": "server"},
        ], "zone": {"name": null, "offset": 3600}}));
        let rows = &coming.rows;
        assert_eq!(rows[0].key, "sub-1");
        assert_eq!(rows[0].wake.as_deref(), Some("sub-2"));
        assert_eq!(rows[0].what, "The demo");
        let at = next_said(0, 0);
        assert_eq!(rows[0].when(0), at);
        assert_eq!(rows[1].when(0), format!("every day, next on {at}"));
        assert_eq!(
            rows[2].when(0),
            format!("every Monday, next on {at}, on server")
        );
        // The hours are read on the clocks of the bot's machine.
        let zone = coming.zone.to_offset(jiff::Timestamp::UNIX_EPOCH);
        assert_eq!(zone.seconds(), 3600);
    }

    #[test]
    fn a_date_is_named_by_the_first_sentence_of_its_text() {
        for (text, first, rest) in [
            (
                "Prepare the 9:00 meeting. Read notes.md, then write one page.",
                "Prepare the 9:00 meeting",
                "Read notes.md, then write one page.",
            ),
            ("Read notes.md again", "Read notes.md again", ""),
            ("Ready? Then go.", "Ready?", "Then go."),
            (
                "the demo\nread notes/demo.md",
                "the demo",
                "read notes/demo.md",
            ),
            ("  Call Maya.  ", "Call Maya", ""),
        ] {
            assert_eq!(first_sentence(text), (first.into(), rest.into()), "{text}");
        }
    }

    #[test]
    fn what_came_late_says_which_machine_was_off() {
        let coming = Coming::of(&json!({
            "late": [{"wake": "sub-1", "at": 0, "why": "Call Maya."}], "wakes": [], "routines": []}));
        let late = &coming.rows[0];
        assert_eq!(late.wake, None, "there is nothing left to change or remove");
        assert_eq!(late.due(0), "now");
        let at = message_times::clock(0);
        assert_eq!(
            late.late_said(None).unwrap(),
            format!("Doing it now: This PC was off at {at}")
        );
        assert_eq!(
            late.late_said(Some("server")).unwrap(),
            format!("Doing it now: server was off at {at}")
        );
    }
}

//! What is coming, in the rail of a bot's page and of a session's (`docs/bots.md`, "What is
//! coming"), in two parts: the dates the agent keeps, by date, then what comes back, a bot's
//! routines, each with its rhythm. A row says what for, then when; one of the agent's dates has its
//! Remove, which asks first. The agent sets them, in the conversation; without any, the section is
//! not there.

use gpui_design_system::{
    Button, Confirm, Group, Icon, Item, Listing, Palette, Placement, ScrollArea, changing, icon,
    palette, presence, space, tipped_when_cut,
};
use gpui_kit::{
    AnyElement, App, Context, ElementId, Entity, InteractiveElement, IntoElement, ParentElement,
    Render, ScrollHandle, SharedString, Styled, TestSupportExt as _, WeakEntity, Window, div, px,
};
use serde_json::Value;

use crate::a11y::Told as _;
use crate::design::{Scale as _, step};
use crate::routines::next_said;
use crate::sentences::say;
use crate::session::{RAIL_LIST_MAX, SessionPage};
use crate::shell::now_ms;
use crate::subscriptions::SubscriptionRow;

/// The heading of the section, its name in what the window keeps, and its scroll area.
pub const HEADING: &str = "rail-coming-heading";
pub const SECTION: &str = "coming";
pub const AREA: &str = "rail-coming-area";
/// The name of the second part: the routines.
pub const COMES_BACK: &str = "coming-comes-back";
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
    /// The subscription of a wake, which its removal names, or the routine.
    pub key: String,
    pub at: u64,
    /// What for, on one line.
    pub what: String,
    /// The days a routine comes back on (`every day`), none for a date the agent keeps.
    pub days: Option<String>,
    /// The other machine the routine runs on.
    pub machine: Option<String>,
}

/// `text` on one line, none of its characters hiding from who reads it.
fn shown(text: &str) -> String {
    let words: String = text
        .chars()
        .filter(|c| c.is_whitespace() || !flottille_link::hidden(*c))
        .collect();
    words.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl ComingRow {
    /// The rows of `bot.coming`'s answer: the dates the bot keeps, then its routines.
    pub fn all_of(answer: &Value) -> Vec<ComingRow> {
        let text = |value: &Value| value.as_str().map(str::to_owned);
        let rows = |part: &str| answer[part].as_array().into_iter().flatten();
        let wakes = rows("wakes").filter_map(|wake| {
            Some(ComingRow {
                key: text(&wake["wake"])?,
                at: wake["at"].as_u64()?,
                what: shown(wake["why"].as_str().unwrap_or_default()),
                days: None,
                machine: None,
            })
        });
        let routines = rows("routines").filter_map(|routine| {
            let schedule = routine["schedule"].as_str().unwrap_or_default();
            let days = schedule.rsplit_once(' ').map_or(schedule, |(days, _)| days);
            Some(ComingRow {
                key: text(&routine["routine"])?,
                at: routine["at"].as_u64()?,
                what: shown(routine["name"].as_str().unwrap_or_default()),
                days: Some(days.to_owned()),
                machine: text(&routine["machine"]),
            })
        });
        wakes.chain(routines).collect()
    }

    /// The wakes among the subscriptions of a session's tree, the next one first.
    pub fn wakes_of(subscriptions: &[SubscriptionRow]) -> Vec<ComingRow> {
        let mut rows: Vec<ComingRow> = subscriptions
            .iter()
            .filter(|row| row.wake)
            .map(|row| ComingRow {
                key: row.id.clone(),
                at: row.expires_at,
                what: shown(&row.pull),
                days: None,
                machine: None,
            })
            .collect();
        rows.sort_by_key(|row| row.at);
        rows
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

/// The dates of a page's agent, in its rail.
pub struct ComingList {
    page: WeakEntity<SessionPage>,
    /// The bot whose page it is; a session's draws its own heading and scrolls by itself, where the
    /// sections of a bot's rail share its height (`rail_layout`).
    bot: Option<String>,
    rows: Vec<ComingRow>,
    listing: Listing<ComingRow>,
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
            rows: Vec::new(),
            listing: Listing::default(),
            now: now_ms(),
            open: true,
            scroll: ScrollHandle::new(),
            removing: None,
            asking: false,
        }
    }

    pub fn set_bot(&mut self, name: &str, cx: &mut Context<Self>) {
        if self.bot.as_deref() != Some(name) {
            self.bot = Some(name.to_owned());
            cx.notify();
        }
    }

    pub fn is_bot(&self) -> bool {
        self.bot.is_some()
    }

    pub fn rows(&self) -> &[ComingRow] {
        &self.rows
    }

    pub fn set(&mut self, rows: Vec<ComingRow>, cx: &mut Context<Self>) {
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
            .any(|row| row.when(now) != row.when(self.now))
        {
            self.now = now;
            cx.notify();
        }
    }

    /// "Remove" on a row: its confirmation opens.
    pub fn ask_removal(&mut self, key: &str, cx: &mut Context<Self>) {
        if let Some(row) = self.rows.iter().find(|row| row.key == key) {
            self.removing = Some(row.clone());
            self.asking = true;
            cx.notify();
        }
    }

    /// The confirmation of a removal, which the rail `list` is drawn in draws.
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
                        let asked = list.removing.as_ref().map(|row| row.key.clone());
                        if let Some(key) = asked.filter(|_| std::mem::take(&mut list.asking)) {
                            list.page
                                .update(cx, |page, cx| page.remove_wake(&key, cx))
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

    /// A row: what for, whole in its tooltip, then when and how often under it.
    fn row(
        &self,
        row: &ComingRow,
        p: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let part = |name: &str| part_id(&row.key, name);
        let glyph = match row.days {
            Some(_) => crate::glyphs::ROUTINES,
            None => Icon::Clock,
        };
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
        let remove = row.days.is_none().then(|| {
            let (list, key) = (cx.entity().downgrade(), row.key.clone());
            Button::icon(part("remove"), Icon::Close, say!("coming.remove")).on_click(
                move |_, _, cx| {
                    list.update(cx, |list, cx| list.ask_removal(&key, cx)).ok();
                },
            )
        });
        div()
            .id(part("row"))
            .flex()
            .items_start()
            .gap(space::SM)
            .min_w_0()
            .p(space::SM)
            .child(
                icon(glyph)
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
            .children(remove)
            .test_support()
            .into_any_element()
    }
}

impl Render for ComingList {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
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
        let returns = self.rows.iter().any(|row| row.days.is_some());
        let (mut rows, mut back) = (Vec::new(), Vec::new());
        for (row, placement) in drawn {
            let content = self.row(&row, p, window, cx);
            let item = Item::new(part_id(&row.key, "item"), placement, content).into_any_element();
            match row.days {
                None => rows.push(item),
                Some(_) => back.push(item),
            }
        }
        // The second part has its name while it holds something.
        let named = div()
            .id(COMES_BACK)
            .px(space::SM)
            .pt(space::SM)
            .text_detail()
            .text_color(p.faint)
            .reads(say!("coming.comes_back"))
            .child(say!("coming.comes_back"))
            .test_support();
        rows.push(presence("coming-comes-back-shown", returns, named).into_any_element());
        rows.extend(back);
        if self.is_bot() {
            return div()
                .id("bot-coming")
                .w_full()
                .flex()
                .flex_col()
                .children(rows)
                .test_support()
                .into_any_element();
        }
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
        let rows = ComingRow::all_of(&json!({
        "wakes": [{"wake": "sub-1", "number": 1, "at": 0,
            "why": "the demo:\nread notes/demo.md"}],
        "routines": [
            {"routine": "r1", "at": 0, "name": "Reviews", "schedule": "every day 07:00",
                "machine": null},
            {"routine": "r2", "at": 0, "name": "Pages", "schedule": "mondays 09:00",
                "machine": "server"},
        ]}));
        assert_eq!(rows[0].what, "the demo: read notes/demo.md");
        let at = next_said(0, 0);
        assert_eq!(rows[0].when(0), at);
        assert_eq!(rows[1].when(0), format!("every day, next on {at}"));
        assert_eq!(
            rows[2].when(0),
            format!("every Monday, next on {at}, on server")
        );
    }
}

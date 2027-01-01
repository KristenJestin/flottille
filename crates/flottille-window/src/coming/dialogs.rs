//! What is coming for a bot, whole, over its page: its dates, each of which opens on the rest of its
//! text, Change and Remove…, then what comes back; the form that changes a date; and the
//! confirmation of a removal. The card of a date in the talk opens the last two by itself.

use std::collections::HashSet;

use gpui_design_system::{
    Button, Field, Icon, Item, ListRow, Listing, Palette, Placement, Unfolding, changing, icon,
    palette, presence, space,
};
use gpui_kit::base::input::{Input, InputEvent, InputState, TextareaState};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, Focusable as _,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString, Styled, Subscription,
    TestSupportExt as _, WeakEntity, Window, div,
};
use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;

use super::{ComingList, ComingRow};
use crate::a11y::Told as _;
use crate::commands::{boxed, boxed_short, line_field};
use crate::design::{self, Scale as _};
use crate::message_times;
use crate::sentences::say;
use crate::session::SessionPage;
use crate::shell::now_ms;

/// The dialog of all that is coming, and the one that changes a date; its fields are
/// `<CHANGE>-why`, `-day` and `-hour`, its button `-save`.
pub const ALL: &str = "coming-all";
pub const CHANGE: &str = "coming-change";
/// The name of the second part: the routines.
pub const COMES_BACK: &str = "coming-comes-back";

/// The part `part` of the row of `key` in the dialog of all that is coming: `row`, `body`, `when`,
/// `change`, `remove`.
pub fn all_id(key: &str, part: &str) -> ElementId {
    ElementId::Name(format!("{ALL}-{key}-{part}").into())
}

/// A date being changed: its fields, filled with it as it was.
struct Form {
    was: ComingRow,
    why: Entity<TextareaState>,
    day: Entity<InputState>,
    hour: Entity<InputState>,
    _typed: [Subscription; 3],
}

/// The day and the hour of `at` on this machine's clocks, as the form writes them.
fn written(at: u64) -> (String, String) {
    let at = Timestamp::from_millisecond(at as i64).unwrap_or_default();
    let at = at.to_zoned(TimeZone::system());
    (
        at.strftime("%Y-%m-%d").to_string(),
        at.strftime("%H:%M").to_string(),
    )
}

/// The instant of `day` and `hour` as they are typed, `8:30`, `8h30` or `8.30`; else what is wrong.
fn instant(day: &str, hour: &str, now: u64) -> Result<u64, &'static str> {
    let day = day.trim().parse::<Date>();
    let day = day.map_err(|_| say!("coming.change.write_day"))?;
    let hour = crate::routines::hour_of(&hour.replace(['h', '.'], ":"));
    let (hour, minute) = hour.ok_or(say!("coming.change.write_hour"))?;
    let at = day.at(hour as i8, minute as i8, 0, 0);
    let at = at.to_zoned(TimeZone::system());
    let at = at.map_or(0, |at| at.timestamp().as_millisecond());
    match u64::try_from(at) {
        Ok(at) if at > now => Ok(at),
        _ => Err(say!("coming.change.past")),
    }
}

impl Form {
    fn day_and_hour(&self, cx: &App) -> (String, String) {
        let text = |field: &Entity<InputState>| field.read(cx).value().to_string();
        (text(&self.day), text(&self.hour))
    }

    /// Whether another day or another hour is typed.
    fn moved(&self, cx: &App) -> bool {
        self.day_and_hour(cx) != written(self.was.at)
    }

    /// The date typed, or what is wrong with it. One left as it was is not read again.
    fn at(&self, cx: &App) -> Result<u64, &'static str> {
        let (day, hour) = self.day_and_hour(cx);
        match self.moved(cx) {
            true => instant(&day, &hour, now_ms()),
            false => Ok(self.was.at),
        }
    }

    /// The text typed, when it is another one.
    fn why(&self, cx: &App) -> Option<String> {
        let why = self.why.read(cx).value().trim().to_owned();
        (why != self.was.why.trim()).then_some(why)
    }

    /// Whether there is something to save, and it can be.
    fn ready(&self, cx: &App) -> bool {
        let why = self.why(cx);
        self.at(cx).is_ok()
            && why.as_ref().is_none_or(|why| !why.is_empty())
            && (why.is_some() || self.moved(cx))
    }
}

pub struct ComingDialogs {
    page: WeakEntity<SessionPage>,
    list: Entity<ComingList>,
    /// All that is coming is shown, and the dates open in it.
    open: bool,
    unfolded: HashSet<String>,
    listing: Listing<ComingRow>,
    /// The date being changed, kept while its dialog fades out.
    form: Option<Form>,
    changing: bool,
}

impl ComingDialogs {
    pub fn new(
        page: WeakEntity<SessionPage>,
        list: Entity<ComingList>,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&list, |this, list, cx| {
            // Gone meanwhile (it came, or the bot dropped it): there is nothing left to change.
            let list = list.read(cx);
            let changed = this.form.as_ref().map(|form| form.was.key.as_str());
            this.changing &= changed
                .and_then(|key| list.find(key))
                .is_some_and(|row| row.wake.is_some());
            this.unfolded.retain(|key| list.find(key).is_some());
            cx.notify();
        })
        .detach();
        Self {
            page,
            list,
            open: false,
            unfolded: HashSet::new(),
            listing: Listing::default().at_rest(),
            form: None,
            changing: false,
        }
    }

    /// Shows all that is coming, the date `key` open when one is named.
    pub fn show(&mut self, key: Option<String>, cx: &mut Context<Self>) {
        self.open = true;
        self.unfolded = key.into_iter().collect();
        self.listing = Listing::default().at_rest();
        cx.notify();
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.open = false;
        cx.notify();
    }

    /// The form of the date `key` opens, filled with it.
    pub fn change(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let list = self.list.read(cx);
        let Some(row) = list.find(key).filter(|row| row.wake.is_some()).cloned() else {
            return;
        };
        let why = cx.new(|cx| {
            let mut field = TextareaState::new(window, cx).auto_grow(4, 12);
            gpui_design_system::follow_theme(&mut field, cx);
            field.set_value(row.why.clone(), window, cx);
            field
        });
        let (on, at) = written(row.at);
        let mut filled = |example, value: String| {
            let field = line_field(example, window, cx);
            field.update(cx, |field, cx| field.set_value(value, window, cx));
            field
        };
        let (day, hour) = (filled("2027-01-11", on), filled("8:30", at));
        let focus = why.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        let typed = [
            cx.subscribe(&why, |_, _, _: &InputEvent, cx| cx.notify()),
            cx.subscribe(&day, Self::typed),
            cx.subscribe(&hour, Self::typed),
        ];
        self.form = Some(Form {
            was: row,
            why,
            day,
            hour,
            _typed: typed,
        });
        self.changing = true;
        cx.notify();
    }

    /// A field of one line changed: Enter saves from it.
    fn typed(&mut self, _: Entity<InputState>, event: &InputEvent, cx: &mut Context<Self>) {
        match event {
            InputEvent::PressEnter { .. } => self.save(cx),
            _ => cx.notify(),
        }
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let Some(form) = self.form.as_ref().filter(|form| form.ready(cx)) else {
            return;
        };
        // As it is now: the bot may have moved it since.
        let row = self.list.read(cx).find(&form.was.key).cloned();
        let Some(wake) = row.and_then(|row| row.wake) else {
            return;
        };
        // The hour is this machine's; the daemon reads it on the clocks of the bot's.
        let zone = self.list.read(cx).zone.clone();
        let at = form.at(cx).ok().filter(|_| form.moved(cx)).map(|at| {
            let at = Timestamp::from_millisecond(at as i64).unwrap_or_default();
            flottille_core::wake::written(at.to_zoned(zone).datetime())
        });
        let why = form.why(cx);
        self.changing = false;
        let page = self.page.clone();
        cx.defer(move |cx| {
            page.update(cx, |page, cx| page.change_wake(&wake, at, why, cx))
                .ok();
        });
        cx.notify();
    }

    /// A date: its first sentence and when, and once open, the rest, Change and Remove….
    fn date(&self, row: &ComingRow, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let list = self.list.read(cx);
        let when = SharedString::from(match row.late_said(list.machine.as_deref()) {
            Some(late) => late,
            None => message_times::in_full(row.at),
        });
        let part = |name: &str| all_id(&row.key, name);
        let when_id = part("when");
        let line = div()
            .min_w_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .text_interface()
                    .text_color(p.text)
                    .child(row.what.clone()),
            )
            .child(changing(part("when-fade"), when.clone(), move |said| {
                div()
                    .id(when_id)
                    .text_detail()
                    .text_color(p.faint)
                    .reads(said.clone())
                    .child(said)
                    .test_support()
                    .into_any_element()
            }));
        let rest = SharedString::from(match row.rest.is_empty() {
            true => say!("coming.nothing_more").to_owned(),
            false => row.rest.clone(),
        });
        let (changes, removes) = (cx.entity().downgrade(), self.list.downgrade());
        let (a, b) = (row.key.clone(), row.key.clone());
        let ends = div()
            .flex()
            .gap(space::SM)
            .child(
                Button::secondary(part("change"), say!("coming.change.open")).on_click(
                    move |_, window, cx| {
                        changes
                            .update(cx, |this, cx| this.change(&a, window, cx))
                            .ok();
                    },
                ),
            )
            .child(
                Button::quiet(part("remove"), say!("coming.remove_asks")).on_click(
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
                    .id(part("rest"))
                    .text_interface()
                    .text_color(p.mute)
                    .reads(rest.clone())
                    .child(rest)
                    .test_support(),
            )
            .child(presence(part("ends"), row.wake.is_some(), ends));
        let (toggles, key) = (cx.entity().downgrade(), row.key.clone());
        Unfolding::new(part("row"), self.unfolded.contains(&row.key))
            .label(format!("{} · {when}", row.what))
            .line(line)
            .body(body)
            .on_toggle(move |open, _, cx| {
                toggles
                    .update(cx, |this, cx| {
                        match open {
                            true => this.unfolded.insert(key.clone()),
                            false => this.unfolded.remove(&key),
                        };
                        cx.notify();
                    })
                    .ok();
            })
            .into_any_element()
    }

    /// All that is coming, in its two parts.
    fn all(&mut self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let list = self.list.read(cx);
        let (rows, now) = (list.rows().to_vec(), list.now);
        let returns = rows.iter().any(|row| row.days.is_some());
        let none = rows.is_empty();
        self.listing.sync(
            rows.into_iter().map(|row| (row.key.clone(), row)),
            cx.background_executor().now(),
            cx.reduce_motion(),
        );
        let drawn: Vec<(ComingRow, Placement)> = self
            .listing
            .rows()
            .map(|row| (row.value.clone(), row.placement))
            .collect();
        let (mut dates, mut back) = (Vec::new(), Vec::new());
        for (row, placement) in drawn {
            let line = match row.days {
                None => self.date(&row, p, cx),
                Some(_) => ListRow::new(all_id(&row.key, "row"), row.what.clone())
                    .leading(
                        icon(Icon::Clock)
                            .size(design::list::PICTURE)
                            .text_color(p.faint),
                    )
                    .line(row.when(now))
                    .into_any_element(),
            };
            let item = Item::new(all_id(&row.key, "item"), placement, line)
                .gap(design::list::BETWEEN)
                .into_any_element();
            match row.days {
                None => dates.push(item),
                Some(_) => back.push(item),
            }
        }
        let quiet = |id: &'static str, said: &'static str| {
            div()
                .id(id)
                .px(space::SM)
                .pt(space::SM)
                .text_detail()
                .text_color(p.faint)
                .reads(said)
                .child(said)
                .test_support()
        };
        div()
            .flex()
            .flex_col()
            .child(crate::tree::lines(dates))
            // The second part has its name while it holds something.
            .child(presence(
                "coming-comes-back-shown",
                returns,
                quiet(COMES_BACK, say!("coming.comes_back")),
            ))
            .child(crate::tree::lines(back))
            .child(presence(
                "coming-none-shown",
                none,
                quiet("coming-none", say!("coming.none")),
            ))
            .into_any_element()
    }

    /// The fields of the date being changed, and the date they say.
    fn fields(&self, form: &Form, p: Palette, cx: &App) -> AnyElement {
        let id = |part: &str| ElementId::Name(format!("{CHANGE}-{part}").into());
        let (said, ink) = match form.at(cx) {
            Ok(at) => (SharedString::from(message_times::in_full(at)), p.mute),
            Err(why) => (why.into(), p.fail),
        };
        let line = |field: &Entity<InputState>, name: &str, label: &'static str| {
            let edited = boxed_short(id(name), Input::new(field), cx);
            Field::new(id(&format!("{name}-field")), label, edited)
        };
        div()
            .flex()
            .flex_col()
            .gap(space::LG)
            .child(Field::new(
                id("why-field"),
                say!("coming.change.what"),
                boxed(id("why"), form.why.clone(), cx),
            ))
            .child(line(&form.day, "day", say!("coming.change.day")))
            .child(line(&form.hour, "hour", say!("coming.change.hour")))
            .child(changing(id("said-fade"), said, move |said| {
                div()
                    .id(format!("{CHANGE}-said"))
                    .text_interface()
                    .text_color(ink)
                    .reads(said.clone())
                    .child(said)
                    .test_support()
                    .into_any_element()
            }))
            .into_any_element()
    }
}

impl Render for ComingDialogs {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let bot = self.list.read(cx).bot.clone().unwrap_or_default();
        let (closes, cancels) = (cx.entity().downgrade(), cx.entity().downgrade());
        let all = self.all(p, cx);
        let all = crate::dialogs::modal(ALL, say!("coming.title"), self.open, cx)
            .sentence(say!("coming.all", bot = bot))
            .crossed()
            .takes_focus()
            .on_close(move |_, cx| {
                closes.update(cx, |this, cx| this.close(cx)).ok();
            })
            .child(all);
        let change = crate::dialogs::modal(CHANGE, say!("coming.change.title"), self.changing, cx)
            .on_close(move |_, cx| {
                cancels
                    .update(cx, |this, cx| {
                        this.changing = false;
                        cx.notify();
                    })
                    .ok();
            })
            .children(self.form.as_ref().map(|form| self.fields(form, p, cx)))
            .action(
                Button::primary(format!("{CHANGE}-save"), say!("common.save"))
                    .disabled(!self.form.as_ref().is_some_and(|form| form.ready(cx)))
                    .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
            );
        // A removal is asked over all that is coming.
        let removal = ComingList::confirm(&self.list, cx);
        div().child(all).child(change).child(removal)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_day_and_an_hour_are_read_as_they_are_typed_or_said_to_be_wrong() {
        let (day, _) = written(0);
        for hour in ["8:30", "08:30", "8h30", "8.30"] {
            let at = instant("2999-01-11", hour, 0).unwrap();
            assert_eq!(written(at), ("2999-01-11".into(), "08:30".into()));
        }
        assert_eq!(
            instant("monday", "8:30", 0),
            Err("Write the day like 2027-01-11")
        );
        for hour in ["", "8", "25:00", "8:75"] {
            assert_eq!(
                instant("2999-01-11", hour, 0),
                Err("Write the time like 8:30")
            );
        }
        assert_eq!(
            instant(&day, "00:00", u64::MAX),
            Err("This time is already past")
        );
    }
}

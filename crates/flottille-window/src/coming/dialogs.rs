//! What is planned and changed for a bot, over its page: a date (its text, its day on a small month,
//! its hour), a routine (`routines/form.rs`), and "Plan something", which makes one or the other; and
//! the confirmation of a date's removal. The card of a date in the talk opens the first and the last
//! by itself, the panel of what is behind the bot all of them.

use gpui_design_system::{Button, Field, Palette, Segmented, changing, palette, presence, space};
use gpui_kit::base::input::{Input, InputEvent, InputState, TextareaState};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, Focusable as _,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString, Styled, Subscription,
    TestSupportExt as _, WeakEntity, Window, div,
};
use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan as _};

use super::{ComingList, ComingRow, Then};
use crate::a11y::Told as _;
use crate::commands::{ShellOf, boxed, boxed_short, line_field};
use crate::design::{MONTH, Scale as _};
use crate::message_times;
use crate::month::{day_of, month};
use crate::routines::{ForBot, Routine, RoutineForm};
use crate::sentences::say;
use crate::session::SessionPage;
use crate::shell::now_ms;

/// The dialog that changes a date, the one that plans something, and the one that changes a
/// routine. The fields of a date are `<dialog>-why`, `-day` (the month) and `-hour`, the button
/// `-save`.
pub const CHANGE: &str = "coming-change";
pub const PLAN: &str = "coming-plan-form";
pub const ROUTINE: &str = "coming-routine-form";

/// A date being planned, or changed: its fields, filled with it as it was.
struct Form {
    /// Its dialog, which its fields are named after.
    dialog: &'static str,
    /// The date changed; none for one planned.
    was: Option<ComingRow>,
    why: Entity<TextareaState>,
    day: Date,
    hour: Entity<InputState>,
    _typed: [Subscription; 2],
}

/// The hour of `at` on this machine's clocks, as the form writes it.
fn hour_written(at: u64) -> String {
    let at = Timestamp::from_millisecond(at as i64).unwrap_or_default();
    at.to_zoned(TimeZone::system())
        .strftime("%H:%M")
        .to_string()
}

/// The instant of `day` at the hour typed, `8:30`, `8h30` or `8.30`; else what is wrong.
fn instant(day: Date, hour: &str, now: u64) -> Result<u64, &'static str> {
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
    /// Whether another day or another hour than those it was at is chosen.
    fn moved(&self, cx: &App) -> bool {
        self.was.as_ref().is_none_or(|was| {
            self.day != day_of(was.at) || self.hour.read(cx).value() != hour_written(was.at)
        })
    }

    /// The date chosen, or what is wrong with it. One left as it was is not read again.
    fn at(&self, cx: &App) -> Result<u64, &'static str> {
        match &self.was {
            Some(was) if !self.moved(cx) => Ok(was.at),
            _ => instant(self.day, &self.hour.read(cx).value(), now_ms()),
        }
    }

    /// The text typed, when it is another one.
    fn why(&self, cx: &App) -> Option<String> {
        let why = self.why.read(cx).value().trim().to_owned();
        let was = self.was.as_ref().map_or("", |was| was.why.trim());
        (why != was).then_some(why)
    }

    /// Whether there is something to keep, and it can be.
    fn ready(&self, cx: &App) -> bool {
        let why = self.why(cx);
        let said = match &self.was {
            None => why.as_ref().is_some_and(|why| !why.is_empty()),
            Some(_) => why.as_ref().is_none_or(|why| !why.is_empty()),
        };
        said && self.at(cx).is_ok() && (why.is_some() || self.moved(cx))
    }

    /// Its date as the daemon reads it, on the clocks `zone` of the bot's machine.
    fn written(&self, zone: TimeZone, cx: &App) -> Option<String> {
        let at = Timestamp::from_millisecond(self.at(cx).ok()? as i64).unwrap_or_default();
        let at = at.to_zoned(zone).datetime();
        Some(flottille_core::wake::written(at))
    }
}

/// What "Plan something" makes, in the order of its choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    Once,
    Regularly,
    OnEvent,
}

const WAYS: [Way; 3] = [Way::Once, Way::Regularly, Way::OnEvent];

/// "Plan something", open or fading out: what is typed under one way is kept while another is
/// looked at.
struct Plan {
    way: Way,
    once: Form,
    routine: Entity<RoutineForm>,
    _routine: Subscription,
}

pub struct ComingDialogs {
    page: WeakEntity<SessionPage>,
    list: Entity<ComingList>,
    /// The date being changed, kept while its dialog fades out.
    form: Option<Form>,
    changing: bool,
    plan: Option<Plan>,
    planning: bool,
    /// The routine being changed, kept likewise.
    routine: Option<(Entity<RoutineForm>, Subscription)>,
    /// What is waited for before a routine's form opens: the page left, it does not.
    awaited: Option<String>,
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
            let changed = this.form.as_ref().and_then(|form| form.was.as_ref());
            this.changing &= changed
                .and_then(|was| list.find(&was.key))
                .is_some_and(|row| row.wake.is_some());
            cx.notify();
        })
        .detach();
        Self {
            page,
            list,
            form: None,
            changing: false,
            plan: None,
            planning: false,
            routine: None,
            awaited: None,
        }
    }

    /// Whether one of its dialogs is open.
    pub fn is_open(&self, cx: &App) -> bool {
        self.changing || self.planning || self.changes_routine(cx)
    }

    fn changes_routine(&self, cx: &App) -> bool {
        (self.routine.as_ref()).is_some_and(|(form, _)| form.read(cx).is_open())
    }

    /// The fields of a date in `dialog`: of `was`, or of one to plan, tomorrow at 9.
    fn date(
        dialog: &'static str,
        was: Option<ComingRow>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Form {
        let text = was.as_ref().map(|was| was.why.clone()).unwrap_or_default();
        let (day, at) = match &was {
            Some(was) => (day_of(was.at), hour_written(was.at)),
            None => (day_of(now_ms()).saturating_add(1.day()), "09:00".to_owned()),
        };
        let why = cx.new(|cx| {
            let mut field = TextareaState::new(window, cx)
                .auto_grow(3, 12)
                .placeholder(say!("coming.change.example"));
            gpui_design_system::follow_theme(&mut field, cx);
            field.set_value(text, window, cx);
            field
        });
        let hour = line_field("8:30", window, cx);
        hour.update(cx, |field, cx| field.set_value(at, window, cx));
        let typed = [
            cx.subscribe(&why, |_, _, _: &InputEvent, cx| cx.notify()),
            cx.subscribe(&hour, Self::typed),
        ];
        Form {
            dialog,
            was,
            why,
            day,
            hour,
            _typed: typed,
        }
    }

    /// The form of the date `key` opens, filled with it.
    pub fn change(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let list = self.list.read(cx);
        let Some(row) = list.find(key).filter(|row| row.wake.is_some()).cloned() else {
            return;
        };
        let form = Self::date(CHANGE, Some(row), window, cx);
        window.focus(&form.why.read(cx).focus_handle(cx), cx);
        self.form = Some(form);
        self.changing = true;
        cx.notify();
    }

    /// "Plan something" for the bot `bot`: once at first, with nothing typed.
    pub fn plan(
        &mut self,
        shell: ShellOf,
        bot: ForBot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let once = Self::date(PLAN, None, window, cx);
        window.focus(&once.why.read(cx).focus_handle(cx), cx);
        let routine = cx.new(|cx| {
            let mut form = RoutineForm::for_bot(shell, bot);
            form.open_new(window, cx);
            form
        });
        let follows = cx.observe(&routine, |this, routine, cx| {
            // Kept: the routine is in the list.
            this.planning &= routine.read(cx).is_open();
            cx.notify();
        });
        self.plan = Some(Plan {
            way: Way::Once,
            once,
            routine,
            _routine: follows,
        });
        self.planning = true;
        cx.notify();
    }

    /// The form of a routine is asked: it opens once the routine is read.
    pub(super) fn await_routine(&mut self, id: &str) {
        self.awaited = Some(id.to_owned());
    }

    /// The routine `routine` was read for the form that changes it.
    pub(crate) fn change_routine(
        &mut self,
        routine: &Routine,
        shell: ShellOf,
        bot: ForBot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.awaited.take().as_deref() != Some(routine.id.as_str()) {
            return;
        }
        let form = cx.new(|cx| {
            let mut form = RoutineForm::for_bot(shell, bot);
            form.open_edit(routine, window, cx);
            form
        });
        let follows = cx.observe(&form, |_, _, cx| cx.notify());
        window.focus(&form.read(cx).first(cx), cx);
        self.routine = Some((form, follows));
        cx.notify();
    }

    /// The daemon answered the save of a routine.
    pub(crate) fn answered(&mut self, then: &Then, done: bool, cx: &mut Context<Self>) {
        let Then::Saved { asked, .. } = then else {
            return;
        };
        let changed = self.routine.as_ref().map(|(form, _)| form.clone());
        let planned = self.plan.as_ref().map(|plan| plan.routine.clone());
        for form in changed.into_iter().chain(planned) {
            form.update(cx, |form, cx| form.answered(asked, done, cx));
        }
    }

    /// What was typed in "Plan something" and the routine's form, for a test.
    pub fn routine_form(&self) -> Option<Entity<RoutineForm>> {
        match (&self.plan, &self.routine) {
            (Some(plan), _) if self.planning => Some(plan.routine.clone()),
            (_, Some((form, _))) => Some(form.clone()),
            _ => None,
        }
    }

    /// A field of one line changed: Enter saves from it.
    fn typed(&mut self, _: Entity<InputState>, event: &InputEvent, cx: &mut Context<Self>) {
        match event {
            InputEvent::PressEnter { .. } if self.planning => self.add(cx),
            InputEvent::PressEnter { .. } => self.save(cx),
            _ => cx.notify(),
        }
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let Some(form) = self.form.as_ref().filter(|form| form.ready(cx)) else {
            return;
        };
        // As it is now: the bot may have moved it since.
        let row = form
            .was
            .as_ref()
            .and_then(|was| self.list.read(cx).find(&was.key));
        let Some(wake) = row.and_then(|row| row.wake.clone()) else {
            return;
        };
        // The hour is this machine's; the daemon reads it on the clocks of the bot's.
        let zone = self.list.read(cx).zone.clone();
        let at = form.moved(cx).then(|| form.written(zone, cx)).flatten();
        let why = form.why(cx);
        self.changing = false;
        let page = self.page.clone();
        cx.defer(move |cx| {
            page.update(cx, |page, cx| page.change_wake(&wake, at, why, cx))
                .ok();
        });
        cx.notify();
    }

    /// Adds what was planned.
    fn add(&mut self, cx: &mut Context<Self>) {
        let Some(plan) = &self.plan else {
            return;
        };
        if plan.way != Way::Once {
            plan.routine.update(cx, |form, cx| form.save(cx));
            return;
        }
        let zone = self.list.read(cx).zone.clone();
        let asked = (plan.once.ready(cx))
            .then(|| Some((plan.once.written(zone, cx)?, plan.once.why(cx)?)))
            .flatten();
        let Some((at, why)) = asked else {
            return;
        };
        self.planning = false;
        let page = self.page.clone();
        cx.defer(move |cx| {
            page.update(cx, |page, cx| page.add_wake(at, why, cx)).ok();
        });
        cx.notify();
    }

    fn choose_way(&mut self, at: usize, cx: &mut Context<Self>) {
        let Some(plan) = &mut self.plan else {
            return;
        };
        plan.way = WAYS[at];
        let event = plan.way == Way::OnEvent;
        if plan.way != Way::Once {
            plan.routine
                .update(cx, |form, cx| form.starts_on_event(event, cx));
        }
        cx.notify();
    }

    /// The fields of a date, and the date they say.
    fn fields(&self, form: &Form, p: Palette, cx: &Context<Self>) -> AnyElement {
        let dialog = form.dialog;
        let id = |part: &str| ElementId::Name(format!("{dialog}-{part}").into());
        let (said, ink) = match form.at(cx) {
            Ok(at) => (SharedString::from(message_times::in_full(at)), p.mute),
            Err(why) => (why.into(), p.fail),
        };
        let today = day_of(now_ms());
        let this = cx.entity().downgrade();
        // A wake is a year ahead at most, to the minute: any hour of the day before can be written.
        let last = today.saturating_add(1.year()).saturating_sub(1.day());
        let last = last.max(form.day);
        let days = month(
            id("day"),
            say!("coming.change.day"),
            Some(form.day),
            today,
            (today, last),
            move |day, _, cx| {
                this.update(cx, |this, cx| {
                    let plan = this.plan.as_mut().map(|plan| &mut plan.once);
                    let form = [plan, this.form.as_mut()];
                    for form in form.into_iter().flatten() {
                        if form.dialog == dialog {
                            form.day = day;
                        }
                    }
                    cx.notify();
                })
                .ok();
            },
        );
        div()
            .flex()
            .flex_col()
            .gap(space::LG)
            .child(Field::new(
                id("why-field"),
                say!("coming.change.what"),
                boxed(id("why"), form.why.clone(), cx),
            ))
            .child(Field::new(
                id("day-field"),
                say!("coming.change.day"),
                div().max_w_full().w(MONTH).child(days),
            ))
            .child(Field::new(
                id("hour-field"),
                say!("coming.change.hour"),
                boxed_short(id("hour"), Input::new(&form.hour), cx),
            ))
            .child(changing(id("said-fade"), said, move |said| {
                div()
                    .id(format!("{dialog}-said"))
                    .text_interface()
                    .text_color(ink)
                    .reads(said.clone())
                    .child(said)
                    .test_support()
                    .into_any_element()
            }))
            .into_any_element()
    }

    fn change_dialog(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let closes = cx.entity().downgrade();
        crate::dialogs::modal(CHANGE, say!("coming.change.title"), self.changing, cx)
            .on_close(move |_, cx| {
                closes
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
            )
    }

    /// "Plan something": what it makes is chosen first, over the fields of that way.
    fn plan_dialog(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (closes, chooses) = (cx.entity().downgrade(), cx.entity().downgrade());
        let way = self.plan.as_ref().map_or(Way::Once, |plan| plan.way);
        let ready = self.plan.as_ref().is_some_and(|plan| match plan.way {
            Way::Once => plan.once.ready(cx),
            Way::Regularly | Way::OnEvent => plan.routine.read(cx).ready(cx),
        });
        let ways = [
            ("once", say!("coming.plan.once")),
            ("regularly", say!("coming.plan.regularly")),
            ("event", say!("coming.plan.on_event")),
        ];
        let at = WAYS.iter().position(|one| *one == way).unwrap_or_default();
        let body = self.plan.as_ref().map(|plan| {
            let choice = Segmented::new("coming-plan-way", say!("coming.plan.way"), ways, at)
                .on_choose(move |at, _, cx| {
                    chooses.update(cx, |this, cx| this.choose_way(at, cx)).ok();
                });
            div()
                .flex()
                .flex_col()
                .child(div().flex().child(choice))
                .child(
                    presence(
                        "coming-plan-once",
                        way == Way::Once,
                        self.fields(&plan.once, p, cx),
                    )
                    .space(space::XL),
                )
                .child(
                    presence(
                        "coming-plan-routine",
                        way != Way::Once,
                        plan.routine.clone(),
                    )
                    .space(space::MD),
                )
        });
        crate::dialogs::modal(PLAN, say!("coming.plan.title"), self.planning, cx)
            .on_close(move |_, cx| {
                closes
                    .update(cx, |this, cx| {
                        this.planning = false;
                        cx.notify();
                    })
                    .ok();
            })
            .children(body)
            .action(
                Button::primary(format!("{PLAN}-save"), say!("coming.plan.add"))
                    .disabled(!ready)
                    .on_click(cx.listener(|this, _, _, cx| this.add(cx))),
            )
    }

    fn routine_dialog(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let closes = cx.entity().downgrade();
        let form = self.routine.as_ref().map(|(form, _)| form.clone());
        let ready = (form.as_ref()).is_some_and(|form| form.read(cx).ready(cx));
        let open = self.changes_routine(cx);
        let saves = form.clone();
        crate::dialogs::modal(ROUTINE, say!("coming.routine.change"), open, cx)
            .on_close(move |_, cx| {
                closes
                    .update(cx, |this, cx| {
                        if let Some((form, _)) = &this.routine {
                            form.update(cx, |form, cx| form.close(cx));
                        }
                    })
                    .ok();
            })
            .children(form)
            .action(
                Button::primary(format!("{ROUTINE}-save"), say!("common.save"))
                    .disabled(!ready)
                    .on_click(move |_, _, cx| {
                        if let Some(form) = &saves {
                            form.update(cx, |form, cx| form.save(cx));
                        }
                    }),
            )
    }
}

impl Render for ComingDialogs {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let change = self.change_dialog(p, cx);
        let plan = self.plan_dialog(p, cx);
        let routine = self.routine_dialog(cx);
        let removal = ComingList::confirm(&self.list, cx);
        div()
            .child(change)
            .child(plan)
            .child(routine)
            .child(removal)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_hour_is_read_as_it_is_typed_or_said_to_be_wrong() {
        let day = jiff::civil::date(2999, 1, 11);
        for hour in ["8:30", "08:30", "8h30", "8.30"] {
            let at = instant(day, hour, 0).unwrap();
            assert_eq!((day_of(at), hour_written(at).as_str()), (day, "08:30"));
        }
        for hour in ["", "8", "25:00", "8:75"] {
            assert_eq!(instant(day, hour, 0), Err("Write the time like 8:30"));
        }
        assert_eq!(
            instant(day_of(0), "00:00", u64::MAX),
            Err("This time is already past")
        );
    }
}

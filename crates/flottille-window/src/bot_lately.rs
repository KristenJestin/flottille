//! What a bot did lately, in the rail of its page (`docs/bots.md`, "Its rail"): the tasks done in the
//! last days, the latest first, a line each with when. Nothing to press: a task's card, in
//! the conversation, is its history.

use gpui_design_system::{Item, ListRow, Listing, changing, icon, palette};
use gpui_kit::{
    AnyElement, Context, ElementId, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    SharedString, Styled, TestSupportExt as _, Window, div,
};

use crate::a11y::Told as _;
use crate::bot_tasks::TaskList;
use crate::design::{self, Scale as _};

/// The heading of the section, its name in what the window keeps, and its scroll area.
pub const HEADING: &str = "rail-lately-heading";
pub const SECTION: &str = "lately";
pub const AREA: &str = "rail-lately-area";

/// The line of the task `task`, and when it was done, `<id>-when`.
pub fn line_id(task: u64) -> ElementId {
    ElementId::Name(format!("bot-lately-{task}").into())
}

/// A task done: its number, its short title and when.
type Done = (u64, SharedString, SharedString);

pub struct LatelyList {
    tasks: Entity<TaskList>,
    listing: Listing<Done>,
}

impl LatelyList {
    pub fn new(tasks: Entity<TaskList>, cx: &mut Context<Self>) -> Self {
        cx.observe(&tasks, |_, _, cx| cx.notify()).detach();
        Self {
            tasks,
            listing: Listing::default(),
        }
    }
}

impl Render for LatelyList {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let tasks = self.tasks.read(cx);
        let done: Vec<(String, Done)> = tasks
            .lately()
            .into_iter()
            .map(|task| {
                let title = task.short_title().to_owned().into();
                let when = tasks.done_said(task).into();
                (task.id.to_string(), (task.id, title, when))
            })
            .collect();
        let now = cx.background_executor().now();
        self.listing.sync(done, now, cx.reduce_motion());
        let lines: Vec<AnyElement> = self
            .listing
            .rows()
            .map(|row| {
                let (id, title, when) = row.value.clone();
                let part = |part: &str| ElementId::Name(format!("bot-lately-{id}-{part}").into());
                let when_id = part("when");
                let when = changing(part("when-fade"), when, move |said| {
                    div()
                        .id(when_id)
                        .text_small()
                        .text_color(p.faint)
                        .reads(said.clone())
                        .child(said)
                        .test_support()
                        .into_any_element()
                });
                let check = icon(gpui_design_system::Icon::Check)
                    .size(design::list::PICTURE)
                    .text_color(p.ok);
                let line = ListRow::new(line_id(id), title)
                    .leading(check)
                    .trailing(when);
                Item::new(part("item"), row.placement, line)
                    .gap(design::list::BETWEEN)
                    .into_any_element()
            })
            .collect();
        div()
            .id("rail-lately")
            .w_full()
            .child(crate::tree::lines(lines))
            .test_support()
    }
}

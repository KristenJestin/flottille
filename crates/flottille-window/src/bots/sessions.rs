//! The sessions a bot launched, a section of its page's rail: they are no line of the list at the
//! left, where the bot answers for them. The rows are the list's own (`tree.rs`), each drawn here
//! alone; those that ended are folded under them, to be taken up again.

use gpui_design_system::{Item, Listing, presence};
use gpui_kit::{
    App, AppContext as _, Context, ElementId, Entity, InteractiveElement, IntoElement,
    ParentElement, Render, Styled, TestSupportExt as _, WeakEntity, Window, div,
};

use crate::design;
use crate::shell::Shell;
use crate::sight::in_sight;
use crate::tree::{EndedNode, SessionRow, lines};

/// The section in what the window keeps, its heading, and the block that scrolls.
pub const SECTION: &str = "sessions";
pub const HEADING: &str = "rail-sessions-heading";
pub const AREA: &str = "rail-sessions-area";

/// The element id of the list.
pub fn list_id() -> ElementId {
    "rail-sessions".into()
}

pub struct BotSessions {
    rows: Vec<Entity<SessionRow>>,
    list: Listing<Entity<SessionRow>>,
    ended: Entity<EndedNode>,
}

impl BotSessions {
    pub(crate) fn new(shell: WeakEntity<Shell>, bot: &str, cx: &mut Context<Self>) -> Self {
        Self {
            rows: Vec::new(),
            list: Listing::default(),
            ended: cx.new(|cx| EndedNode::of_bot(shell, bot, cx)),
        }
    }

    /// The rows of those that live, the one that moved last first.
    pub fn rows(&self) -> &[Entity<SessionRow>] {
        &self.rows
    }

    /// The group of those that ended.
    pub fn ended(&self) -> &Entity<EndedNode> {
        &self.ended
    }

    /// Whether it has nothing to list.
    pub fn is_empty(&self, cx: &App) -> bool {
        self.rows.is_empty() && self.ended.read(cx).sessions(cx).is_empty()
    }

    /// Whether it holds these already.
    pub(crate) fn holds(
        &self,
        rows: &[Entity<SessionRow>],
        ended: &[Entity<SessionRow>],
        cx: &App,
    ) -> bool {
        self.rows == rows && self.ended.read(cx).holds(ended, cx)
    }

    pub(crate) fn set(
        &mut self,
        rows: Vec<Entity<SessionRow>>,
        ended: Vec<Entity<SessionRow>>,
        cx: &mut Context<Self>,
    ) {
        self.rows = rows;
        self.ended.update(cx, |group, cx| group.set(ended, cx));
        cx.notify();
    }
}

impl Render for BotSessions {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = cx.background_executor().now();
        let keyed = self
            .rows
            .iter()
            .map(|row| (row.entity_id().as_u64().to_string(), row.clone()));
        self.list.sync(keyed, now, cx.reduce_motion());
        let rows = self.list.rows().map(|row| {
            let seen = in_sight(
                ElementId::Name(format!("bot-session-sight-{}", row.key).into()),
                row.value.clone(),
            );
            let id = ElementId::Name(format!("bot-session-{}", row.key).into());
            Item::new(id, row.placement, seen)
                .gap(design::list::BETWEEN)
                .into_any_element()
        });
        let rows = rows.collect();
        let over = !self.ended.read(cx).sessions(cx).is_empty();
        div()
            .id(list_id())
            .w_full()
            .child(lines(rows))
            .child(presence(
                "rail-sessions-ended",
                over,
                div().child(self.ended.clone()),
            ))
            .test_support()
    }
}

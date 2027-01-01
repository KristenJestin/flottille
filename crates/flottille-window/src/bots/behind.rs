//! What is behind a bot (#2690), in the panel over its page: its sessions (`all_sessions.rs`) and
//! what is coming for it (`coming/up.rs`), a tab each. The tab left is kept while the panel is of
//! that bot: a session opened from it leads back to it.

use gpui_design_system::{FollowFocus, Segmented, Skeleton, changed, space};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    Render, ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled,
    TestSupportExt as _, WeakEntity, Window, div,
};

use super::all_sessions::{AllSessions, CLOSE};
use crate::coming::{Asked, ComingUp};
use crate::design::{self, step};
use crate::sentences::say;
use crate::session::SessionPage;
use crate::shell::Shell;

/// Its tabs: `<TABS>-sessions` and `<TABS>-coming`.
pub const TABS: &str = "bot-behind";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Part {
    #[default]
    Sessions,
    Coming,
}

const PARTS: [Part; 2] = [Part::Sessions, Part::Coming];

pub struct Behind {
    shell: WeakEntity<Shell>,
    bot: String,
    name: SharedString,
    machine: Option<String>,
    part: Part,
    sessions: Entity<AllSessions>,
    /// What is coming, as the page under the panel reads it: none until that page is made.
    coming: Option<Entity<ComingUp>>,
    /// The line of it to open once it is there.
    sought: Option<String>,
    scroll: ScrollHandle,
}

impl Behind {
    pub(crate) fn new(
        shell: WeakEntity<Shell>,
        bot: &crate::model::Bot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let sessions = cx.new(|cx| AllSessions::new(shell.clone(), bot, window, cx));
        Self {
            shell,
            bot: bot.id.clone(),
            name: bot.name.clone().into(),
            machine: bot.machine.clone(),
            part: Part::default(),
            sessions,
            coming: None,
            sought: None,
            scroll: ScrollHandle::new(),
        }
    }

    /// The bot it is of.
    pub fn bot(&self) -> &str {
        &self.bot
    }

    pub(crate) fn machine(&self) -> Option<&str> {
        self.machine.as_deref()
    }

    pub fn sessions(&self) -> &Entity<AllSessions> {
        &self.sessions
    }

    pub fn coming(&self) -> Option<&Entity<ComingUp>> {
        self.coming.as_ref()
    }

    pub fn part(&self) -> Part {
        self.part
    }

    /// Shows `part`, the line `key` of it open when one is named.
    pub(crate) fn show(&mut self, part: Part, key: Option<String>, cx: &mut Context<Self>) {
        self.part = part;
        self.sought = key;
        self.seek(cx);
        cx.notify();
    }

    fn seek(&mut self, cx: &mut Context<Self>) {
        if let Some(coming) = self.coming.clone()
            && let Some(key) = self.sought.take()
        {
            let scroll = self.scroll.clone();
            coming.update(cx, |coming, cx| coming.seek(key, &scroll, cx));
        }
    }

    /// The page of the bot, under the panel: what is coming is read by it.
    pub(crate) fn set_page(&mut self, page: &Entity<SessionPage>, cx: &mut Context<Self>) {
        let list = page.read(cx).coming().clone();
        let known = self.coming.as_ref();
        if known.is_some_and(|coming| coming.read(cx).of(&list)) {
            return;
        }
        let Some(dialogs) = page.read(cx).coming_dialogs().cloned() else {
            return;
        };
        let asked = Asked {
            shell: self.shell.clone(),
            bot: self.bot.clone(),
        };
        let name = self.name.clone();
        self.coming = Some(cx.new(|cx| ComingUp::new(asked, name, list, dialogs, cx)));
        self.seek(cx);
        cx.notify();
    }

    fn header(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (shell, this) = (self.shell.clone(), cx.entity().downgrade());
        let tabs = [
            ("sessions", say!("behind.sessions")),
            ("coming", say!("behind.coming")),
        ];
        let at = PARTS.iter().position(|part| *part == self.part);
        let label = say!("behind.label", bot = self.name);
        div()
            .id("bot-sessions-header")
            .flex_none()
            .h(design::HEADER)
            .pl(space::XL)
            .pr(step::WIDE)
            .flex()
            .items_center()
            .gap(space::MD)
            .child(crate::session::before_title(self.name.clone(), cx))
            .child(
                Segmented::new(TABS, label, tabs, at.unwrap_or_default()).on_choose(
                    move |at, _, cx| {
                        this.update(cx, |this, cx| this.show(PARTS[at], None, cx))
                            .ok();
                    },
                ),
            )
            .child(div().flex_1())
            .child(
                gpui_design_system::Button::icon(
                    CLOSE,
                    gpui_design_system::Icon::Close,
                    say!("bot_sessions.close"),
                )
                .on_click(move |_, window, cx| {
                    shell
                        .update(cx, |shell, cx| shell.close_panel(window, cx))
                        .ok();
                }),
            )
    }

    /// A tab that scrolls by itself.
    fn scrolled(&self, content: AnyElement) -> AnyElement {
        let column = div()
            .id("bot-behind-scroll")
            .track_scroll(&self.scroll)
            .size_full()
            .overflow_y_scroll()
            .px(space::XL)
            .pt(space::MD)
            .pb(space::XL)
            .child(content)
            .test_support();
        FollowFocus::new("bot-behind-focus", &self.scroll, column).into_any_element()
    }

    fn shown(&self) -> AnyElement {
        match self.part {
            Part::Sessions => self.sessions.clone().into_any_element(),
            Part::Coming => self.scrolled(match &self.coming {
                Some(coming) => coming.clone().into_any_element(),
                None => Skeleton::new("bot-behind-skeleton")
                    .h(design::PANEL_LINE + design::PANEL_LINE)
                    .into_any_element(),
            }),
        }
    }
}

impl Render for Behind {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The tab chosen fades in.
        let said = SharedString::from(match self.part {
            Part::Sessions => say!("behind.sessions"),
            Part::Coming => say!("behind.coming"),
        });
        let fade = changed(&"bot-behind-part".into(), &said, window, cx);
        div()
            .id("bot-behind-panel")
            .size_full()
            .flex()
            .flex_col()
            .child(self.header(cx))
            .child(div().flex_1().min_h_0().opacity(fade).child(self.shown()))
            .test_support()
    }
}

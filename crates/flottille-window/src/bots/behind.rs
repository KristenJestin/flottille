//! What is behind a bot (#2690), in the panel over its page: its sessions (`all_sessions.rs`), what is
//! coming for it (`coming/up.rs`), what it knows (its notebook, read, and its memory,
//! `memory/tab.rs`) and what was done in its scope between two days (`done.rs`), a tab each. The tab left is kept while the panel is of
//! that bot: a session opened from it leads back to it.

use gpui_design_system::{
    FollowFocus, Section, Segmented, Skeleton, changed, palette, presence_of, space,
};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    Render, ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled,
    TestSupportExt as _, WeakEntity, Window, div,
};

use super::all_sessions::{AllSessions, CLOSE};
use crate::a11y::Told as _;
use crate::coming::{Asked, ComingUp};
use crate::commands::ShellOf;
use crate::design::{self, Scale as _, radius, step};
use crate::done::{DoneTab, Of};
use crate::memory::MemoryTab;
use crate::sentences::say;
use crate::session::SessionPage;
use crate::shell::Shell;

/// Its tabs: `<TABS>-sessions`, `-coming`, `-knows` and `-done`.
pub const TABS: &str = "bot-behind";
/// The notebook of the bot, over its memory.
pub const NOTEBOOK: &str = "bot-notebook-text";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Part {
    #[default]
    Sessions,
    Coming,
    Knows,
    Done,
}

const PARTS: [Part; 4] = [Part::Sessions, Part::Coming, Part::Knows, Part::Done];

impl Part {
    fn key(self) -> &'static str {
        match self {
            Part::Sessions => "sessions",
            Part::Coming => "coming",
            Part::Knows => "knows",
            Part::Done => "done",
        }
    }

    pub(super) fn said(self) -> &'static str {
        match self {
            Part::Sessions => say!("behind.sessions"),
            Part::Coming => say!("behind.coming"),
            Part::Knows => say!("behind.knows"),
            Part::Done => say!("behind.done"),
        }
    }
}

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
    /// What the bot is in the middle of, in its own words, once read.
    notebook: Option<SharedString>,
    memory: Entity<MemoryTab>,
    done: Entity<DoneTab>,
    /// The scroll of each tab: one left and come back to is where it was.
    scrolls: [ScrollHandle; 4],
}

impl Behind {
    pub(crate) fn new(
        shell: WeakEntity<Shell>,
        bot: &crate::model::Bot,
        front: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let sessions = cx.new(|cx| AllSessions::new(shell.clone(), bot, window, cx));
        // Asked through the machine in front, signed for another.
        let machine = bot
            .machine
            .clone()
            .filter(|own| Some(own) != front.as_ref());
        let asks = ShellOf::on(shell.clone(), front);
        let memory = {
            let (asks, id, machine) = (asks.clone(), bot.id.clone(), machine.clone());
            cx.new(|cx| MemoryTab::for_bot(asks, id, machine, cx))
        };
        let of = Of::Bot {
            id: bot.id.clone(),
            machine,
        };
        let done = cx.new(|cx| DoneTab::new(asks, of, cx));
        Self {
            shell,
            bot: bot.id.clone(),
            name: bot.name.clone().into(),
            machine: bot.machine.clone(),
            part: Part::default(),
            sessions,
            coming: None,
            sought: None,
            notebook: None,
            memory,
            done,
            scrolls: Default::default(),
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

    pub fn memory(&self) -> &Entity<MemoryTab> {
        &self.memory
    }

    pub fn done(&self) -> &Entity<DoneTab> {
        &self.done
    }

    /// The bot's notebook was read.
    pub(crate) fn set_notebook(&mut self, text: &str, cx: &mut Context<Self>) {
        let text = Some(SharedString::from(text.trim().to_owned()));
        if self.notebook != text {
            self.notebook = text;
            cx.notify();
        }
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
            let scroll = self.scrolls[Part::Coming as usize].clone();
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
        let tabs = PARTS.map(|part| (part.key(), part.said()));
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
            .child(div().flex_1().min_w_0().flex().child(
                // In a narrow panel it scrolls sideways, the chosen one in sight.
                Segmented::optional(TABS, label, tabs, at).on_choose(move |at, window, cx| {
                    let shown = this.update(cx, |this, cx| {
                        this.show(PARTS[at], None, cx);
                        this.shell.clone()
                    });
                    // Its notebook is read as it is shown.
                    if let Ok(shell) = shown {
                        window.defer(cx, move |_, cx| {
                            shell.update(cx, |shell, cx| shell.read_behind(cx)).ok();
                        });
                    }
                }),
            ))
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
        let scroll = &self.scrolls[self.part as usize];
        let id = |what: &str| {
            let key = self.part.key();
            gpui_kit::ElementId::Name(format!("bot-behind-{key}-{what}").into())
        };
        let column = div()
            .id(id("scroll"))
            .track_scroll(scroll)
            .size_full()
            .overflow_y_scroll()
            .px(space::XL)
            .pt(space::MD)
            .pb(space::XL)
            .child(content)
            .test_support();
        FollowFocus::new(id("focus"), scroll, column).into_any_element()
    }

    /// What it knows: its own notes, read only, then its memory, which the user changes.
    fn knows(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let notes = self.notebook.clone().filter(|text| !text.is_empty());
        let whose = SharedString::from(say!("behind.notes", bot = self.name));
        let notes = presence_of("bot-notebook-shown", notes, move |text| {
            let card = div()
                .flex()
                .flex_col()
                .gap(space::SM)
                .px(space::LG)
                .py(step::WIDE)
                .rounded(radius::CARD)
                .bg(design::on_raised(p).card)
                .child(
                    div()
                        .id(NOTEBOOK)
                        .text_interface()
                        .text_color(p.text)
                        .whitespace_normal()
                        .reads(text.clone())
                        .child(text)
                        .test_support(),
                )
                .child(
                    div()
                        .id("bot-notebook-whose")
                        .text_small()
                        .text_color(p.faint)
                        .reads(whose.clone())
                        .child(whose)
                        .test_support(),
                );
            div()
                .pb(space::XL)
                .child(Section::new("bot-notebook", say!("behind.now")).child(card))
                .into_any_element()
        });
        div()
            .id("bot-knows")
            .child(notes)
            .child(self.memory.clone())
            .test_support()
            .into_any_element()
    }

    fn shown(&self, cx: &mut Context<Self>) -> AnyElement {
        match self.part {
            Part::Sessions => self.sessions.clone().into_any_element(),
            Part::Coming => self.scrolled(match &self.coming {
                Some(coming) => coming.clone().into_any_element(),
                None => Skeleton::new("bot-behind-skeleton")
                    .h(design::PANEL_LINE + design::PANEL_LINE)
                    .into_any_element(),
            }),
            Part::Knows => {
                let knows = self.knows(cx);
                self.scrolled(knows)
            }
            Part::Done => self.scrolled(self.done.clone().into_any_element()),
        }
    }
}

impl Render for Behind {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The tab chosen fades in.
        let said = SharedString::from(self.part.said());
        let fade = changed(&"bot-behind-part".into(), &said, window, cx);
        div()
            .id("bot-behind-panel")
            .size_full()
            .flex()
            .flex_col()
            .child(self.header(cx))
            .child(div().flex_1().min_h_0().opacity(fade).child(self.shown(cx)))
            .test_support()
    }
}

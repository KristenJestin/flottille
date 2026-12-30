//! What a bot keeps, each in its dialog: its notebook and its memory.

use gpui_design_system::{palette, space};
use gpui_kit::{
    Context, Entity, InteractiveElement, IntoElement, ParentElement, Render, SharedString,
    StatefulInteractiveElement as _, Styled, TestSupportExt as _, Window, div,
};

use crate::a11y::Told as _;
use crate::design::{Scale as _, radius};

/// A bot's notebook, read only, from its page's "⋯" (`docs/bots.md`, "Its notebook"): the text
/// the bot keeps for itself, as its machine gave it, scrolled in the kit's modal. The user reads it
/// and never has to; nothing here writes it.
pub struct BotNotebook {
    /// The bot's name and its text, while it is open; what it showed last stays while it fades out.
    shown: Option<(String, String)>,
    open: bool,
}

impl BotNotebook {
    pub fn new() -> Self {
        Self {
            shown: None,
            open: false,
        }
    }

    /// Opens the notebook of the bot `name`, holding `text`.
    pub fn show(&mut self, name: &str, text: &str, cx: &mut Context<Self>) {
        self.shown = Some((name.to_owned(), text.to_owned()));
        self.open = true;
        cx.notify();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.open = false;
        cx.notify();
    }

    pub fn is_open(&self) -> bool {
        self.open
    }
}

impl Default for BotNotebook {
    fn default() -> Self {
        Self::new()
    }
}

impl Render for BotNotebook {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let (name, text) = self.shown.clone().unwrap_or_default();
        let closes = cx.entity().downgrade();
        let empty = text.trim().is_empty();
        let modal =
            crate::dialogs::modal("bot-notebook", format!("{name}'s notebook"), self.open, cx)
                .sentence(match empty {
                    true => {
                        "Its notebook is empty: the bot writes in it what it is in the middle of."
                    }
                    false => {
                        "What the bot keeps for itself: what it is in the middle of, why, what it \
                waits for. Read only."
                    }
                })
                .large()
                .takes_focus()
                .on_close(move |_, cx| {
                    closes.update(cx, |this, cx| this.close(cx)).ok();
                });
        if empty {
            return modal;
        }
        let text = SharedString::from(text);
        modal.child(
            div()
                .id("bot-notebook-text")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .py(space::SM)
                .px(space::MD)
                .rounded(radius::CONTROL)
                .bg(p.field)
                .border_1()
                .border_color(p.field_line)
                .text_interface()
                .text_color(p.text)
                .whitespace_normal()
                .reads(text.clone())
                .child(text)
                .test_support(),
        )
    }
}

/// A bot's own memory, from its page's "⋯" (`docs/memory.md`, "A bot's memory"): the list and
/// actions of a project's Memory tab, of the entries only this bot reads, asked of the machine it
/// runs on, in the kit's modal.
pub struct BotMemory {
    /// The bot's id and name, and its list, while it is open; what it showed last stays while it
    /// fades out.
    shown: Option<(String, String, Entity<crate::memory::MemoryTab>)>,
    open: bool,
}

impl BotMemory {
    pub fn new() -> Self {
        Self {
            shown: None,
            open: false,
        }
    }

    /// Opens the memory of the bot `id`, named `name`, with `tab`, its list.
    pub fn show(
        &mut self,
        id: &str,
        name: &str,
        tab: Entity<crate::memory::MemoryTab>,
        cx: &mut Context<Self>,
    ) {
        self.shown = Some((id.to_owned(), name.to_owned(), tab));
        self.open = true;
        cx.notify();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.open = false;
        cx.notify();
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// The list of the bot `id`'s memory, while it is open.
    pub fn tab_of(&self, id: &str) -> Option<Entity<crate::memory::MemoryTab>> {
        self.shown
            .as_ref()
            .filter(|(shown, _, _)| self.open && shown == id)
            .map(|(_, _, tab)| tab.clone())
    }

    /// The list shown, while it is open.
    pub fn tab(&self) -> Option<Entity<crate::memory::MemoryTab>> {
        self.shown
            .as_ref()
            .filter(|_| self.open)
            .map(|(_, _, tab)| tab.clone())
    }
}

impl Default for BotMemory {
    fn default() -> Self {
        Self::new()
    }
}

impl Render for BotMemory {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let name = self
            .shown
            .as_ref()
            .map(|(_, name, _)| name.clone())
            .unwrap_or_default();
        let closes = cx.entity().downgrade();
        let modal = crate::dialogs::modal("bot-memory", format!("{name}'s memory"), self.open, cx)
            .large()
            .takes_focus()
            .on_close(move |_, cx| {
                closes.update(cx, |this, cx| this.close(cx)).ok();
            });
        match &self.shown {
            Some((_, _, tab)) => modal.child(crate::dialogs::following(
                "bot-memory-list",
                div()
                    .id("bot-memory-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(tab.clone()),
                window,
                cx,
            )),
            None => modal,
        }
    }
}

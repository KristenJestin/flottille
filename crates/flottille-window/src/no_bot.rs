//! What the window shows while there is no bot and nothing else to open: a boat on the water, and
//! one button, which makes the first one (#2692).

use gpui_design_system::{Button, TextStep, enter, palette, space};
use gpui_kit::{
    AppContext as _, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement as _, Styled, TestSupportExt as _, WeakEntity, Window, div,
    relative,
};

use crate::a11y::Told as _;
use crate::design::{self, Scale as _};
use crate::sea::Sea;
use crate::sentences::say;
use crate::shell::Shell;

pub struct NoBot {
    shell: WeakEntity<Shell>,
    sea: Entity<Sea>,
    renders: usize,
}

impl NoBot {
    pub(crate) fn new(
        shell: WeakEntity<Shell>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            shell,
            sea: cx.new(|cx| Sea::new(window, cx)),
            renders: 0,
        }
    }

    pub fn sea(&self) -> &Entity<Sea> {
        &self.sea
    }

    /// How many times it was rendered: the sea moves without it.
    pub fn renders(&self) -> usize {
        self.renders
    }
}

impl Render for NoBot {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.renders += 1;
        let p = palette(cx);
        let (title, said) = (say!("no_bot.title"), say!("no_bot.what_to_do"));
        let (shell, sails) = (self.shell.clone(), self.sea.clone());
        let new_bot =
            Button::primary("first-bot", say!("list.new_bot")).on_click(move |_, window, cx| {
                Sea::sail(&sails, window, cx);
                shell.update(cx, |shell, cx| shell.new_bot(window, cx)).ok();
            });
        let words = div()
            .flex()
            .flex_col()
            .items_center()
            .text_center()
            .gap(design::step::TIGHT)
            .px(space::XL)
            .child(
                div()
                    .id("no-bot-title")
                    .on_step(TextStep::Large)
                    .reads(title)
                    .child(title)
                    .test_support(),
            )
            .child(
                div()
                    .id("no-bot-what-to-do")
                    .text_interface()
                    .text_color(p.mute)
                    .reads(said)
                    .child(said)
                    .test_support(),
            )
            .child(div().pt(space::LG).child(new_bot));
        let (over, left) = (self.sea.clone(), self.sea.clone());
        div()
            .id("no-bot")
            .size_full()
            .relative()
            .on_mouse_move(move |event, window, cx| Sea::pointer(&over, event.position, window, cx))
            .on_hover(move |inside, _, cx| {
                if !inside {
                    Sea::pointer_left(&left, cx);
                }
            })
            .child(div().absolute().inset_0().child(self.sea.clone()))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(relative(design::sea::WORDS))
                    .child(enter("no-bot-words", 1, words)),
            )
            .test_support()
    }
}

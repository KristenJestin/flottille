//! The programs that are enabled and cannot start an agent now, said where a model is chosen:
//! their models are not in the choice, and nothing there would say why.

use gpui_design_system::color::mix;
use gpui_design_system::{Type as _, changing, hoverable, palette, presence_of, space};
use gpui_kit::{
    App, Div, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement as _, Styled, TestSupportExt as _, Window, div,
};

use crate::a11y::Told as _;
use crate::commands::ShellOf;
use crate::design::Scale as _;
use crate::providers::Providers;
use crate::sentences::say;

/// Opens the providers in the Settings of the machine `shell` is of.
pub(crate) fn opens_providers(shell: ShellOf) -> impl Fn(&mut Window, &mut App) + Clone + 'static {
    move |window, cx| {
        let machine = shell.machine().map(str::to_owned);
        shell
            .update(cx, |shell, cx| shell.open_providers(machine, window, cx))
            .ok();
    }
}

/// Under a choice of a model: a line for each program that is enabled and not ready, with its
/// reason and the way to its row in Settings (`open`). Each unfolds and folds away. A line is
/// `<scope>-<provider>-not-ready`, its link `…-open`.
pub(crate) fn not_ready(
    scope: &str,
    providers: &Providers,
    open: impl Fn(&mut Window, &mut App) + Clone + 'static,
    cx: &App,
) -> Div {
    let p = palette(cx);
    let lines = providers.list.iter().map(|provider| {
        let id = SharedString::from(format!("{scope}-{}-not-ready", provider.name));
        let line = SharedString::from(format!("{id}-line"));
        let open = open.clone();
        let said = provider.not_ready_line().map(SharedString::from);
        presence_of(line, said, move |said| {
            let words = changing(
                SharedString::from(format!("{id}-text")),
                said.clone(),
                |said| div().child(said).into_any_element(),
            );
            div()
                .id(id.clone())
                .reads(said)
                .flex()
                .items_start()
                .gap(space::SM)
                .text_detail()
                .text_color(p.mute)
                .child(div().flex_1().min_w_0().child(words))
                .child(hoverable(
                    div()
                        .id(SharedString::from(format!("{id}-open")))
                        .aria_label(say!("models.open_settings"))
                        .flex_none()
                        .cursor_pointer()
                        .medium()
                        .text_color(p.text)
                        .child(say!("models.open_settings"))
                        .presses(move |_, window, cx| open(window, cx)),
                    move |d, t| d.text_color(mix(p.text, p.acc_ink(), t)),
                ))
                .test_support()
                .into_any_element()
        })
        .space(space::SM)
    });
    div().flex().flex_col().children(lines)
}

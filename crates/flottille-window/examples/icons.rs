//! Every icon and mark of the window on one page, still, at the sizes the window draws them, in the
//! text's ink: `cargo run -p flottille-window --example icons [-- --light]`. For the maintainer's
//! eye, in a nested compositor (`docs/reference/gpui.md`): the tests hold the files.

use flottille_window::glyphs::{Assets, DRAWN, RESTS, RUNS, THEM};
use gpui_design_system::theme::Shade;
use gpui_design_system::{Icon, icon, palette, space};
use gpui_kit::{
    AppContext as _, Bounds, Context, IntoElement, ParentElement, Render, Styled, TaskExt as _,
    Window, WindowBounds, WindowOptions, div, px, size,
};

const SIZES: [f32; 5] = [12., 14., 16., 18., 32.];

fn main() {
    let light = std::env::args().any(|arg| arg == "--light");
    gpui_kit::application().with_assets(Assets).run(move |cx| {
        flottille_window::init(cx);
        let shade = match light {
            true => Shade::Light,
            false => Shade::Dark,
        };
        gpui_design_system::appearance::appear(
            gpui_design_system::Appearance {
                source: gpui_design_system::Source::Theme(flottille_window::OWN_THEME.into()),
                shade,
            },
            cx,
        );
        let bounds = Bounds::centered(None, size(px(1000.), px(800.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, move |_, cx| cx.new(|_| Sheet)).detach_and_log_err(cx);
    });
}

struct Sheet;

impl Render for Sheet {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let all = || {
            let icons = DRAWN.iter().map(|(name, _)| Icon::Lucide(name));
            icons.chain([
                Icon::Chevron,
                Icon::ChevronUp,
                Icon::ToEnd,
                Icon::Menu,
                RUNS,
                RESTS,
                THEM,
            ])
        };
        div()
            .size_full()
            .bg(p.bg)
            .text_color(p.text)
            .p(space::XL)
            .flex()
            .flex_col()
            .gap(space::XXL)
            .children(SIZES.map(|side| {
                div()
                    .flex()
                    .flex_wrap()
                    .gap(space::MD)
                    .children(all().map(|glyph| icon(glyph).size(px(side)).text_color(p.text)))
            }))
    }
}

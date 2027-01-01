//! Flottille's own look, in one place: its colours, faces, scale of texts, radii, steps, shadows
//! and motion. The kit holds the mechanism and a neutral default; [`init`](crate::init) gives it
//! what is here, and a screen names a value of this module, never a size or a colour of its own
//! (`tests/window_rules.rs`).
//!
//! A desktop theme that is followed keeps its own colours: what a control is painted with is given
//! as a role of the palette ([`Paints`]), which such a theme has too.

use std::borrow::Cow;
use std::time::Duration;

use gpui_design_system::color::{hex, mix, over};
use gpui_design_system::look::{Fonts, Role};
use gpui_design_system::motion::Curve;
use gpui_design_system::theme::Shade;
use gpui_design_system::typography::add_fonts;
use gpui_design_system::{
    Afloat, Dialogs, Durations, Heights, Identity, Look, Paints, Palette, Radii, Sizes, SoftShadow,
    TextStep, TextStyle, Tokens, Type, Typeset,
};
use gpui_kit::{App, BoxShadow, FontWeight, Hsla, Pixels, Styled, px, rgba, transparent_black};

/// The face of every text.
pub const UI: &str = "Figtree";
/// The face of code, paths and counts.
pub const MONO: &str = "DM Mono";

/// Figtree is one variable file, cut at the weights the window uses: a face is chosen by its
/// weight, and the words of a button and a label are at 550. Their licences are beside them.
const FONTS: [&[u8]; 6] = [
    include_bytes!("../assets/fonts/Figtree-Regular.ttf"),
    include_bytes!("../assets/fonts/Figtree-Medium.ttf"),
    include_bytes!("../assets/fonts/Figtree-Label.ttf"),
    include_bytes!("../assets/fonts/Figtree-SemiBold.ttf"),
    include_bytes!("../assets/fonts/DMMono-Regular.ttf"),
    include_bytes!("../assets/fonts/DMMono-Medium.ttf"),
];

/// How round a surface is. What is round by nature is `rounded_full()`.
pub mod radius {
    use gpui_kit::{Pixels, px};

    /// A tag, a thumbnail, a small mark.
    pub const SMALL: Pixels = px(6.);
    /// A control, a line of a list.
    pub const CONTROL: Pixels = px(9.);
    /// A bot's line of the list.
    pub const BOT: Pixels = px(12.);
    /// A card, a menu, a toast, a field of several lines.
    pub const CARD: Pixels = px(14.);
    /// A dialog, the composer.
    pub const DIALOG: Pixels = px(18.);
    /// A message's bubble.
    pub const BUBBLE: Pixels = px(16.);
    /// The corner of a bubble on the side of who wrote it.
    pub const TAIL: Pixels = px(5.);
}

/// The small distances the kit's `space` has no name for; a screen takes the others there.
pub mod step {
    use gpui_kit::{Pixels, px};

    /// 2 px: what sets a mark on the first line of its text.
    pub const HAIR: Pixels = px(2.);
    /// 6 px.
    pub const TIGHT: Pixels = px(6.);
    /// 10 px.
    pub const SNUG: Pixels = px(10.);
    /// 14 px.
    pub const WIDE: Pixels = px(14.);
}

/// The height of a field of one line.
pub const FIELD: Pixels = px(36.);
/// The height of the field a dialog starts from.
pub const LARGE_FIELD: Pixels = px(44.);
/// The height of a line of a plain list, and of a setting in a dialog.
pub const LINE: Pixels = px(34.);
pub const SETTING: Pixels = px(46.);
/// The width of a select at the end of a setting: of one word, of a few.
pub const SELECT: Pixels = px(152.);
pub const WIDE_SELECT: Pixels = px(224.);
/// The width of the choice of who decides, the same on each line so that they make a column.
pub const ANSWER: Pixels = px(166.);
/// The square of a service, and the picture in it.
pub const SERVICE: Pixels = px(32.);
pub const SERVICE_PICTURE: Pixels = px(18.);
/// What is between two groups of fields of a dialog.
pub const GROUPS: Pixels = px(28.);
/// The picture of what a line of a choice names, and how high a list of them gets before it
/// scrolls: five lines with what each says under it.
pub const CHOICE_PICTURE: Pixels = px(20.);
pub const FIVE_CHOICES: Pixels = px(308.);
/// The height of a button, and the side of one that is only an icon.
pub const BUTTON: Pixels = px(32.);

/// The height of the header of a page.
pub const HEADER: Pixels = px(64.);
/// The widest a talk and its field get.
pub const TALK: Pixels = px(720.);
/// A bot's work beside its talk, and in its bubble.
pub const WORK: Pixels = px(340.);
/// The sheet, the page's own room, from which a bot's work stands at the right of its talk: this
/// wide; else over it: this high.
pub const WORK_BESIDE: Pixels = px(1080.);
pub const WORK_OVER: Pixels = px(1180.);
/// A session opened over its bot's page: how wide its panel is, and the most of the page it takes.
pub const PANEL: Pixels = px(720.);
pub const PANEL_MOST: f32 = 0.92;
/// A line of a list in that panel, of one line of text or of two.
pub const PANEL_LINE: Pixels = px(56.);
/// What a session changed, beside its talk.
pub const CHANGE: Pixels = px(520.);
/// The steps of a session: a line for each.
pub mod steps {
    use gpui_kit::{Pixels, px};

    /// The line over them, which says how many they are, and one of them.
    pub const HEAD: Pixels = px(28.);
    pub const LINE: Pixels = px(32.);
    /// The icon a line leads with, and the chevron it ends on.
    pub const ICON: Pixels = px(16.);
    pub const CHEVRON: Pixels = px(12.);
    /// Where the words of a line start: its side, its icon and the gap after it.
    pub const INDENT: Pixels = px(8. + 16. + 10.);
}

/// A project's page: its work in one column, what goes with it at its side.
pub mod project {
    use gpui_kit::{Pixels, px};

    /// The widest the two get together, and the side's own width.
    pub const WIDEST: Pixels = px(1120.);
    pub const SIDE: Pixels = px(300.);
    /// The sheet at and under which the side comes under the work.
    pub const ONE_COLUMN: Pixels = px(920.);
    /// The sheet at and under which a line says less: not the lines changed.
    pub const NARROW: Pixels = px(620.);
    /// The height of a line of the work, and of one with a single line of text: to do, done.
    pub const LINE: Pixels = px(56.);
    pub const LOW_LINE: Pixels = px(42.);
    /// What a line starts with: the seat of who has the piece, and the icon in it.
    pub const SEAT: f32 = 30.;
    pub const ICON: Pixels = px(18.);
    /// The face of a bot at the side, and in the list of who a ticket is given to.
    pub const FACE: f32 = 26.;
    pub const SMALL_FACE: f32 = 22.;
    /// The picture of the project in the header of its page, and in the one of a piece.
    pub const PICTURE: Pixels = px(24.);
    pub const SMALL_PICTURE: Pixels = px(18.);
    /// How much of the raised ground a line takes under the pointer, and while its piece is open.
    pub const LIT: f32 = 0.45;
    pub const OPEN: f32 = 0.7;
    /// How wide the list of who a ticket is given to is.
    pub const HANDS: Pixels = px(220.);
}

/// The card of what waits for the user, above the field.
pub mod asked {
    use gpui_kit::{Pixels, px};

    /// The seat of the icon of its kind, how round it is, that icon, and how much of the orange is
    /// behind it.
    pub const SEAT: Pixels = px(38.);
    pub const CORNER: Pixels = px(11.);
    pub const ICON: Pixels = px(20.);
    pub const TINT: f32 = 0.14;
    /// Between that seat and the words, and where what is under them starts.
    pub const BESIDE: Pixels = px(13.);
    pub const INSET: Pixels = px(38. + 13.);
    /// The sign beside "Can be undone", and the one of a machine that is off.
    pub const UNDO: Pixels = px(15.);
    pub const OFF: Pixels = px(17.);
    /// The share of the text's ink in the thin rule between two voices.
    pub const RULE: f32 = 0.09;
    /// The least a line of words keeps before what is beside it goes under it.
    pub const LINE: Pixels = px(220.);
}

/// The list at the left: its bots, the user's sessions, the projects.
pub mod list {
    use gpui_kit::{Pixels, px};

    /// How wide it is, and how wide under [`WIDE`](crate::shell::WIDE).
    pub const WIDTH: Pixels = px(272.);
    pub const WIDTH_MEDIUM: Pixels = px(236.);
    /// How wide it is closed to its faces.
    pub const CLOSED: Pixels = px(76.);
    /// The line at its right, and what its two sides take: 10 px, 8 px and that line.
    pub const BORDER: Pixels = px(1.);
    pub const SIDES: Pixels = px(10. + 8. + 1.);
    /// The room between its sides once it is closed: what a button there takes.
    pub const INSIDE_CLOSED: Pixels = px(76. - 10. - 8. - 1.);
    /// Between two lines one can touch, whatever the list: the light of one never meets the next.
    pub const BETWEEN: Pixels = super::step::HAIR;
    /// A line of one line of text: a session, a project.
    pub const LINE: Pixels = px(34.);
    /// The same with a second line under it, as the kit draws it.
    pub const TWO_LINES: Pixels = px(43.);
    /// A bot's line, the seat its picture has there, and its face, which is larger than its seat.
    pub const BOT: Pixels = px(60.);
    pub const SEAT: f32 = 42.;
    pub const FACE: f32 = 50.;
    /// A project's picture.
    pub const PICTURE: Pixels = px(18.);
    /// The heading of a section, and what a click folds in it.
    pub const HEADING: Pixels = px(32.);
    pub const FOLD: Pixels = px(28.);
    /// The dot of a line that waits for the user.
    pub const DOT: Pixels = px(9.);
    /// Where that dot is on a bot's line, by its middle: how far from the right and from the top,
    /// the list open, then closed.
    pub const DOT_OPEN: (f32, f32) = (14.5, 39.5);
    pub const DOT_CLOSED: (f32, f32) = (8.5, 12.5);
    /// The logo beside the name.
    pub const LOGO: Pixels = px(24.);
    /// The icon of the projects once the list is closed, and the picture of each of its four tiles.
    pub const TILES: Pixels = px(24.);
    pub const TILE: Pixels = px(9.);
    /// What is in the panel of a button of the closed list: the sessions, the projects.
    pub const SESSIONS_PANEL: Pixels = px(260.);
    pub const PROJECTS_PANEL: Pixels = px(232.);
    /// The edge one closes it by: how wide it answers, how much of it is past the list, how far it is
    /// from the top and the bottom, and the line that shows there.
    pub const EDGE: Pixels = px(13.);
    pub const EDGE_PAST: Pixels = px(6.);
    pub const EDGE_INSET: Pixels = px(28.);
    pub const EDGE_LINE: Pixels = px(2.);
}

/// The form of a bot: the bot as it will be, its name, and the maker of its face.
pub mod maker {
    use gpui_kit::{Pixels, px};

    /// The side of the bot as it will be, one that is made and one that is changed.
    pub const PREVIEW: f32 = 176.;
    pub const PREVIEW_CHANGED: f32 = 140.;
    /// The widest its name gets.
    pub const NAME: Pixels = px(320.);
    /// The side of a tile and of the face in it; those of the tempers, with room for its name.
    pub const TILE: f32 = 80.;
    pub const FACE: f32 = 72.;
    pub const LARGE_TILE: f32 = 126.;
    pub const LARGE_FACE: f32 = 104.;
    /// The share of its tile a colour takes, and how round it is.
    pub const HUE: f32 = 0.58;
    pub const HUE_ROUND: f32 = 0.38;
}

/// The quick switcher (Ctrl K): its lines are the list's own but a bot's.
pub mod switcher {
    use gpui_kit::{Pixels, px};

    /// Its field, which has no ground of its own.
    pub const FIELD: Pixels = px(44.);
    /// The seat of what a line leads with, the same for all, so that their titles are in line.
    pub const SEAT: Pixels = px(32.);
    /// A bot's line and its face, and the face of a bot beside what is its own.
    pub const BOT: Pixels = px(46.);
    pub const FACE: f32 = 32.;
    pub const SMALL_FACE: f32 = 22.;
    /// A project's picture.
    pub const PICTURE: Pixels = px(15.);
    /// The most what is said at the right of a line takes, before it is cut: the title is read
    /// first.
    pub const BESIDE: Pixels = px(240.);
}

/// The sea and its boat, where there is no bot yet (`sea.rs`), and the words over them.
pub mod sea {
    use gpui_design_system::Palette;
    use gpui_design_system::color::mix;
    use gpui_kit::Hsla;

    /// Where the water is and where the words start, as shares of the page's height.
    pub const LEVEL: f32 = 0.74;
    pub const WORDS: f32 = 0.2;
    /// How wide the boat's drawing is, in px, and at most which share of the page's width.
    pub const BOAT: f32 = 150.;
    pub const BOAT_SHARE: f32 = 0.24;

    /// The boat, its small sail and the water, each opaque.
    #[derive(Clone, Copy, PartialEq)]
    pub struct Inks {
        pub boat: Hsla,
        pub small: Hsla,
        pub water: Hsla,
    }

    impl Inks {
        pub fn map(self, f: impl Fn(Hsla) -> Hsla) -> Self {
            Self {
                boat: f(self.boat),
                small: f(self.small),
                water: f(self.water),
            }
        }
    }

    /// Quiet, tones of the ground and no colour: by day the water is a step darker than by night,
    /// or it would not be seen. How light the ground is says which, so that a theme that changes
    /// goes from one to the other.
    pub fn inks(p: &Palette) -> Inks {
        let boat = mix(p.text, p.bg, 0.68);
        Inks {
            boat,
            small: mix(boat, p.bg, 0.42),
            water: mix(p.card, p.card2, ((p.bg.l - 0.2) / 0.6).clamp(0., 1.)),
        }
    }
}

/// The space on each side of what a dialog holds.
const DIALOG_SIDE: Pixels = px(28.);
/// What a dialog puts around its body in width, both sides together, its edges of 1 px included.
pub const DIALOG_AROUND: f32 = 2. * 28. + 2.;

/// The height of a switch.
const SWITCH: Pixels = px(22.);
/// Where the label of a switch starts, for what is said under it: past its track, which the kit
/// draws 37 px wide for this height, and the gap of 10 px.
pub const UNDER_SWITCH: Pixels = px(37. + 10.);

/// A step of the scale: its size, its line and its weight.
const fn style(step: TextStep) -> TextStyle {
    let (size, line, weight) = match step {
        TextStep::Title => (20., 26., 600.),
        TextStep::Large => (26., 34., 600.),
        TextStep::Heading => (14., 21., 600.),
        TextStep::Reading => (15., 23., 400.),
        TextStep::Interface => (14., 21., 400.),
        TextStep::Detail => (13., 19., 400.),
        TextStep::Code => (13., 21., 400.),
        TextStep::Small => (12., 18., 500.),
    };
    TextStyle { size, line, weight }
}

const STEPS: [TextStep; 8] = [
    TextStep::Title,
    TextStep::Large,
    TextStep::Heading,
    TextStep::Reading,
    TextStep::Interface,
    TextStep::Detail,
    TextStep::Code,
    TextStep::Small,
];

/// The size of a text of `step`, for what is measured or drawn by hand.
pub const fn size_of(step: TextStep) -> f32 {
    style(step).size
}

/// The line of a text of `step`.
pub const fn line_of(step: TextStep) -> f32 {
    style(step).line
}

/// A text on a step of the scale. A step at the weight of a text keeps the weight around it, so
/// that a chosen row's words stay heavier whatever their size.
pub trait Scale: Styled + Sized {
    fn on_step(self, step: TextStep) -> Self {
        let TextStyle { size, line, weight } = style(step);
        let sized = self.text_size(px(size)).line_height(px(line));
        match weight > FontWeight::NORMAL.0 {
            true => sized.font_weight(FontWeight(weight)),
            false => sized,
        }
    }

    /// 20 px: the title of a page or of a dialog.
    fn text_title(self) -> Self {
        self.on_step(TextStep::Title)
    }

    /// 14 px, heavier: the title of a section or of a card.
    fn text_heading(self) -> Self {
        self.on_step(TextStep::Heading)
    }

    /// 15 px: what is read at length, or written.
    fn text_reading(self) -> Self {
        self.on_step(TextStep::Reading)
    }

    /// 14 px: the words of the interface.
    fn text_interface(self) -> Self {
        self.on_step(TextStep::Interface)
    }

    /// 13 px: what is said under or beside them.
    fn text_detail(self) -> Self {
        self.on_step(TextStep::Detail)
    }

    /// 12 px: a caption, a count.
    fn text_small(self) -> Self {
        self.on_step(TextStep::Small)
    }

    /// Code and paths.
    fn mono_code(self) -> Self {
        self.mono(size_of(TextStep::Code)).on_step(TextStep::Code)
    }

    /// The smallest code: a count, a time, a key.
    fn mono_small(self) -> Self {
        self.mono(size_of(TextStep::Code)).on_step(TextStep::Small)
    }
}

impl<T: Styled> Scale for T {}

/// The weight of the words of a button, of a label and of a bot's name.
pub const LABEL: FontWeight = FontWeight(550.);

/// The colours, in both shades. What the drawing does not name is mixed from what it does.
pub fn palette(shade: Shade) -> Palette {
    let light = shade == Shade::Light;
    let pick = |dark: u32, day: u32| hex(if light { day } else { dark });
    let ground = pick(0x111010, 0xf3f3f1);
    let sheet = pick(0x171616, 0xfefdfd);
    let raised = pick(0x1f1e1e, 0xf7f6f4);
    let raised2 = pick(0x2a2928, 0xeceae8);
    let line = pick(0x262525, 0xe6e5e2);
    let text = pick(0xeeedec, 0x1e1c1b);
    let mute = pick(0xaca9a7, 0x5a5755);
    // The orange: what the user presses, and what waits for them.
    let orange = pick(0xff7d4a, 0xff9557);
    let on_orange = hex(0x2a0f04);
    let run = pick(0x7fa8ff, 0x2a56bf);
    let ok = pick(0x6fc48b, 0x1c7440);
    let fail = pick(0xf0776c, 0xb3322a);
    let kit = Palette::own(shade);
    let wash = |colour: Hsla| over(colour, 0.12, sheet);
    let shade_of = |strength: u8| match light {
        true => rgba(0x281e_1400 | u32::from(strength)),
        false => rgba(u32::from(strength)),
    };
    Palette {
        body: ground,
        rail: ground,
        side: ground,
        bg: sheet,
        card: raised,
        shell: raised,
        card2: raised2,
        line,
        // The edge of what floats, and of a box to tick.
        line2: over(text, 0.12, raised),
        hover: pick(0x1c1b1b, 0xefeeec),
        sel: pick(0x2d2b2a, 0xe2e0de),
        text,
        mute,
        faint: pick(0x8d8b88, 0x6b6865),
        faint_over: Some(mute),
        acc: orange,
        on_acc: on_orange,
        // A link and a match are in the text's ink: the orange is never said for nothing.
        acc_ink: Some(text),
        wait: orange,
        on_wait: on_orange,
        // By day the orange is a fill, never a word.
        wait_ink: light.then_some(text),
        wait_bg: pick(0x26211f, 0xf7f3ef),
        wait_line: pick(0x533124, 0xfee2d2),
        // A veil and no edge: a field then reads on the page and on a card.
        field: text.opacity(0.03),
        field_line: transparent_black(),
        focus_line: mix(raised, text, 0.26),
        focus_ring: raised2,
        focus: Some(pick(0xa25435, 0xffbf99)),
        run,
        run_bg: wash(run),
        ok,
        ok_bg: wash(ok),
        add: wash(ok),
        fail,
        fail_bg: wash(fail),
        del: wash(fail),
        on_fail: sheet,
        fail_line: over(fail, 0.3, raised),
        pend: kit.pend,
        pend_bg: wash(kit.pend),
        away: kit.away,
        away_bg: wash(kit.away),
        scrim: shade_of(if light { 0x29 } else { 0x6b }).into(),
        // Full strength by night: each shadow takes its share (`SHADE`).
        shadow: shade_of(if light { 0x61 } else { 0xff }).into(),
    }
}

/// The share of the palette's shadow what floats takes: black at 42 % by night, a brown at 16 %
/// by day. A followed theme's is black at full strength, which asks for the same share.
const SHADE: f32 = 0.42;

fn look() -> Look {
    Look {
        fonts: Fonts {
            ui: UI.into(),
            ..Fonts::default()
        },
        sizes: Sizes {
            button: BUTTON,
            icon_button: BUTTON,
            field: FIELD,
            segmented: px(34.),
            segment_padding: px(12.),
            ..Sizes::default()
        },
        ..Look::default()
    }
}

fn tokens() -> Tokens {
    let below = |y: f32, blur: f32| SoftShadow {
        strength: SHADE,
        ..SoftShadow::new(px(y), px(blur))
    };
    let ms = Duration::from_millis;
    STEPS
        .into_iter()
        .fold(Tokens::new(), |tokens, step| tokens.text(step, style(step)))
        .label_weight(LABEL.0)
        .radii(Radii {
            small: radius::SMALL,
            control: radius::CONTROL,
            card: radius::CARD,
            dialog: radius::DIALOG,
        })
        // The last is a distance of the page, which stays where it is.
        .steps([2., 4., 6., 8., 10., 12., 14., 16., 20., 28., 48.].map(px))
        .shadow(Afloat::Tooltip, below(6., 18.))
        .shadow(Afloat::Menu, below(16., 44.))
        .shadow(Afloat::Action, below(6., 18.))
        .shadow(Afloat::Toast, below(14., 36.))
        .shadow(Afloat::Dialog, below(30., 80.))
        .durations(Durations {
            hover: ms(140),
            enter: ms(240),
            panel: ms(280),
            cover: ms(420),
            ..Durations::default()
        })
        .curve(Curve::Bezier(0.215, 0.61, 0.355, 1.))
        .small_curve(Curve::Bezier(0.3, 1.25, 0.5, 1.))
        .heights(Heights {
            select: Some(px(34.)),
            row: Some(px(34.)),
            setting: Some(px(52.)),
            // The 64 px of a page's header come with the pages: here it would push them down.
            header: None,
            switch: Some(SWITCH),
        })
        .ring(px(2.))
        .icon(px(18.))
        .paints(Paints {
            secondary: Some(Role::Card2),
            hover_over: Some(Role::Card2),
            field_over: Some(Role::Card2),
            // The chosen fill, not the raised one: it reads on a card by day too.
            segment: Some(Role::Sel),
            entry: Some(Role::Text),
            card_line: Some(Role::Card),
            dialog: Some(Role::Bg),
        })
        .dialogs(Dialogs {
            title: Some(TextStep::Title),
            side: Some(DIALOG_SIDE),
            width: Some(px(560.)),
            foot_line: true,
        })
}

/// The shadow of what a screen floats itself.
pub fn shadow(afloat: Afloat, p: &Palette) -> Vec<BoxShadow> {
    tokens().soft_shadow(afloat, p).into_iter().collect()
}

/// The ground of a bot's work on its page: between the page's own and the one behind it.
pub fn work(p: &Palette) -> Hsla {
    mix(p.bg, p.body, 0.62)
}

/// The colours of what stands on a raised ground, a panel's: what is raised elsewhere is the page's
/// own colour there, or it would not be seen.
pub fn on_raised(p: Palette) -> Palette {
    Palette {
        card: p.bg,
        shell: p.bg,
        ..p
    }
}

/// Starts the kit in Flottille's look.
pub(crate) fn init(identity: Identity, cx: &mut App) {
    add_fonts(FONTS.map(Cow::Borrowed), cx);
    let typeset = Typeset::new().mono(MONO);
    gpui_design_system::init_with_tokens(identity, look(), typeset, tokens(), cx);
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_design_system::color::contrast;

    const READS: f32 = 4.5;

    fn each_shade() -> [(Shade, Palette); 2] {
        [Shade::Dark, Shade::Light].map(|shade| (shade, palette(shade)))
    }

    #[test]
    fn every_ink_reads_on_each_surface_it_is_drawn_on() {
        for (shade, p) in each_shade() {
            let veil = |under: Hsla| over(p.text, p.field.a, under);
            let quiet = [
                ("ground", p.body),
                ("sheet", p.bg),
                ("raised", p.card),
                ("hover", p.hover),
                ("a field", veil(p.bg)),
                ("a field on a card", veil(p.card)),
                ("a request", p.wait_bg),
                ("a bot's work", work(&p)),
            ];
            let over_them = [("raised2", p.card2), ("chosen", p.sel)];
            let inks = [
                ("text", p.text),
                ("mute", p.mute),
                ("link", p.acc_ink()),
                ("waits", p.wait_ink()),
                ("runs", p.run),
                ("failed", p.fail),
                ("pending", p.pend),
                ("away", p.away),
            ];
            let mut drawn = Vec::new();
            for (ink, colour) in inks {
                for (surface, under) in quiet.iter().chain(&over_them) {
                    drawn.push((ink, colour, *surface, *under));
                }
            }
            for (surface, under) in quiet {
                drawn.push(("faint", p.faint, surface, under));
                drawn.push(("done", p.ok, surface, under));
            }
            for (surface, under) in over_them {
                drawn.push(("faint", p.faint_over(1.), surface, under));
            }
            drawn.extend([
                ("done", p.ok, "raised2", p.card2),
                ("a button", p.on_acc, "the orange", p.acc),
                ("a badge", p.on_wait, "the orange", p.wait),
                ("a danger button", p.on_fail, "the red", p.fail),
                ("runs", p.run, "its tint", p.run_bg),
                ("done", p.ok, "its tint", p.ok_bg),
                ("failed", p.fail, "its tint", p.fail_bg),
                ("pending", p.pend, "its tint", p.pend_bg),
                ("away", p.away, "its tint", p.away_bg),
                ("text", p.text, "a line added", p.add),
                ("text", p.text, "a line removed", p.del),
            ]);
            for (ink, colour, surface, under) in drawn {
                let ratio = contrast(colour, under);
                assert!(ratio >= READS, "{shade:?}: {ink} on {surface}: {ratio:.2}");
            }
            // On a chosen line what is done is a sign, not a word.
            assert!(contrast(p.ok, p.sel) >= 3., "{shade:?}");
        }
    }

    #[test]
    fn by_day_the_orange_is_a_fill_and_never_a_word() {
        let p = palette(Shade::Light);
        assert_eq!(p.wait_ink(), p.text);
        assert_eq!(p.acc_ink(), p.text);
        assert_eq!(p.ring_ink(), p.text, "the ring stands out by day too");
        let p = palette(Shade::Dark);
        assert_eq!(p.wait_ink(), p.wait);
        assert_eq!(p.ring_ink(), hex(0xa25435));
    }

    #[test]
    fn the_shadows_are_a_black_at_42_and_a_brown_at_16_per_cent() {
        for (shade, strength) in [(Shade::Dark, 0.42), (Shade::Light, 0.16)] {
            for afloat in [Afloat::Menu, Afloat::Toast, Afloat::Dialog] {
                let drawn = shadow(afloat, &palette(shade));
                assert!((drawn[0].color.a - strength).abs() < 0.005, "{shade:?}");
            }
        }
    }

    #[test]
    fn the_screens_and_the_kit_share_one_scale() {
        let given = tokens();
        for step in STEPS {
            assert_eq!(given.text_style(step), style(step), "{step:?}");
        }
        assert_eq!(
            given.radius(gpui_design_system::Round::Dialog),
            radius::DIALOG
        );
    }

    /// The glyph of each figure as the window draws it: with tabular figures (`tnum`), where the
    /// face has them.
    fn figures(face: &ttf_parser::Face) -> Vec<ttf_parser::GlyphId> {
        use ttf_parser::Tag;
        use ttf_parser::gsub::{SingleSubstitution, SubstitutionSubtable};
        let tabular = |glyph: ttf_parser::GlyphId| {
            let table = face.tables().gsub?;
            let feature = table.features.find(Tag::from_bytes(b"tnum"))?;
            feature.lookup_indices.into_iter().find_map(|at| {
                let lookup = table.lookups.get(at)?;
                lookup
                    .subtables
                    .into_iter::<SubstitutionSubtable>()
                    .find_map(|subtable| match subtable {
                        SubstitutionSubtable::Single(SingleSubstitution::Format1 {
                            coverage,
                            delta,
                        }) => coverage
                            .contains(glyph)
                            .then(|| ttf_parser::GlyphId(glyph.0.wrapping_add_signed(delta))),
                        SubstitutionSubtable::Single(SingleSubstitution::Format2 {
                            coverage,
                            substitutes,
                        }) => substitutes.get(coverage.get(glyph)?),
                        _ => None,
                    })
            })
        };
        ('0'..='9')
            .map(|figure| {
                let glyph = face.glyph_index(figure).expect("a figure");
                tabular(glyph).unwrap_or(glyph)
            })
            .collect()
    }

    #[test]
    fn the_figures_of_a_column_have_one_width() {
        for file in FONTS {
            let face = ttf_parser::Face::parse(file, 0).expect("a font");
            let widths: Vec<_> = figures(&face)
                .into_iter()
                .map(|glyph| face.glyph_hor_advance(glyph).expect("a width"))
                .collect();
            assert!(widths.iter().all(|w| *w == widths[0]), "{widths:?}");
        }
    }

    #[test]
    fn each_weight_the_window_asks_has_a_file_of_its_own() {
        let weights = FONTS.map(|file| {
            let face = ttf_parser::Face::parse(file, 0).expect("a font");
            let family = face.names().into_iter().find_map(|name| {
                (name.name_id == ttf_parser::name_id::TYPOGRAPHIC_FAMILY
                    || name.name_id == ttf_parser::name_id::FAMILY)
                    .then(|| name.to_string())
                    .flatten()
                    .filter(|name| name == UI || name.starts_with(MONO))
            });
            (family.is_some(), face.weight().to_number())
        });
        assert_eq!(
            weights,
            [400, 500, 550, 600, 400, 500].map(|weight| (true, weight))
        );
    }
}

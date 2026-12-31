//! Where a page's talk, the lines under it and its composer stand in the width they have: one
//! column, the same for each of them.

use gpui_kit::{Div, IntoElement, ParentElement, Pixels, Size, Styled, Window, div, px};

use crate::design;
use gpui_design_system::space;

/// The widest a session's column gets, the space on each side of its talk included.
const SESSION: Pixels = px(780.);

/// The room of a bot's face at the left of its talk, and what is kept at its right.
const BESIDE: Pixels = px(112.);
const AFTER: Pixels = px(24.);
/// The same on a page this narrow or less.
const NARROW: Pixels = px(560.);
const NARROW_BESIDE: Pixels = px(88.);
const NARROW_AFTER: Pixels = px(12.);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Column {
    /// A session's: in the middle, a space on each side, less in a narrow window.
    #[default]
    Session,
    /// A bot's: its face beside it, so that the talk leaves it room at its left. `narrow` when
    /// the page is.
    Bot { narrow: bool },
}

impl Column {
    /// A bot's, on a page as wide as `sheet`.
    pub(crate) fn of_bot(sheet: Pixels) -> Self {
        Self::Bot {
            narrow: sheet <= NARROW,
        }
    }

    /// What it keeps at its left and at its right, at least.
    fn sides(self) -> (Pixels, Pixels) {
        match self {
            Self::Session => (px(0.), px(0.)),
            Self::Bot { narrow: false } => (BESIDE, AFTER),
            Self::Bot { narrow: true } => (NARROW_BESIDE, NARROW_AFTER),
        }
    }

    fn widest(self) -> Pixels {
        match self {
            Self::Session => SESSION,
            Self::Bot { .. } => design::TALK,
        }
    }

    /// Its left and its width in `width`: in the middle, but for the room it keeps on each side.
    pub(crate) fn place(self, width: Pixels) -> (Pixels, Pixels) {
        let (before, after) = self.sides();
        let wide = self.widest().min(width - before - after).max(px(0.));
        (before.max((width - wide) / 2.), wide)
    }

    /// The space inside it on each side of what it holds.
    pub(crate) fn inset(self, window: &Window) -> Pixels {
        match self {
            Self::Session if window.viewport_size().width < px(crate::shell::NARROW) => space::LG,
            Self::Session => space::XXL,
            Self::Bot { .. } => px(0.),
        }
    }

    /// The column itself, to be filled then [`set`](Self::set) in the width of the page.
    pub(crate) fn frame(self, window: &Window) -> Div {
        let frame = div().px(self.inset(window));
        match self {
            Self::Session => frame.w_full().max_w(SESSION).mx_auto(),
            Self::Bot { .. } => frame.w(design::TALK).min_w_0(),
        }
    }

    /// `frame` where [`place`](Self::place) says, in the whole width it is given.
    pub(crate) fn set(self, frame: impl IntoElement) -> Div {
        if self == Self::Session {
            return div().w_full().child(frame);
        }
        let (before, after) = self.sides();
        let side = |least: Pixels| div().flex_1().min_w(least);
        div()
            .w_full()
            .flex()
            .child(side(before))
            .child(frame)
            .child(side(after))
    }
}

/// Where a bot's work stands on its page, by the size of the sheet (the page's own room, never
/// the window's).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WorkPlace {
    /// At the right of the talk.
    Beside,
    /// Over the talk, as wide as the page.
    Over,
    /// In a bubble under its button: there is room for neither.
    Bubble,
}

impl WorkPlace {
    pub(crate) fn of(sheet: Size<Pixels>) -> Self {
        match sheet {
            sheet if sheet.width >= design::WORK_BESIDE => Self::Beside,
            // Its parts are beside each other there: a narrow page has no room for them.
            sheet if sheet.height >= design::WORK_OVER && sheet.width > NARROW => Self::Over,
            _ => Self::Bubble,
        }
    }
}

/// The side of a bot's face beside its field, and how far from the field it starts.
pub(crate) fn face_place(column: Column) -> (Pixels, Pixels) {
    match column {
        Column::Bot { narrow: true } => (px(68.), px(-78.)),
        _ => (px(84.), px(-98.)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::size;

    #[test]
    fn a_bot_s_talk_is_in_the_middle_and_leaves_its_face_its_room() {
        let place = |width: f32| {
            let (left, wide) = Column::of_bot(px(width)).place(px(width));
            (f32::from(left), f32::from(wide))
        };
        assert_eq!(place(1400.), (340., 720.));
        assert_eq!(place(944.), (112., 720.));
        assert_eq!(place(856.), (112., 720.));
        assert_eq!(place(700.), (112., 564.));
        assert_eq!(place(561.), (112., 425.));
        assert_eq!(place(560.), (88., 460.));
        assert_eq!(place(360.), (88., 260.));
        assert_eq!(Column::Session.place(px(1000.)), (px(110.), px(780.)));
        assert_eq!(Column::Session.place(px(600.)), (px(0.), px(600.)));
    }

    #[test]
    fn the_size_of_the_sheet_says_where_the_work_stands() {
        let place = |width: f32, height: f32| WorkPlace::of(size(px(width), px(height)));
        assert_eq!(place(1080., 700.), WorkPlace::Beside);
        assert_eq!(place(1600., 1400.), WorkPlace::Beside);
        assert_eq!(place(1079., 1180.), WorkPlace::Over);
        assert_eq!(place(1079., 1179.), WorkPlace::Bubble);
        assert_eq!(place(561., 1180.), WorkPlace::Over);
        assert_eq!(place(560., 1180.), WorkPlace::Bubble);
    }
}

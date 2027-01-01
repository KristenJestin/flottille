//! A card of a subject: its name and a sentence over it, a button at their right, and its lines in
//! it, one setting each, parted by a thin rule.

use gpui_design_system::color::mix;
use gpui_design_system::motion::{HOVER, PANEL};
use gpui_design_system::{
    Icon, ModelChoice, changing, fade, hoverable, icon, palette, presence, space, tipped,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Div, ElementId, Hsla, InteractiveElement, IntoElement, ParentElement, Pixels,
    RenderOnce, Role, SharedString, StatefulInteractiveElement as _, Styled, TestSupportExt as _,
    Transformation, Window, div, px, radians,
};

use crate::a11y::Told as _;
use crate::design::{Scale as _, radius, step};

/// The least height of a line, and of what stands over a card.
const LINE: Pixels = px(54.);
const HEAD: Pixels = px(32.);

pub(crate) fn part(id: &str, name: &str) -> ElementId {
    ElementId::Name(format!("{id}-{name}").into())
}

/// The card `<id>`, its name `<id>-title`, its sentence `<id>-sentence`: each fades to the next one.
#[derive(IntoElement)]
pub(crate) struct SettingsCard {
    id: SharedString,
    title: Option<SharedString>,
    sentence: Option<SharedString>,
    trailing: Option<AnyElement>,
    under: Option<AnyElement>,
    /// Each line, with the id and the presence of one that comes and goes.
    lines: Vec<(Option<(ElementId, bool)>, AnyElement)>,
}

impl SettingsCard {
    pub(crate) fn new(id: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            title: None,
            sentence: None,
            trailing: None,
            under: None,
            lines: Vec::new(),
        }
    }

    pub(crate) fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub(crate) fn sentence(mut self, sentence: impl Into<SharedString>) -> Self {
        self.sentence = Some(sentence.into());
        self
    }

    /// The card's own button, at the right of its name.
    pub(crate) fn trailing(mut self, trailing: impl IntoElement) -> Self {
        self.trailing = Some(trailing.into_any_element());
        self
    }

    /// Between the name and the card: a warning that brings its own space.
    pub(crate) fn under(mut self, under: impl IntoElement) -> Self {
        self.under = Some(under.into_any_element());
        self
    }

    pub(crate) fn line(mut self, line: impl IntoElement) -> Self {
        self.lines.push((None, line.into_any_element()));
        self
    }

    /// A line that unfolds as it comes and folds away as it goes, its rule with it. One line of a
    /// card at least stays.
    pub(crate) fn line_while(
        mut self,
        id: impl Into<ElementId>,
        there: bool,
        line: impl IntoElement,
    ) -> Self {
        self.lines
            .push((Some((id.into(), there)), line.into_any_element()));
        self
    }
}

impl RenderOnce for SettingsCard {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = palette(cx);
        let id = self.id;
        // Nothing over it: the room of a name would part it from what comes before.
        let bare = self.title.is_none() && self.sentence.is_none() && self.trailing.is_none();
        let words = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(step::HAIR)
            .children(self.title.map(|title| {
                let named = part(&id, "title");
                changing(part(&id, "title-change"), title, move |title| {
                    div()
                        .id(named)
                        .role(Role::Heading)
                        .aria_label(title.clone())
                        .aria_level(2)
                        .text_heading()
                        .text_color(p.text)
                        .child(title)
                        .test_support()
                        .into_any_element()
                })
            }))
            .children(self.sentence.map(|sentence| {
                let named = part(&id, "sentence");
                changing(part(&id, "sentence-change"), sentence, move |sentence| {
                    div()
                        .id(named)
                        .reads(sentence.clone())
                        .text_detail()
                        .text_color(p.mute)
                        .child(sentence)
                        .test_support()
                        .into_any_element()
                })
            }));
        // The rule of a line that comes and goes is its own, on the side of the lines that stay.
        let stays = self.lines.iter().position(|(fold, _)| fold.is_none());
        let stays = stays.unwrap_or_default();
        let lines = self.lines.into_iter().enumerate().map(|(n, (fold, line))| {
            let line = div()
                .border_color(p.line)
                .when(n < stays, |d| d.border_b_1())
                .when(n > stays, |d| d.border_t_1())
                .child(line);
            match fold {
                Some((id, there)) => presence(id, there, line).into_any_element(),
                None => line.into_any_element(),
            }
        });
        div()
            .id(id.clone())
            .w_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .min_h(if bare { space::MD } else { HEAD })
                    .pl(space::LG)
                    .pr(space::XS)
                    .when(!bare, |d| d.pb(step::SNUG))
                    .flex()
                    .items_end()
                    .gap(step::WIDE)
                    .child(words)
                    .children(
                        self.trailing
                            .map(|trailing| div().flex_none().child(trailing)),
                    ),
            )
            .children(self.under)
            .child(
                div()
                    .px(space::LG)
                    .py(step::HAIR)
                    .rounded(radius::CARD)
                    .bg(p.card)
                    .flex()
                    .flex_col()
                    .children(lines),
            )
            .test_support()
    }
}

/// A line of a card: what the setting is, what it does in a few words, and its control at the
/// right. Its words are `<id>-name` and `<id>-hint`.
pub(crate) fn setting(
    id: &str,
    name: impl Into<SharedString>,
    hint: Option<SharedString>,
    control: impl IntoElement,
    cx: &App,
) -> Div {
    let p = palette(cx);
    let hint = hint.map(|hint| {
        div()
            .id(part(id, "hint"))
            .reads(hint.clone())
            .text_detail()
            .text_color(p.mute)
            .child(hint)
            .test_support()
            .into_any_element()
    });
    setting_over(id, name, hint, control, cx)
}

/// [`setting`], what is under its name drawn by who has more to say there than words.
pub(crate) fn setting_over(
    id: &str,
    name: impl Into<SharedString>,
    under: impl IntoIterator<Item = AnyElement>,
    control: impl IntoElement,
    cx: &App,
) -> Div {
    let p = palette(cx);
    let name = name.into();
    line()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .id(part(id, "name"))
                        .reads(name.clone())
                        .text_interface()
                        .text_color(p.text)
                        .child(name)
                        .test_support(),
                )
                .children(under),
        )
        .child(div().flex_none().child(control))
}

/// A text of a card as it is read, a few lines of it, its button at its right: `<id>-text`. With
/// none, `none` stands there, fainter. What names it among others of its card, `label`, is before it.
pub(crate) fn told(
    id: &str,
    label: Option<SharedString>,
    text: &str,
    none: &'static str,
    mono: bool,
    button: impl IntoElement,
    cx: &App,
) -> Div {
    let p = palette(cx);
    div()
        .w_full()
        .py(space::MD)
        .flex()
        .items_start()
        .gap(step::WIDE)
        .children(label.map(|label| {
            div()
                .id(part(id, "label"))
                .reads(label.clone())
                .flex_none()
                .min_w(crate::design::HEADER)
                .max_w(crate::design::SELECT)
                .text_detail()
                .text_color(p.mute)
                .child(label)
                .test_support()
        }))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(few_lines(id, text, none, mono, p.text, cx)),
        )
        .child(div().flex_none().child(button))
}

/// A line of a card whose value is a text: a few lines of it under its name ([`told`]).
pub(crate) fn setting_text(
    id: &str,
    name: &'static str,
    text: &str,
    none: &'static str,
    mono: bool,
    button: impl IntoElement,
    cx: &App,
) -> Div {
    let ink = palette(cx).mute;
    let said = few_lines(id, text, none, mono, ink, cx);
    setting_over(id, name, Some(said), button, cx)
}

fn few_lines(
    id: &str,
    text: &str,
    none: &'static str,
    mono: bool,
    ink: Hsla,
    cx: &App,
) -> AnyElement {
    let p = palette(cx);
    let text = text.trim();
    let small = ink != p.text;
    let (said, ink) = match text.is_empty() {
        true => (SharedString::from(none), p.faint),
        false => (SharedString::from(text.to_owned()), ink),
    };
    let named = part(id, "text");
    let mono = mono && !text.is_empty();
    changing(part(id, "text-change"), said, move |said| {
        div()
            .id(named)
            .reads(said.clone())
            .map(|d| match (mono, small) {
                (true, _) => d.mono_code(),
                (false, true) => d.text_detail(),
                (false, false) => d.text_interface(),
            })
            .text_color(ink)
            .line_clamp(TOLD)
            .text_ellipsis()
            .child(said)
            .test_support()
            .into_any_element()
    })
    .into_any_element()
}

/// The lines of a text that are read before "Edit" shows it whole.
const TOLD: usize = 4;

/// A line whose control is a model: its name and a hint at the left, the model at the right.
pub(crate) fn model_line(
    id: &str,
    name: &'static str,
    hint: Option<&'static str>,
    choice: ModelChoice,
    cx: &App,
) -> Div {
    let choice = choice.compact().unlabelled(name);
    setting(id, name, hint.map(SharedString::from), choice, cx)
}

/// The room of a line of a card.
pub(crate) fn line() -> Div {
    div()
        .w_full()
        .min_h(LINE)
        .py(space::SM)
        .flex()
        .items_center()
        .gap(step::WIDE)
}

/// A word in a small ground beside a name, with what it means under the mouse. It fades in and out
/// as it comes and goes.
pub(crate) fn chip(
    id: ElementId,
    word: Option<SharedString>,
    means: impl Into<SharedString>,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let shown = fade(id.clone(), word.is_some(), PANEL, window, cx);
    let word = word.filter(|_| shown > 0.)?;
    let p = palette(cx);
    let drawn = div()
        .id(id)
        .reads(word.clone())
        .flex_none()
        .px(step::TIGHT)
        .rounded(radius::SMALL)
        .bg(p.card2)
        .opacity(shown)
        .text_small()
        .text_color(p.mute)
        .child(word);
    Some(tipped(drawn, means, CHIP, window, cx).into_any_element())
}

/// The height of a [`chip`], which its words under the mouse are hung from.
const CHIP: f32 = 18.;

/// The last line of a card, which unfolds what few need: its name `<id>`, a chevron after it that
/// turns, and `body` under it.
pub(crate) fn folded(
    id: &str,
    title: &'static str,
    open: bool,
    body: impl IntoElement,
    on_toggle: impl Fn(bool, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = palette(cx);
    let turned = fade(part(id, "turned"), open, PANEL, window, cx);
    let focus = window
        .use_keyed_state(part(id, "focus"), cx, |_, cx| {
            cx.focus_handle().tab_stop(true)
        })
        .read(cx)
        .clone();
    let reached = focus.is_focused(window) && window.last_input_was_keyboard();
    let lit = fade(part(id, "lit"), reached, HOVER, window, cx);
    let head = div()
        .id(ElementId::Name(id.to_owned().into()))
        .aria_label(title)
        .aria_expanded(open)
        .cursor_pointer()
        .track_focus(&focus)
        .rounded(radius::CONTROL)
        .presses(move |_, window, cx| on_toggle(!open, window, cx));
    let head = hoverable(head, move |head, over| {
        let over = over.max(lit);
        head.child(
            line()
                .gap(space::SM)
                .child(div().text_heading().text_color(p.text).child(title))
                .child(
                    icon(Icon::Next)
                        .size(space::MD)
                        .text_color(mix(p.faint, p.text, over))
                        .with_transformation(Transformation::rotate(radians(
                            std::f32::consts::FRAC_PI_2 * turned,
                        ))),
                ),
        )
    });
    div()
        .flex()
        .flex_col()
        .child(head)
        .child(presence(
            part(id, "body"),
            open,
            div().pb(space::MD).child(body),
        ))
        .into_any_element()
}

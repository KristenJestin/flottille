//! The rows of a setup's steps, which draw what an agent does with the parts of the kit
//! (`gpui-design-system`).

use std::rc::Rc;

use crate::a11y::Told as _;
use crate::design::Scale as _;
use crate::design::step;
use gpui_design_system::motion::PANEL;
use gpui_design_system::{Type, changed, hoverable, palette, space, tint, tipped_when_cut};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, ElementId, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, SharedString, Styled, TestSupportExt, Window, div, px,
};

type OnClick = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

/// How a step of a setup reads: the one running in the text ink, the ones done muted, the ones
/// to do faint, a failed one in the failure colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepTone {
    Done,
    Now,
    Todo,
    Failed,
}

/// One step of a setup: its mark, what it does (`Run` and `pnpm install`, mono) and its time.
/// 30 px high at least. A step that can be opened fades its hover.
#[derive(IntoElement)]
pub struct StepRow {
    id: ElementId,
    mark: AnyElement,
    verb: SharedString,
    object: Option<SharedString>,
    time: Option<SharedString>,
    /// The time is a count going up: it fades in when it first shows, not at each tick.
    ticking: bool,
    /// The verb is read whole, not glanced at (a path to consent to): it wraps over lines and the
    /// object goes under it, instead of the verb being cut.
    wrapped: bool,
    time_id: ElementId,
    tone: StepTone,
    on_click: Option<OnClick>,
}

impl StepRow {
    /// The row `id`, its time `time_id`.
    pub fn new(
        id: impl Into<ElementId>,
        mark: impl IntoElement,
        verb: impl Into<SharedString>,
        tone: StepTone,
        time_id: impl Into<ElementId>,
    ) -> Self {
        Self {
            id: id.into(),
            mark: mark.into_any_element(),
            verb: verb.into(),
            object: None,
            time: None,
            ticking: false,
            wrapped: false,
            time_id: time_id.into(),
            tone,
            on_click: None,
        }
    }

    pub fn object(mut self, object: impl Into<SharedString>) -> Self {
        self.object = Some(object.into());
        self
    }

    pub fn time(mut self, time: impl Into<SharedString>) -> Self {
        self.time = Some(time.into());
        self
    }

    /// The time is still counting (the step runs): its text changes every tick without fading.
    pub fn ticking(mut self, ticking: bool) -> Self {
        self.ticking = ticking;
        self
    }

    /// The verb wraps over as many lines as it needs, and the object is on the line under it.
    pub fn wrapped(mut self, wrapped: bool) -> Self {
        self.wrapped = wrapped;
        self
    }

    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for StepRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = palette(cx);
        let ink = match self.tone {
            StepTone::Done => p.mute,
            StepTone::Now => p.text,
            StepTone::Todo => p.faint,
            StepTone::Failed => p.fail,
        };
        // Its ink moves when the step's state changes: to do, running, done, failed.
        let ink = tint(self.id.clone(), ink, PANEL, window, cx);
        let said = match &self.object {
            Some(object) => format!("{} {object}", self.verb),
            None => self.verb.to_string(),
        };
        // The time fades in when the step's state brings it (it starts to run, it ends with its
        // duration) and not at each tick: the state of the fade is kept from the row's first
        // frame, with no time yet, so that the first one fades in too.
        let said_time = match (&self.time, self.ticking) {
            (None, _) => SharedString::default(),
            (Some(_), true) => "running".into(),
            (Some(time), false) => time.clone(),
        };
        let faded = changed(&self.time_id, &said_time, window, cx);
        let time = self.time.map(|time| {
            div()
                .id(self.time_id)
                .reads(time.clone())
                .flex_none()
                .mono_small()
                .text_color(p.faint)
                .opacity(faded)
                .child(time)
                .test_support()
        });
        let clickable = self.on_click.is_some();
        let wrapped = self.wrapped;
        let id = self.id.clone();
        let verb = self.verb.clone();
        let mut row = div()
            .id(self.id)
            .reads(SharedString::from(said))
            .min_h(px(30.))
            .px(step::WIDE)
            .when(wrapped, |d| d.py(space::XS))
            .flex()
            .items_center()
            .gap(step::SNUG)
            .ui_text()
            .text_detail()
            .text_color(ink)
            .child(
                div()
                    .size(px(16.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(self.mark),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .when(wrapped, |d| d.flex_col().items_start().gap(step::HAIR))
                    .when(!wrapped, |d| {
                        d.items_baseline()
                            .gap(step::TIGHT)
                            .overflow_hidden()
                            .whitespace_nowrap()
                    })
                    .child(match wrapped {
                        // Whole, over lines: a path has no space, GPUI breaks it where the line ends.
                        true => div()
                            .id(ElementId::Name(format!("{id}-path").into()))
                            .noted(verb)
                            .min_w_0()
                            .max_w_full()
                            .whitespace_normal()
                            .child(self.verb)
                            .test_support()
                            .into_any_element(),
                        false => self.verb.into_any_element(),
                    })
                    .when_some(self.object, |d, object| {
                        d.child(tipped_when_cut(
                            div()
                                .id(ElementId::Name(format!("{id}-object").into()))
                                .noted(object.clone())
                                .min_w_0()
                                .when(wrapped, |d| d.max_w_full())
                                .overflow_hidden()
                                .text_ellipsis()
                                .mono_code()
                                .child(object.clone()),
                            object,
                            window,
                            cx,
                        ))
                    }),
            )
            .children(time);
        if let Some(on_click) = self.on_click {
            row = row
                .cursor_pointer()
                .presses(move |event, window, cx| on_click(event, window, cx));
        }
        hoverable(row, move |d, t| {
            let t = if clickable { t } else { 0.0 };
            d.bg(p.hover.opacity(t))
        })
    }
}

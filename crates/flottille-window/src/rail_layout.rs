//! How the sections of a bot's rail share its height (#2251): every heading is in sight, a section
//! shorter than its share takes its own height and leaves the rest to the others, a longer one
//! scrolls inside. The lists are laid out before their heights are chosen, **in the same frame**:
//! nothing is read from the last one.
//!
//! GPUI draws an element under the ids it was laid out under, so a list laid out first cannot go
//! into its scroll area afterwards: the area holds a space as tall as the list, and the list is
//! drawn where the area is scrolled to, clipped to it, under its bar and its fades.

use gpui_kit::{
    AnyElement, App, AvailableSpace, Bounds, ContentMask, Element, ElementId, GlobalElementId,
    InspectorElementId, IntoElement, LayoutId, Pixels, ScrollHandle, Style, Styled as _, Window,
    div, point, px, relative, size,
};

/// Makes the scroll area of a section, as tall as it is told, around the space of its list.
pub type Area = Box<dyn FnOnce(AnyElement, Pixels) -> AnyElement>;

/// A section: its heading, what is under it, and how far it is unfolded, 0 to 1.
pub struct Section {
    pub heading: AnyElement,
    pub list: AnyElement,
    pub open: f32,
    pub area: Area,
    /// The scroll of `area`.
    pub scroll: ScrollHandle,
}

/// What a section draws under its heading: its list, then its scroll area over it.
pub struct Drawn {
    list: AnyElement,
    area: AnyElement,
    bounds: Bounds<Pixels>,
}

/// The sections, one under the other, `gap` apart, in the height of their parent.
pub struct Sections {
    pub sections: Vec<Section>,
    pub gap: Pixels,
}

/// The height each list is drawn at when they share `room`, from what each would take (`wanted`)
/// and how far it is unfolded: none passes one same height, the greatest that fits. A list that
/// folds gives its room as it goes, so that all move together.
pub fn shares(room: f32, lists: &[(f32, f32)]) -> Vec<f32> {
    let mut order: Vec<usize> = (0..lists.len()).collect();
    order.sort_by(|a, b| lists[*a].0.total_cmp(&lists[*b].0));
    let mut left = room.max(0.);
    let mut open: f32 = lists.iter().map(|(_, open)| open).sum();
    let mut most = f32::INFINITY;
    for at in order {
        let (wanted, unfolded) = lists[at];
        if unfolded <= 0. {
            continue;
        }
        if wanted * open > left {
            most = left / open;
            break;
        }
        left -= wanted * unfolded;
        open -= unfolded;
    }
    lists
        .iter()
        .map(|(wanted, open)| wanted.min(most) * open)
        .collect()
}

/// Lays `element` out at `width`, as tall as it is.
fn natural(element: &mut AnyElement, width: Pixels, window: &mut Window, cx: &mut App) -> Pixels {
    let space = size(AvailableSpace::Definite(width), AvailableSpace::MinContent);
    element.layout_as_root(space, window, cx).height
}

impl Element for Sections {
    type RequestLayoutState = ();
    type PrepaintState = (Vec<AnyElement>, Vec<Drawn>);

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> (Vec<AnyElement>, Vec<Drawn>) {
        let width = bounds.size.width;
        let mut room = bounds.size.height - self.gap * self.sections.len().saturating_sub(1) as f32;
        let mut laid = Vec::new();
        for mut section in self.sections.drain(..) {
            let heading = natural(&mut section.heading, width, window, cx);
            room -= heading;
            // Folded, nothing of it is drawn: nothing of it asks for a frame.
            let list = match section.open > 0. {
                true => natural(&mut section.list, width, window, cx),
                false => px(0.),
            };
            laid.push((section, heading, list));
        }
        let wanted: Vec<(f32, f32)> = laid
            .iter()
            .map(|(section, _, list)| (f32::from(*list), section.open))
            .collect();
        let shares = shares(f32::from(room), &wanted);
        let (mut headings, mut drawn) = (Vec::new(), Vec::new());
        let mut top = bounds.top();
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for ((mut section, heading, list), share) in laid.into_iter().zip(shares) {
                section
                    .heading
                    .prepaint_at(point(bounds.left(), top), window, cx);
                headings.push(section.heading);
                top += heading;
                if section.open > 0. {
                    // A list shown whole keeps its exact height, or it would scroll by a part of a
                    // pixel; another stops on a whole one.
                    let height = match share < f32::from(list) {
                        true => px(share.floor()),
                        false => list,
                    };
                    let space = div().flex_none().w_full().h(list).into_any_element();
                    let mut area = (section.area)(space, height);
                    natural(&mut area, width, window, cx);
                    let at = Bounds::new(point(bounds.left(), top), size(width, height));
                    let measured = |scroll: &ScrollHandle| {
                        (scroll.bounds().size.height, scroll.max_offset().y)
                    };
                    let before = measured(&section.scroll);
                    area.prepaint_at(at.origin, window, cx);
                    // Its bar and its fades were drawn for what it hid before: one more frame, once.
                    if measured(&section.scroll) != before {
                        window.request_animation_frame();
                    }
                    // The area has set how far it is scrolled, within what it now hides.
                    let from = at.origin + section.scroll.offset();
                    window.with_content_mask(Some(ContentMask { bounds: at }), |window| {
                        section.list.prepaint_at(from, window, cx);
                    });
                    drawn.push(Drawn {
                        list: section.list,
                        area,
                        bounds: at,
                    });
                    top += height;
                }
                top += self.gap;
            }
        });
        (headings, drawn)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        (headings, drawn): &mut (Vec<AnyElement>, Vec<Drawn>),
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for heading in headings {
                heading.paint(window, cx);
            }
            for Drawn { list, area, bounds } in drawn {
                let bounds = *bounds;
                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    list.paint(window, cx);
                });
                area.paint(window, cx);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::shares;

    #[test]
    fn a_short_list_leaves_its_room_to_the_others() {
        assert_eq!(shares(400., &[(1000., 1.), (100., 1.)]), [300., 100.]);
        assert_eq!(shares(400., &[(1000., 1.), (900., 1.)]), [200., 200.]);
        assert_eq!(shares(400., &[(120., 1.), (100., 1.)]), [120., 100.]);
        assert_eq!(
            shares(400., &[(1000., 1.), (40., 1.), (900., 1.)]),
            [180., 40., 180.]
        );
        // Folded, it takes nothing; with no room, nobody does.
        assert_eq!(shares(400., &[(1000., 1.), (900., 0.)]), [400., 0.]);
        assert_eq!(shares(-5., &[(1000., 1.), (900., 1.)]), [0., 0.]);
    }

    #[test]
    fn a_list_that_folds_gives_its_room_from_its_first_step() {
        let mut last = [200., 200.];
        for step in 1..=10 {
            let open = 1. - step as f32 / 10.;
            let now = shares(400., &[(1000., open), (900., 1.)]);
            assert!(now[0] < last[0] && now[1] > last[1], "{now:?} {last:?}");
            assert!((now[0] + now[1] - 400.).abs() < 0.01, "{now:?}");
            last = [now[0], now[1]];
        }
    }
}

//! [`Picture`]: a face that does not live, for the options of a form. Its drawing is built once and
//! kept until its look changes; it is a view of its own, which nothing around it draws again.

use std::sync::Arc;

use flottille_face::{Expression, FaceSize, Life, Look, seed_of};
use gpui_kit::{
    AppContext as _, Context, ElementId, Entity, IntoElement, ParentElement, Render, Styled,
    Window, canvas, div, px,
};

use super::{Drawn, paint};

pub(crate) struct Picture {
    #[cfg(feature = "test-support")]
    id: ElementId,
    look: Look,
    side: f32,
    drawn: Arc<Drawn>,
    #[cfg(feature = "test-support")]
    builds: u32,
}

impl Picture {
    /// The face of `look` at rest, `side` px, kept under `id` where it is drawn. With
    /// `test-support` it notes in `seen` what it drew ([`super::seen::note_picture`]).
    pub(crate) fn entity(
        id: ElementId,
        look: Look,
        side: f32,
        window: &mut Window,
        cx: &mut gpui_kit::App,
    ) -> Entity<Self> {
        let key = ElementId::NamedChild(Arc::new(id.clone()), "picture".into());
        // The element's state, as `Face::entity` keeps its view: a keyed state would have the
        // view around drawn again with it.
        window.with_global_id(key, |global, window| {
            window.with_element_state(global, |kept: Option<Entity<Picture>>, _| {
                let picture = match kept {
                    Some(picture) => {
                        let same = {
                            let had = picture.read(cx);
                            had.look == look && had.side == side
                        };
                        if !same {
                            picture.update(cx, |picture, cx| {
                                picture.look = look;
                                picture.side = side;
                                picture.drawn = built(&look, side);
                                #[cfg(feature = "test-support")]
                                {
                                    picture.builds += 1;
                                }
                                cx.notify();
                            });
                        }
                        picture
                    }
                    None => cx.new(|_| Picture {
                        #[cfg(feature = "test-support")]
                        id,
                        look,
                        side,
                        drawn: built(&look, side),
                        #[cfg(feature = "test-support")]
                        builds: 1,
                    }),
                };
                (picture.clone(), picture)
            })
        })
    }
}

/// The frame a face of `look` rests on.
fn built(look: &Look, side: f32) -> Arc<Drawn> {
    let [_, r, g, b] = look.colour.to_be_bytes();
    let rgb = [r, g, b].map(f64::from);
    let size = FaceSize::of_side(side);
    let mut life = Life::new(seed_of("still"), Expression::Awake, look.head, rgb, size);
    life.set_mouth(look.mouth, 0.0, true);
    life.set_style(look.style, 0.0, true);
    let sketch = life.sketch(0.0, true);
    Arc::new(Drawn::of(life.build(&sketch)))
}

impl Render for Picture {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        #[cfg(feature = "test-support")]
        super::seen::note_picture(&self.id, self.look, self.builds);
        let drawn = self.drawn.clone();
        div().flex_none().size(px(self.side)).child(
            canvas(
                |_, _, _| (),
                move |bounds, (), window, _| paint(bounds, &drawn, 1.0, window),
            )
            .size_full(),
        )
    }
}

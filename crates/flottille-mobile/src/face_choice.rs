//! Choosing a bot's face on the phone (`docs/bots.md`, "Choosing a face"): the families, their order
//! and their words, the hat a role suggests, what "Surprise me" gives and keeps. All of it is
//! `flottille-face`'s, as in the window; the app draws rows and grids from it.

use std::hash::{BuildHasher as _, Hasher as _};
use std::sync::{Arc, Mutex};

use flottille_face::{Family, Locked, Look, NOTHING_LEFT, PALETTE, Surprise, hat_of, kept_said};

use crate::face::FaceLook;

/// A family of a face, as its row says it.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FaceFamily {
    /// Its key in a look, and in what is locked.
    pub key: String,
    pub title: String,
    /// What the face has of it, in words; empty when it has none, or one of a later version.
    pub value: String,
}

/// An option of a family.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FaceOption {
    pub name: String,
    pub label: String,
    pub chosen: bool,
    /// The role suggests it: a hat, which comes first.
    pub suggested: bool,
    /// The look with it, and what it is drawn as in its grid.
    pub gives: FaceLook,
    pub drawn: FaceLook,
}

fn family_of(key: &str) -> Option<Family> {
    Family::ALL.into_iter().find(|family| family.key() == key)
}

impl FaceLook {
    /// The name it has of `family`.
    fn of(&mut self, family: Family) -> &mut String {
        match family {
            Family::Top => &mut self.top,
            Family::Head => &mut self.head,
            Family::Colour => &mut self.colour,
            Family::Eyes => &mut self.eyes,
            Family::Mark => &mut self.mark,
            Family::Temper => &mut self.temper,
        }
    }

    fn with(&self, family: Family, name: &str) -> FaceLook {
        let mut look = self.clone();
        name.clone_into(look.of(family));
        look
    }

    /// The option of `family` it has. A face of before says neither its eyes nor what it wears: it
    /// has the first of each, and no temper.
    fn chosen(&self, family: Family, options: &[(&str, &str)]) -> Option<usize> {
        let said = std::mem::take(self.clone().of(family));
        if said.is_empty() && matches!(family, Family::Top | Family::Eyes | Family::Mark) {
            return Some(0);
        }
        options.iter().position(|(name, _)| *name == said)
    }

    /// What the options of `family` are drawn on, as the window's: without what the other grids
    /// put on it, but for the head and the colour, which are seen under it.
    fn ground(&self, family: Family) -> FaceLook {
        let mut look = self.clone();
        look.temper.clear();
        if !matches!(family, Family::Head | Family::Colour) {
            look.top.clear();
            look.mark.clear();
        }
        look
    }
}

/// The families in the order of the form, each with what `look` has of it.
#[uniffi::export]
pub fn face_families(look: &FaceLook) -> Vec<FaceFamily> {
    let families = Family::ALL.into_iter().map(|family| {
        let options = family.options();
        let value = match look.chosen(family, &options) {
            Some(at) => options[at].1,
            None if family == Family::Colour && look.colour.starts_with('#') => "Custom",
            None => "",
        };
        FaceFamily {
            key: family.key().to_owned(),
            title: family.title().to_owned(),
            value: value.to_owned(),
        }
    });
    families.collect()
}

/// The options of the family `key` for `look`, in the order they are drawn: the hat that `role`
/// suggests first.
#[uniffi::export]
pub fn face_options(key: &str, look: &FaceLook, role: &str) -> Vec<FaceOption> {
    let Some(family) = family_of(key) else {
        return Vec::new();
    };
    let hat = hat_of(role).filter(|_| family == Family::Top);
    let options = family.options();
    let (chosen, ground) = (look.chosen(family, &options), look.ground(family));
    let order = family.order(hat).into_iter();
    order
        .map(|at| {
            let (name, label) = options[at];
            FaceOption {
                name: name.to_owned(),
                label: label.to_owned(),
                chosen: chosen == Some(at),
                suggested: hat.is_some_and(|hat| hat.name() == name),
                gives: look.with(family, name),
                drawn: ground.with(family, name),
            }
        })
        .collect()
}

fn locked_of(keys: &[String]) -> Locked {
    let mut locked = Locked::default();
    for family in keys.iter().filter_map(|key| family_of(key)) {
        *family.lock(&mut locked) = true;
    }
    locked
}

/// What "Surprise me" keeps, in words: the families `locked`, by key.
#[uniffi::export]
pub fn face_keeps(locked: Vec<String>) -> String {
    kept_said(locked_of(&locked))
}

/// What is said when a surprise has nothing new to give.
#[uniffi::export]
pub fn face_nothing_left() -> String {
    NOTHING_LEFT.to_owned()
}

/// "Surprise me", for one bot whose face is being chosen: it never gives a look twice.
#[derive(uniffi::Object)]
pub struct FaceSurprise(Mutex<Surprise>);

#[uniffi::export]
impl FaceSurprise {
    #[uniffi::constructor]
    pub fn new() -> Arc<Self> {
        let chance = std::hash::RandomState::new().build_hasher().finish();
        Arc::new(Self(Mutex::new(Surprise::new(chance as u32))))
    }

    /// Another look than `look`, with the families `locked` (by key) and the mouth kept, unlike each
    /// of `others`, the faces of the user's other bots; none when nothing new is left.
    pub fn next(
        &self,
        look: &FaceLook,
        locked: Vec<String>,
        others: Vec<FaceLook>,
        role: &str,
    ) -> Option<FaceLook> {
        let others: Vec<Look> = others.iter().map(FaceLook::drawn).collect();
        let kept = locked_of(&locked);
        let mut surprise = self.0.lock().unwrap();
        let next = surprise.next(&look.drawn(), kept, &others, role)?;
        // What is locked stays as the look says it: a free colour, a name of a later version.
        let mut given = look.clone();
        for family in Family::ALL {
            if locked.iter().any(|key| key == family.key()) {
                continue;
            }
            let name = match family {
                Family::Top => next.style.top.name(),
                Family::Head => next.head.name(),
                Family::Colour => match PALETTE.iter().find(|(_, shade)| *shade == next.colour) {
                    Some((name, _)) => *name,
                    None => continue,
                },
                Family::Eyes => next.style.eyes.name(),
                Family::Mark => next.style.mark.name(),
                Family::Temper => match next.style.temper {
                    Some(temper) => temper.name(),
                    None => continue,
                },
            };
            name.clone_into(given.of(family));
        }
        Some(given)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flottille_face::{Head, Sailor};

    fn ada() -> FaceLook {
        FaceLook {
            head: "dome".into(),
            colour: "#12ab34".into(),
            mouth: true,
            eyes: "iris".into(),
            top: "none".into(),
            mark: "freckles".into(),
            temper: "shy".into(),
        }
    }

    #[test]
    fn the_rows_say_each_family_in_the_windows_words() {
        let said = |look: &FaceLook| -> Vec<(String, String)> {
            let rows = face_families(look).into_iter();
            rows.map(|row| (row.title, row.value)).collect()
        };
        let rows = |values: [&str; 6]| -> Vec<(String, String)> {
            let titles = Family::ALL.map(Family::title).into_iter();
            titles
                .zip(values)
                .map(|(title, value)| (title.to_owned(), value.to_owned()))
                .collect()
        };
        let worn = [
            "Nothing",
            "Dome",
            "Custom",
            "Coloured iris",
            "Freckles",
            "Shy",
        ];
        assert_eq!(said(&ada()), rows(worn));
        // A face of before, and one that wears what this version does not know.
        let before = FaceLook {
            head: "tv".into(),
            colour: "teal".into(),
            ..FaceLook::default()
        };
        assert_eq!(
            said(&before),
            rows(["Nothing", "TV", "Teal", "Round", "Nothing", ""])
        );
        let later = FaceLook {
            top: "halo".into(),
            ..before
        };
        assert_eq!(face_families(&later)[0].value, "");
    }

    #[test]
    fn the_hat_of_the_role_comes_first_and_no_sailor_is_offered() {
        let options = face_options("top", &ada(), "Cook the recipes of the week");
        assert_eq!(
            (options[0].name.as_str(), options[0].suggested),
            ("cook", true)
        );
        assert_eq!(options.iter().filter(|option| option.suggested).count(), 1);
        assert!(!options[0].chosen, "it is never put on by itself");
        assert_eq!(options[0].gives, ada().with(Family::Top, "cook"));
        assert_eq!(options[0].drawn.mark, "", "alone on the face, in its grid");
        for family in Family::ALL {
            let options = face_options(family.key(), &ada(), "Cook");
            assert_eq!(options.len(), family.options().len());
            for sailor in Sailor::ALL {
                let offered = options.iter().any(|option| option.name == sailor.name());
                assert!(!offered, "{} is never offered", sailor.name());
            }
        }
        assert!(face_options("hands", &ada(), "").is_empty());
    }

    #[test]
    fn surprise_me_keeps_what_is_locked_on_the_phone() {
        let surprise = FaceSurprise::new();
        let locked = vec!["head".to_owned(), "colour".to_owned(), "mark".to_owned()];
        let mut look = ada();
        look.mark = "tattoo".into();
        let mut seen = vec![look.clone()];
        for _ in 0..12 {
            look = surprise
                .next(&look, locked.clone(), Vec::new(), "")
                .expect("something new is left");
            assert_eq!(
                (look.head.as_str(), look.colour.as_str(), look.mouth),
                ("dome", "#12ab34", true)
            );
            assert_eq!(look.mark, "tattoo", "a name of a later version too");
            assert!(!seen.contains(&look), "never twice");
            seen.push(look.clone());
        }
        // Everything locked: nothing new is left.
        let all = Family::ALL.map(|family| family.key().to_owned()).to_vec();
        assert_eq!(surprise.next(&ada(), all, Vec::new(), ""), None);
        assert_eq!(
            face_keeps(locked),
            "Keeps what is locked: head, colour, mark."
        );
    }

    #[test]
    fn a_surprise_changes_what_is_open() {
        let surprise = FaceSurprise::new();
        let looks: Vec<FaceLook> = (0..20)
            .map(|_| surprise.next(&ada(), Vec::new(), Vec::new(), "").unwrap())
            .collect();
        assert!(looks.iter().any(|look| look.head != "dome"));
        assert!(looks.iter().all(|look| look.colour != "#12ab34"));
        assert!(
            looks
                .iter()
                .all(|look| Head::ALL.iter().any(|head| head.name() == look.head))
        );
    }
}

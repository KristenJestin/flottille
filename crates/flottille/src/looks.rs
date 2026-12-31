//! A face's look by its names (`docs/bots.md`, "Its look"): the one the command line makes of its
//! flags or of "Surprise me", and the one a bot of before is given once.

use flottille_core::bot::{Bot, FaceStyle, Look as Kept, face_families};
use flottille_face::{
    Head, Kept as Keeps, Look, PALETTE, Part, Shuffle, Temper, Top, hat_for, seed_of,
};
use flottille_window::face::{look_of, style_of};
use serde_json::{Map, Value, json};

// The flags of `bot create` and `bot set` that say what a face has beside its head, its colour and
// its mouth. No doc comment: clap would take it as the command's.
#[derive(clap::Args)]
pub struct Worn {
    /// The eyes of its face, by their name (`flottille bot looks`)
    #[arg(long, conflicts_with_all = ["colour", "icon", "picture"])]
    pub eyes: Option<String>,
    /// What is on its head: something of its own or a hat, or `none`
    #[arg(long, conflicts_with_all = ["colour", "icon", "picture"])]
    pub top: Option<String>,
    /// The mark of its face, or `none`
    #[arg(long, conflicts_with_all = ["colour", "icon", "picture"])]
    pub mark: Option<String>,
    /// Its temper: its habits at rest and at work
    #[arg(long, conflicts_with_all = ["colour", "icon", "picture"])]
    pub temper: Option<String>,
    /// Its hair, or `none`
    #[arg(long, conflicts_with_all = ["colour", "icon", "picture"])]
    pub hair: Option<String>,
    /// The colour of its hair, its beard and its brows
    #[arg(long, conflicts_with_all = ["colour", "icon", "picture"])]
    pub hair_colour: Option<String>,
    /// Its beard, or `none`
    #[arg(long, conflicts_with_all = ["colour", "icon", "picture"])]
    pub beard: Option<String>,
    /// Its glasses, or `none`
    #[arg(long, conflicts_with_all = ["colour", "icon", "picture"])]
    pub glasses: Option<String>,
    /// Its eyebrows, or `none`
    #[arg(long, conflicts_with_all = ["colour", "icon", "picture"])]
    pub brows: Option<String>,
    /// Its lashes, or `none`
    #[arg(long, conflicts_with_all = ["colour", "icon", "picture"])]
    pub lashes: Option<String>,
    /// How far apart its eyes are
    #[arg(long, conflicts_with_all = ["colour", "icon", "picture"])]
    pub spacing: Option<String>,
    /// What it wears under its head, or `none`
    #[arg(long, conflicts_with_all = ["colour", "icon", "picture"])]
    pub outfit: Option<String>,
    /// Another face, unlike your other bots': what the other flags give is kept
    #[arg(long, conflicts_with_all = ["colour", "icon", "picture"])]
    pub surprise: bool,
    /// What a surprise keeps of the face it has, comma-separated: the families of `flottille bot
    /// looks`
    #[arg(long, requires = "surprise", value_delimiter = ',', value_parser = Part::ALL.map(Part::key))]
    pub keep: Vec<String>,
}

impl Worn {
    fn said(&self) -> [(&'static str, &Option<String>); 12] {
        [
            ("eyes", &self.eyes),
            ("top", &self.top),
            ("mark", &self.mark),
            ("temper", &self.temper),
            ("hair", &self.hair),
            ("hair_colour", &self.hair_colour),
            ("beard", &self.beard),
            ("glasses", &self.glasses),
            ("brows", &self.brows),
            ("lashes", &self.lashes),
            ("spacing", &self.spacing),
            ("outfit", &self.outfit),
        ]
    }

    /// Whether none of them is given.
    pub fn is_empty(&self) -> bool {
        !self.surprise && self.said().iter().all(|(_, said)| said.is_none())
    }

    /// The look they make: of the face `given` by `--look`, else of the one the bot `had` (null
    /// for none), unlike the looks of the `others`, for the bot's `role`. `seed` is the chance of a
    /// surprise. For a bot that has a face it says what changes alone: the rest is the bot's, as is
    /// what its face `wore` when its look is another now (null for nothing).
    pub fn look(
        &self,
        given: Option<&Value>,
        had: &Value,
        wore: &Value,
        others: &[Value],
        role: &str,
        seed: u32,
    ) -> Result<Value, String> {
        let mut face = had["face"].as_object().cloned().unwrap_or_default();
        if !self.keep.is_empty() && face.is_empty() && given.is_none() {
            return Err("--keep: it has no face to keep anything of".to_owned());
        }
        let given = given.and_then(|look| look["face"].as_object());
        if let Some(given) = given {
            // No mouth said is no mouth.
            face.remove("mouth");
            face.extend(given.clone());
        }
        for (family, said) in self.said() {
            if let Some(said) = said {
                face.insert(family.to_owned(), said.trim().to_lowercase().into());
            }
        }
        if self.surprise {
            self.surprised(&mut face, given.is_some(), others, role, seed)?;
        }
        if !face.contains_key("head") {
            return Err(
                "--eyes, --top, --mark, --temper and the like are a face's: give it one too, with \
                 --look face:<head>:<colour> or --surprise"
                    .to_owned(),
            );
        }
        // A face given now is a whole one: only a bot of before has no temper.
        if had["face"].is_null() && wore["temper"].is_string() {
            // What is not said comes back: the bot keeps it.
        } else if had["face"].is_null() {
            face.entry("temper")
                .or_insert_with(|| Temper::default().name().into());
        } else {
            face.retain(|family, name| {
                let mut said = self.said().into_iter();
                said.any(|(of, said)| of == family && said.is_some())
                    || given.is_some_and(|given| given.contains_key(family))
                    || had["face"][family.as_str()] != *name
            });
        }
        // One said with its head and its colour is whole: without its mouth it would have none.
        let whole = face.contains_key("head") && face.contains_key("colour");
        if whole && given.is_none() && had["face"]["mouth"] == true {
            face.insert("mouth".to_owned(), true.into());
        }
        Ok(json!({ "face": face }))
    }

    /// Writes in `face` another look, with what is kept or given left as it is.
    fn surprised(
        &self,
        face: &mut Map<String, Value>,
        given: bool,
        others: &[Value],
        role: &str,
        seed: u32,
    ) -> Result<(), String> {
        let said = self.said().into_iter();
        let said = said.filter(|(_, said)| said.is_some());
        let named = said.map(|(family, _)| family);
        let whole = ["head", "colour"].into_iter().filter(|_| given);
        let kept = named
            .chain(whole)
            .chain(self.keep.iter().map(String::as_str));
        let locked = Keeps::these(kept.filter_map(Part::of));
        let base = Value::Object(face.clone());
        let base = drawn(&base).unwrap_or(Look {
            head: Head::Squircle,
            colour: PALETTE[0].1,
            mouth: false,
            style: style_of(&base),
        });
        let others: Vec<Look> = others
            .iter()
            .filter_map(|look| drawn(&look["face"]))
            .collect();
        let next = Shuffle::new(seed)
            .next(&base, locked, &others, role)
            .ok_or("nothing new is left with what is kept: keep less")?;
        for part in Part::ALL.into_iter().filter(|part| !locked.has(*part)) {
            if let Some(at) = part.chosen(&next) {
                face.insert(part.key().to_owned(), part.pieces()[at].into());
            }
        }
        Ok(())
    }
}

/// The `face` of a look as the model draws it: `None` without a head and a colour it knows.
fn drawn(face: &Value) -> Option<Look> {
    let (head, colour) = (face["head"].as_str()?, face["colour"].as_str()?);
    look_of(head, colour, face["mouth"] == true, style_of(face))
}

/// Every family of a face and its names, as `bot looks --json` says them.
pub fn families() -> Value {
    face_families()
        .into_iter()
        .map(|(family, names)| (family.to_owned(), json!(names)))
        .collect::<Map<_, _>>()
        .into()
}

/// The same, a line a family.
pub fn families_text() -> String {
    face_families()
        .into_iter()
        .map(|(family, names)| match family {
            "colour" => format!("{family}: {} or any #rrggbb", names.join(", ")),
            _ => format!("{family}: {}", names.join(", ")),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The face of its own a bot of before is given (`docs/bots.md`, "Its look"): its eyes and its
/// temper drawn from its id, the hat of its role; its head, its colour and its mouth
/// kept. `None` for a face that has a temper, and for any other look.
pub fn of_its_own(bot: &Bot) -> Option<Kept> {
    let style = bot.look.style();
    if style.temper.is_some() {
        return None;
    }
    let look = serde_json::to_value(&bot.look).ok()?;
    let mut base = drawn(&look["face"])?;
    base.style.top = hat_for(&bot.role).unwrap_or(Top::None);
    let free = [Part::Eyes, Part::Temper];
    let kept = Part::ALL.into_iter().filter(|part| !free.contains(part));
    let own = Shuffle::new(seed_of(&bot.id))
        .next(&base, Keeps::these(kept), &[], "")?
        .style;
    let own = FaceStyle {
        eyes: Some(own.eyes.name().to_owned()),
        top: Some(own.top.name().to_owned()),
        mark: None,
        temper: own.temper.map(|temper| temper.name().to_owned()),
        ..FaceStyle::default()
    };
    Some(bot.look.clone().with_style(style.over(&own)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn worn() -> Worn {
        Worn {
            eyes: None,
            top: None,
            mark: None,
            temper: None,
            hair: None,
            hair_colour: None,
            beard: None,
            glasses: None,
            brows: None,
            lashes: None,
            spacing: None,
            outfit: None,
            surprise: true,
            keep: Vec::new(),
        }
    }

    #[test]
    fn a_surprise_keeps_what_is_kept_and_what_is_given() {
        let had = json!({"face": {"head": "egg", "colour": "#12ab34", "mouth": true,
            "eyes": "iris", "top": "halo", "mark": "none", "temper": "shy"}});
        let others = [
            json!({"face": {"head": "dome", "colour": "teal"}}),
            json!({"icon": "key"}),
        ];
        for seed in 0..40 {
            let asked = Worn {
                mark: Some("Whiskers".into()),
                keep: ["colour", "eyes", "top"].map(str::to_owned).to_vec(),
                ..worn()
            };
            let look = asked
                .look(None, &had, &Value::Null, &others, "", seed)
                .unwrap();
            let face = &look["face"];
            // It is not said again: the bot keeps what is not.
            for family in ["colour", "eyes", "top", "mouth"] {
                assert!(face[family].is_null(), "{family}: {look}");
            }
            assert_eq!(face["mark"], "whiskers");
            let changed = asked
                .look(None, &had, &Value::Null, &others, "", seed)
                .unwrap();
            assert_eq!(changed, look, "the same chance, the same face");
        }
    }

    #[test]
    fn what_is_asked_of_a_face_is_said_alone() {
        let had = json!({"face": {"head": "egg", "colour": "teal", "mouth": true,
            "eyes": "iris", "top": "halo", "mark": "none", "temper": "shy"}});
        let asked = Worn {
            top: Some("none".into()),
            surprise: false,
            ..worn()
        };
        let look = asked.look(None, &had, &Value::Null, &[], "", 1).unwrap();
        assert_eq!(look, json!({"face": {"top": "none"}}));
        let given = json!({"face": {"head": "dome", "colour": "red"}});
        let look = asked
            .look(Some(&given), &had, &Value::Null, &[], "", 1)
            .unwrap();
        assert_eq!(
            look,
            json!({"face": {"head": "dome", "colour": "red", "top": "none"}})
        );
        // A surprise that says a head and a colour says the mouth it has.
        for seed in 0..40 {
            let look = worn()
                .look(None, &had, &Value::Null, &[], "", seed)
                .unwrap();
            let face = &look["face"];
            if face["head"].is_string() && face["colour"].is_string() {
                assert_eq!(face["mouth"], true, "{look}");
            }
        }
    }

    #[test]
    fn a_face_given_to_a_bot_that_was_one_leaves_it_what_it_wore() {
        let given = json!({"face": {"head": "egg", "colour": "teal"}});
        let icon = json!({"icon": {"name": "key", "colour": "blue"}});
        let wore = json!({"eyes": "iris", "top": "cook", "mark": "none", "temper": "shy"});
        let plain = Worn {
            surprise: false,
            ..worn()
        };
        let look = plain.look(Some(&given), &icon, &wore, &[], "", 1).unwrap();
        assert_eq!(look, given);
        for never in [Value::Null, json!({})] {
            let look = plain.look(Some(&given), &icon, &never, &[], "", 1).unwrap();
            assert_eq!(look["face"]["temper"], "calm");
        }
    }

    #[test]
    fn a_surprise_for_a_new_bot_says_a_whole_face_the_daemon_takes() {
        for seed in 0..40 {
            let look = worn()
                .look(None, &Value::Null, &Value::Null, &[], "", seed)
                .unwrap();
            let kept: Kept = serde_json::from_value(look.clone()).unwrap();
            assert_eq!(kept.refusal(), None, "{look}");
            for (family, _) in face_families() {
                assert!(look["face"][family].is_string(), "{family}: {look}");
            }
        }
        let keeps = Worn {
            keep: vec!["head".into()],
            ..worn()
        };
        assert!(
            keeps
                .look(None, &Value::Null, &Value::Null, &[], "", 1)
                .is_err()
        );
    }
}

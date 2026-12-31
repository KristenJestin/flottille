//! What the user reads for each part of a bot's face and for each of its pieces.

use crate::face::{Kept, Part};
use crate::sentences::say;

pub fn title(part: Part) -> &'static str {
    match part {
        Part::Top => say!("face.title.top"),
        Part::Head => say!("face.title.head"),
        Part::Colour => say!("face.title.colour"),
        Part::Eyes => say!("face.title.eyes"),
        Part::Spacing => say!("face.title.spacing"),
        Part::Lashes => say!("face.title.lashes"),
        Part::Brows => say!("face.title.brows"),
        Part::Hair => say!("face.title.hair"),
        Part::HairColour => say!("face.title.hair_colour"),
        Part::Mark => say!("face.title.mark"),
        Part::Glasses => say!("face.title.glasses"),
        Part::Beard => say!("face.title.beard"),
        Part::Outfit => say!("face.title.outfit"),
        Part::Temper => say!("face.title.temper"),
    }
}

/// The words of the piece `name` of `part`; nothing for a name it does not have.
pub fn piece(part: Part, name: &str) -> &'static str {
    match (part, name) {
        (Part::Top, "none") => say!("face.top.nothing"),
        (Part::Top, "white-cap") => say!("face.top.white_cap"),
        (Part::Top, "sailor") => say!("face.top.sailor"),
        (Part::Top, "captain") => say!("face.top.captain"),
        (Part::Top, "oilskin-hood") => say!("face.top.oilskin_hood"),
        (Part::Top, "oilskin") => say!("face.top.oilskin"),
        (Part::Top, "builder") => say!("face.top.builder"),
        (Part::Top, "musician") => say!("face.top.musician"),
        (Part::Top, "cook") => say!("face.top.cook"),
        (Part::Top, "banker") => say!("face.top.banker"),
        (Part::Top, "reporter") => say!("face.top.reporter"),
        (Part::Top, "painter") => say!("face.top.painter"),
        (Part::Top, "gardener") => say!("face.top.gardener"),
        (Part::Top, "shopkeeper") => say!("face.top.shopkeeper"),
        (Part::Top, "student") => say!("face.top.student"),
        (Part::Top, "scientist") => say!("face.top.scientist"),
        (Part::Top, "cap") => say!("face.top.cap"),
        (Part::Top, "beanie") => say!("face.top.beanie"),
        (Part::Top, "cat") => say!("face.top.cat"),
        (Part::Top, "bear") => say!("face.top.bear"),
        (Part::Top, "antenna") => say!("face.top.antenna"),
        (Part::Top, "sprout") => say!("face.top.sprout"),
        (Part::Head, "circle") => say!("face.head.circle"),
        (Part::Head, "squircle") => say!("face.head.squircle"),
        (Part::Head, "tv") => say!("face.head.tv"),
        (Part::Head, "eared") => say!("face.head.eared"),
        (Part::Head, "pill") => say!("face.head.pill"),
        (Part::Head, "tall-pill") => say!("face.head.tall_pill"),
        (Part::Head, "dome") => say!("face.head.dome"),
        (Part::Head, "egg") => say!("face.head.egg"),
        (Part::Head, "hexagon") => say!("face.head.hexagon"),
        (Part::Colour, "grey") => say!("face.colour.grey"),
        (Part::Colour, "red") => say!("face.colour.red"),
        (Part::Colour, "orange") => say!("face.colour.orange"),
        (Part::Colour, "yellow") => say!("face.colour.yellow"),
        (Part::Colour, "green") => say!("face.colour.green"),
        (Part::Colour, "teal") => say!("face.colour.teal"),
        (Part::Colour, "blue") => say!("face.colour.blue"),
        (Part::Colour, "purple") => say!("face.colour.purple"),
        (Part::Eyes, "tall") => say!("face.eyes.tall"),
        (Part::Eyes, "round") => say!("face.eyes.round"),
        (Part::Eyes, "calm") => say!("face.eyes.calm"),
        (Part::Eyes, "half") => say!("face.eyes.half"),
        (Part::Eyes, "sleepy") => say!("face.eyes.sleepy"),
        (Part::Spacing, "close") => say!("face.spacing.close"),
        (Part::Spacing, "normal") => say!("face.spacing.normal"),
        (Part::Spacing, "wide") => say!("face.spacing.wide"),
        (Part::Lashes, "none") => say!("face.lashes.nothing"),
        (Part::Lashes, "lashes") => say!("face.lashes.lashes"),
        (Part::Brows, "none") => say!("face.brows.nothing"),
        (Part::Brows, "brows") => say!("face.brows.brows"),
        (Part::Hair, "none") => say!("face.hair.nothing"),
        (Part::Hair, "shaved") => say!("face.hair.shaved"),
        (Part::Hair, "short") => say!("face.hair.short"),
        (Part::Hair, "fringe") => say!("face.hair.fringe"),
        (Part::Hair, "tied-back") => say!("face.hair.tied_back"),
        (Part::Hair, "curls") => say!("face.hair.curls"),
        (Part::HairColour, "black") => say!("face.hair_colour.black"),
        (Part::HairColour, "brown") => say!("face.hair_colour.brown"),
        (Part::HairColour, "red") => say!("face.hair_colour.red"),
        (Part::HairColour, "blond") => say!("face.hair_colour.blond"),
        (Part::HairColour, "grey") => say!("face.hair_colour.grey"),
        (Part::Mark, "none") => say!("face.mark.nothing"),
        (Part::Mark, "whiskers") => say!("face.mark.whiskers"),
        (Part::Mark, "muzzle") => say!("face.mark.muzzle"),
        (Part::Glasses, "none") => say!("face.glasses.nothing"),
        (Part::Glasses, "round") => say!("face.glasses.round"),
        (Part::Glasses, "square") => say!("face.glasses.square"),
        (Part::Beard, "none") => say!("face.beard.nothing"),
        (Part::Beard, "stubble") => say!("face.beard.stubble"),
        (Part::Beard, "short") => say!("face.beard.short"),
        (Part::Outfit, "none") => say!("face.outfit.nothing"),
        (Part::Outfit, "jersey") => say!("face.outfit.jersey"),
        (Part::Outfit, "shirt-and-tie") => say!("face.outfit.shirt_and_tie"),
        (Part::Outfit, "roll-neck") => say!("face.outfit.roll_neck"),
        (Part::Outfit, "neckerchief") => say!("face.outfit.neckerchief"),
        (Part::Outfit, "watch-jacket") => say!("face.outfit.watch_jacket"),
        (Part::Outfit, "apron") => say!("face.outfit.apron"),
        (Part::Outfit, "sailor-jumper") => say!("face.outfit.sailor_jumper"),
        (Part::Temper, "calm") => say!("face.temper.calm"),
        (Part::Temper, "lively") => say!("face.temper.lively"),
        (Part::Temper, "dreamy") => say!("face.temper.dreamy"),
        (Part::Temper, "shy") => say!("face.temper.shy"),
        (Part::Temper, "proud") => say!("face.temper.proud"),
        (Part::Temper, "grumpy") => say!("face.temper.grumpy"),
        (Part::Temper, "gloomy") => say!("face.temper.gloomy"),
        _ => "",
    }
}

/// What the maker says under "Surprise me".
pub fn keeps(kept: Kept) -> String {
    let titles = Part::ALL.into_iter().filter(|part| kept.has(*part));
    let titles: Vec<String> = titles.map(|part| title(part).to_lowercase()).collect();
    match titles.is_empty() {
        true => say!("face.keeps_nothing").to_owned(),
        false => say!("face.keeps", parts = titles.join(", ")),
    }
}

/// What it says when a surprise has nothing new to give.
pub fn nothing_left() -> &'static str {
    say!("face.nothing_left")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_piece_has_its_words() {
        for part in Part::ALL {
            assert!(!title(part).is_empty(), "{part:?}");
            for name in part.pieces() {
                assert!(!piece(part, name).is_empty(), "{part:?}: {name}");
            }
        }
    }
}

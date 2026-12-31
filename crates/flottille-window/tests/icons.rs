//! The window's icons are a closed list of Flottille's own (#2673): 49 drawings in two tones, a file
//! and a licence each, which answer every name the kit asks for too. What the sources name is read
//! by a scan; how a file is drawn, by the renderer GPUI draws it with.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use flottille_window::extensions::icon_named;
use flottille_window::glyphs::{self, Assets, DRAWN, UNDRAWN};
use gpui_design_system::Icon;
use gpui_kit::AssetSource;
use resvg::{tiny_skia, usvg};

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn files(dir: &Path, extension: &str, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files(&path, extension, found);
        } else if path.extension().is_some_and(|ext| ext == extension) {
            found.push(path);
        }
    }
}

fn markup(path: &str) -> String {
    let bytes = Assets.load(path).unwrap();
    let bytes = bytes.unwrap_or_else(|| panic!("{path} is not served"));
    String::from_utf8(bytes.into_owned()).unwrap()
}

/// Each drawing of the list, with its name.
fn drawn() -> impl Iterator<Item = (&'static str, String)> {
    DRAWN
        .iter()
        .map(|(name, _)| (*name, markup(&format!("icons/{name}.svg"))))
}

/// The name of the file an icon of the kit asks for.
fn asked(icon: Icon) -> String {
    let path = icon.path();
    let name = path.strip_prefix("icons/").unwrap();
    name.strip_suffix(".svg").unwrap().to_owned()
}

/// The alpha of each pixel of `svg` drawn on `side` px: GPUI keeps nothing else of a drawing, and
/// paints it in the ink of its element.
fn alphas(svg: &str, side: u32) -> Vec<u8> {
    let tree = usvg::Tree::from_data(svg.as_bytes(), &usvg::Options::default()).unwrap();
    let mut pixmap = tiny_skia::Pixmap::new(side, side).unwrap();
    let scale = side as f32 / tree.size().width();
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    pixmap.pixels().iter().map(|pixel| pixel.alpha()).collect()
}

#[test]
fn the_list_is_closed_and_each_of_its_49_icons_is_a_file() {
    let mut found = Vec::new();
    files(&root().join("assets/icons"), "svg", &mut found);
    let files: BTreeSet<_> = found
        .iter()
        .map(|path| path.file_stem().unwrap().to_str().unwrap())
        .collect();
    let listed: BTreeSet<_> = DRAWN.iter().map(|(name, _)| *name).collect();
    assert_eq!(files, listed);
    assert_eq!(listed.len(), 49, "a new icon is validated first");
}

/// The names of `source` that no file of the list answers: `Icon::Lucide("…")` outside it, or an
/// icon of the kit the list has no drawing for.
fn outside(source: &str) -> Vec<String> {
    let code: String = source
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .flat_map(|line| [line, "\n"])
        .collect();
    let named = code.split("Icon::Lucide(\"").skip(1);
    let mut found: Vec<String> = named
        .map(|rest| rest.split('"').next().unwrap().to_owned())
        .filter(|name| !DRAWN.iter().any(|(drawn, _)| drawn == name))
        .collect();
    for icon in Icon::ALL {
        // A repository is a folder: the book is what a bot knows.
        let undrawn = UNDRAWN.contains(&asked(icon).as_str()) || icon == Icon::Repository;
        let word = format!("{icon:?}");
        let names = |rest: &str| {
            rest.strip_prefix(word.as_str())
                .is_some_and(|after| !after.starts_with(|c: char| c.is_alphanumeric()))
        };
        if undrawn && code.split("Icon::").skip(1).any(names) {
            found.push(word);
        }
    }
    // They ask for a minus, which the list does not hold.
    for stepper in ["Stepper::new", "NumberField::new"] {
        if code.contains(stepper) {
            found.push(stepper.to_owned());
        }
    }
    found
}

#[test]
fn an_icon_outside_the_list_is_found() {
    assert_eq!(outside("icon(Icon::Lucide(\"network\"))"), ["network"]);
    assert_eq!(outside(".leading(Icon::Unlink)"), ["Unlink"]);
    assert_eq!(outside(".leading(Icon::Repository)"), ["Repository"]);
    assert_eq!(outside("Stepper::new(\"days\", 3)"), ["Stepper::new"]);
    assert!(outside("// Icon::Lucide(\"network\")\nicon(Icon::Lucide(\"bot\"))").is_empty());
    assert!(outside(".leading(Icon::Terminal)").is_empty());
}

#[test]
fn an_icon_outside_the_list_is_refused() {
    let mut found = Vec::new();
    files(&root().join("src"), "rs", &mut found);
    let outside: Vec<String> = found
        .iter()
        .flat_map(|path| {
            let names = outside(&fs::read_to_string(path).unwrap());
            names
                .into_iter()
                .map(|name| format!("{}: {name}", path.display()))
        })
        .collect();
    assert!(
        outside.is_empty(),
        "an icon is one of the closed list (`src/glyphs.rs`), a state a mark:\n{}",
        outside.join("\n")
    );
    assert!(Assets.load("icons/network.svg").unwrap().is_none());
}

#[test]
fn an_icon_the_kit_draws_that_the_list_has_no_file_for_is_refused() {
    let listed = Assets.list("").unwrap();
    for icon in Icon::ALL {
        let name = asked(icon);
        let undrawn = UNDRAWN.contains(&name.as_str());
        let served = Assets.load(&icon.path()).unwrap();
        assert_eq!(served.is_none(), undrawn, "{icon:?}, {name}");
        assert_eq!(
            listed.contains(&icon.path()),
            !undrawn,
            "{icon:?} is listed"
        );
        let Some(served) = served else { continue };
        // The kit's own is never served: the drawing is one of ours, turned at most.
        let served = String::from_utf8(served.into_owned()).unwrap();
        let ours = drawn().any(|(_, svg)| {
            let body = svg.split_once("round\">").unwrap().1;
            served.contains(body.trim_end().strip_suffix("</svg>").unwrap().trim_end())
        });
        assert!(ours, "{icon:?} is no drawing of the list: {served}");
    }
}

/// The web took a connection's plug: the name was not in the table, and fell to the last arm.
#[test]
fn a_feature_wears_the_icon_of_what_it_is() {
    for (named, drawing) in [("scan-search", "eye"), ("globe", "globe"), ("plug", "plug")] {
        assert_eq!(asked(icon_named(named)), drawing, "{named}");
    }
}

#[test]
fn a_bot_keeps_the_names_of_its_icons_and_takes_the_new_drawings() {
    let kept: Vec<_> = flottille_window::bots::BOT_ICONS
        .iter()
        .map(|(name, _, icon)| {
            assert!(Assets.load(&icon.path()).unwrap().is_some(), "{name}");
            *name
        })
        .collect();
    assert_eq!(
        kept,
        [
            "terminal", "service", "search", "bell", "key", "branch", "folder", "clock"
        ]
    );
}

#[test]
fn the_second_tone_shows_in_what_gpui_draws() {
    let mut toned = 0;
    for (name, svg) in drawn() {
        for side in [14, 16, 18, 96] {
            let alphas = alphas(&svg, side);
            assert!(
                alphas.iter().any(|alpha| *alpha >= 120),
                "{name} at {side} px: its first tone is drawn"
            );
        }
        // A surface is at 20 % (51 of 255), a stroke at 45 % (115).
        let fills = svg.contains("opacity=\"0.2\"");
        if !fills && !svg.contains("stroke-opacity=\"0.45\"") {
            continue;
        }
        toned += 1;
        let level: u8 = if fills { 51 } else { 115 };
        let count = alphas(&svg, 96)
            .into_iter()
            .filter(|alpha| alpha.abs_diff(level) <= 4)
            .count();
        assert!(count >= 30, "{name}: its second tone, {count} px");
    }
    assert!(toned >= 30, "most have a second tone: {toned}");
}

#[test]
fn an_icon_is_one_picture_on_one_grid() {
    for (name, svg) in drawn() {
        assert_eq!(svg.matches("<svg").count(), 1, "{name}");
        for nested in ["<image", "<use", "<foreignObject", "<symbol", "<pattern"] {
            assert!(!svg.contains(nested), "{name} holds {nested}");
        }
        assert!(svg.contains("viewBox=\"0 0 24 24\""), "{name}: the grid");
        assert!(svg.contains("stroke-width=\"2\""), "{name}: the stroke");
    }
}

#[test]
fn an_icon_is_turned_never_drawn_twice() {
    let (down, up) = (
        markup("icons/chevron-down.svg"),
        markup("icons/chevron-up.svg"),
    );
    assert!(down.contains("rotate(90 12 12)") && up.contains("rotate(-90 12 12)"));
    // Turned, it is still drawn: a chevron that points down is wider than high.
    let alphas = alphas(&down, 24);
    let inked = |at: &dyn Fn(usize) -> usize| -> usize {
        let lit = alphas.iter().enumerate().filter(|(_, alpha)| **alpha > 100);
        lit.map(|(pixel, _)| at(pixel))
            .collect::<BTreeSet<_>>()
            .len()
    };
    let (width, height) = (inked(&|pixel| pixel % 24), inked(&|pixel| pixel / 24));
    assert!(width > height, "{width} by {height}");
}

#[test]
fn a_state_is_a_mark_by_its_shape_never_an_icon() {
    let marks = [glyphs::RUNS, glyphs::RESTS, glyphs::THEM].map(|mark| {
        assert!(mark.path().starts_with("marks/"), "{mark:?}");
        alphas(&markup(&mark.path()), 32)
    });
    assert!(marks[0] != marks[1] && marks[1] != marks[2] && marks[0] != marks[2]);
    assert!(
        marks
            .iter()
            .all(|mark| mark.iter().any(|alpha| *alpha > 200))
    );
    assert!(
        alphas(&markup(&glyphs::BLANK.path()), 32)
            .iter()
            .all(|a| *a == 0)
    );
}

#[test]
fn the_corner_mark_is_the_brand_mark() {
    let brand = root().join("../../assets/brand/mark.svg");
    let brand = fs::read_to_string(brand).unwrap();
    assert_eq!(markup("brand/mark.svg"), brand);
    assert!(
        brand.contains("fill=\"currentColor\""),
        "the ink of the text"
    );
    // The small sail is paler than the tall one: the boat has its two tones at the bar's size.
    let alphas = alphas(&brand, 20);
    assert!(alphas.iter().any(|alpha| *alpha > 240));
    assert!(alphas.iter().any(|alpha| alpha.abs_diff(140) <= 12));
}

#[test]
fn a_mark_of_a_maker_is_a_file_of_ours_in_one_colour() {
    let mut found = Vec::new();
    files(&root().join("assets/brands"), "svg", &mut found);
    assert_eq!(found.len(), flottille_window::brands::BRANDS.len());
    for (key, mark) in flottille_window::brands::BRANDS {
        let svg = markup(&mark.path());
        assert_eq!(svg.matches("fill=\"").count(), 1, "{key}: one colour");
        assert!(svg.contains("fill=\"currentColor\""), "{key}");
        for side in [16, 20] {
            let inked = alphas(&svg, side);
            assert!(inked.iter().any(|alpha| *alpha > 200), "{key} at {side} px");
        }
    }
}

/// A source, its licence (SPDX), the file that holds its text and how that text starts.
const SOURCES: [(&str, &str, &str, &str); 6] = [
    (
        "flottille",
        "AGPL-3.0-only",
        "../../LICENSE",
        "GNU AFFERO GENERAL PUBLIC LICENSE",
    ),
    (
        "keyline-icons",
        "MIT",
        "assets/icons/licences/keyline-icons.txt",
        "MIT License",
    ),
    (
        "lucide",
        "ISC",
        "assets/icons/licences/lucide.txt",
        "ISC License",
    ),
    (
        "lucide-extended",
        "ISC",
        "assets/icons/licences/lucide-extended.txt",
        "ISC License",
    ),
    (
        "simple-icons",
        "CC0-1.0",
        "assets/logos/README.md",
        "# The logos of the forges and the trackers",
    ),
    (
        "lobe-icons",
        "MIT",
        "assets/brands/licences/lobe-icons.txt",
        "MIT License",
    ),
];

#[test]
fn a_licence_for_each_file() {
    let mut found = Vec::new();
    files(&root().join("assets/icons"), "svg", &mut found);
    files(&root().join("assets/marks"), "svg", &mut found);
    files(&root().join("assets/logos"), "svg", &mut found);
    files(&root().join("assets/brands"), "svg", &mut found);
    for path in found {
        let svg = fs::read_to_string(&path).unwrap();
        // `<!-- keyline-icons · MIT -->`, a note after a comma.
        let origin = svg
            .lines()
            .next()
            .and_then(|line| line.strip_prefix("<!-- ")?.split_once(" · "))
            .map(|(source, rest)| (source, rest.split([',', ' ']).next().unwrap()));
        let known = SOURCES
            .iter()
            .any(|(source, licence, ..)| origin == Some((*source, *licence)));
        assert!(known, "{}: {origin:?}", path.display());
    }
    for (source, _, text, start) in SOURCES {
        let text = fs::read_to_string(root().join(text)).unwrap();
        assert!(text.trim_start().starts_with(start), "{source}");
    }
}

#[test]
fn no_drawing_of_the_former_logo_is_left_in_the_repository() {
    let repository = root().join("../..");
    let listed = std::process::Command::new("git")
        .args(["ls-files", "-z"])
        .current_dir(&repository)
        .output()
        .unwrap();
    assert!(listed.status.success(), "{listed:?}");
    // Its first sail, as each language wrote it; put together here, or this file would be found.
    let sail = ["M19 8L19 ", "M19,8L19,", "(19., 8.), (19., "].map(|start| format!("{start}38"));
    let found: Vec<_> = String::from_utf8(listed.stdout)
        .unwrap()
        .split_terminator('\0')
        .filter(|path| {
            fs::read_to_string(repository.join(path))
                .is_ok_and(|text| sail.iter().any(|sail| text.contains(sail.as_str())))
        })
        .map(str::to_owned)
        .collect();
    assert!(found.is_empty(), "the former logo is drawn in {found:?}");
}

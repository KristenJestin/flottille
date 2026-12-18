//! A bot's face on the phone (#2027, `docs/bots.md`, "Its face") is the window's: its heads and its
//! palette are the core's `FACE_HEADS` and `FACE_COLOURS`, in the window's shades, and its numbers
//! the window's model's (`crates/flottille-window/src/face/model.rs`). What the phone draws of them
//! is the app's own tests' (`FaceModelTest`, `BotFaceTest`).

use std::path::Path;

use flottille_core::bot::{FACE_COLOURS, FACE_HEADS};

fn read(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{name}: {error}"))
}

const MODEL: &str = "apps/android/app/src/main/java/org/flottille/app/face/Model.kt";
const SHADES: &str = "apps/android/app/src/main/java/org/flottille/app/MachineMark.kt";

/// The text between `start` and the next line that is `end`, trimmed.
fn block<'a>(text: &'a str, start: &str, end: &str) -> &'a str {
    let from = text.find(start).unwrap_or_else(|| panic!("no {start:?}"));
    let rest = &text[from..];
    let to = rest
        .lines()
        .scan(0, |at, line| {
            let here = *at;
            *at += line.len() + 1;
            Some((here, line))
        })
        .find(|(_, line)| line.trim() == end)
        .map_or(rest.len(), |(at, _)| at);
    &rest[..to]
}

/// The strings quoted first on each line of `text` that holds `marker`.
fn quoted(text: &str, marker: &str) -> Vec<String> {
    text.lines()
        .filter(|line| line.contains(marker))
        .filter_map(|line| line.split('"').nth(1).map(str::to_owned))
        .collect()
}

#[test]
fn the_phones_heads_and_palette_are_the_cores() {
    let model = read(MODEL);
    let heads = quoted(block(&model, "enum class Head(", "}"), "(\"");
    assert_eq!(heads, FACE_HEADS, "the phone's heads, in the core's order");

    let shades = read(SHADES);
    let palette = block(&shades, "private val shades = mapOf(", ")");
    let words = quoted(palette, " to Color(0xFF");
    assert_eq!(words, FACE_COLOURS, "the phone's palette is the core's");

    // In the window's shades (`machines.rs`, `COLOURS`).
    let window = read("crates/flottille-window/src/machines.rs");
    let theirs = block(&window, "pub const COLOURS", "];");
    for line in palette
        .lines()
        .filter(|line| line.contains(" to Color(0xFF"))
    {
        let word = line.split('"').nth(1).unwrap();
        let hex = line
            .split("Color(0xFF")
            .nth(1)
            .unwrap()
            .get(..6)
            .unwrap()
            .to_lowercase();
        assert!(
            theirs
                .lines()
                .any(|line| line.contains(&format!("(\"{word}\""))
                    && line.contains(&format!("0x{hex}"))),
            "{word} is #{hex} in the window too"
        );
    }
}

/// The numeric constants of a source: `const NAME: f64 = 0.5;` (Rust) or `const val NAME = 0.5`
/// (Kotlin), those whose value is a number.
fn constants(text: &str, rust: bool) -> Vec<(String, f64)> {
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            let at = line.find(if rust { "const " } else { "const val " })?;
            let rest = &line[at + if rust { 6 } else { 10 }..];
            let (name, value) = if rust {
                let (name, rest) = rest.split_once(':')?;
                (name, rest.split_once('=')?.1.trim().trim_end_matches(';'))
            } else {
                let (name, value) = rest.split_once('=')?;
                (name, value.trim())
            };
            let name = name.trim();
            (name
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_'))
            .then_some(())?;
            Some((name.to_owned(), value.parse().ok()?))
        })
        .collect()
}

#[test]
fn the_phones_numbers_are_the_windows() {
    let window = read("crates/flottille-window/src/face/model.rs");
    let window = &window[..window.find("#[cfg(test)]").unwrap_or(window.len())];
    let phone = constants(&read(MODEL), false);
    let theirs = constants(window, true);
    assert!(
        theirs.len() > 50,
        "the window's timing, glints and sizes: {theirs:?}"
    );
    for (name, value) in &theirs {
        let ours = phone
            .iter()
            .find(|(ours, _)| ours == name)
            .unwrap_or_else(|| panic!("the phone has no {name}"));
        assert_eq!(ours.1, *value, "{name}");
    }
    // The cross-fade of a new head or colour is the kit's COVER, as the window's.
    let cover = constants(&read(MODEL), false)
        .into_iter()
        .find(|(name, _)| name == "COVER")
        .unwrap();
    let kit = read("apps/android/app/src/main/java/org/flottille/app/ui/Tokens.kt");
    let cover_ms = constants(&kit, false)
        .into_iter()
        .find(|(name, _)| name == "COVER")
        .unwrap();
    assert_eq!(cover.1 * 1000.0, cover_ms.1);
}

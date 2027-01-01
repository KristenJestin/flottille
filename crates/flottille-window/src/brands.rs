//! The marks of the programs an agent runs on and of those who make their models: files of
//! Flottille, in one colour (`assets/brands/`, whose `README.md` says whose they are and under which
//! rules). The kit draws the one it is given and holds none.

use gpui_design_system::Icon;

use crate::glyphs;

macro_rules! brands {
    ($($key:literal,)+) => {
        /// Each mark: its path, and its drawing.
        pub(crate) const FILES: &[(&str, &[u8])] = &[$((
            concat!("brands/", $key, ".svg"),
            include_bytes!(concat!("../assets/brands/", $key, ".svg")),
        ),)+];

        /// Each brand that has a mark, by its key (`flottille_protocol::makers`).
        pub const BRANDS: &[(&str, Icon)] =
            &[$(($key, Icon::Asset(concat!("brands/", $key, ".svg"))),)+];
    };
}

brands![
    "anthropic",
    "claude",
    "codex",
    "deepseek",
    "google",
    "meta",
    "mistral",
    "moonshot",
    "ollama",
    "opencode",
    "qwen",
    "xai",
    "zai",
];

/// The logo of `key`: a forge's, a tracker's, a program's or a maker's.
fn logo(key: &str) -> Option<Icon> {
    match key {
        "github" => Some(glyphs::GITHUB),
        "gitlab" => Some(glyphs::GITLAB),
        "jira" => Some(glyphs::JIRA),
        "bitbucket" => Some(glyphs::BITBUCKET),
        key => mark(key),
    }
}

/// The logo of the service `name`, when one of the words of its name says whose it is. Its address
/// is not read: any host may have a known name in its own.
pub fn of_service(name: &str) -> Option<Icon> {
    let name = name.to_lowercase();
    let mut words = name.split(|c: char| !c.is_ascii_alphanumeric());
    words.find_map(logo)
}

/// The mark of the program or the maker `key`, `None` for one that has none here: it is said by its
/// name alone.
pub fn mark(key: &str) -> Option<Icon> {
    let (_, mark) = BRANDS.iter().find(|(brand, _)| *brand == key)?;
    Some(*mark)
}

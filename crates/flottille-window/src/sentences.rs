//! The window's sentences: every text of ours the user reads is in `locales/en.yml`, by a key that
//! says where it is and what it is for, and said with [`say!`] (`docs/reference/gpui.md`, "The
//! sentences"). None is written in the code of a screen: `tests/sentences.rs` refuses it.
//!
//! `rust-i18n` keeps the file as a table made once, by language. A sentence without a hole is lent
//! by that table: a view drawn again at each change allocates nothing for it, as with a constant.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt::{Display, Write as _};

use rust_i18n::t;

// The file is read by a macro, which does not tell Cargo: named here, a change of it alone builds
// the window again.
const _: &str = include_str!("../locales/en.yml");

/// Says a sentence of the file: `say!("settings.judge.title")`, or with the values of its holes,
/// `say!("settings.providers.not_checked", title = name)`. The key is written whole, never built:
/// the test finds it, and that it has its sentence.
macro_rules! say {
    ($key:literal $(,)?) => {
        $crate::sentences::said($key)
    };
    ($key:literal, $($hole:ident = $value:expr),+ $(,)?) => {
        $crate::sentences::filled(
            $key,
            &[$((stringify!($hole), &$value as &dyn std::fmt::Display)),+],
        )
    };
}

/// [`say!`] for a sentence that changes with a count: `say_count!("settings.sessions.days", days)`
/// says `….one` or `….other`, whose hole `%{count}` is the count. `rust-i18n` has no plural: the
/// form is chosen by [`is_one`].
macro_rules! say_count {
    ($key:literal, $count:expr $(, $hole:ident = $value:expr)* $(,)?) => {{
        let count: u64 = $count;
        let key = if $crate::sentences::is_one(count) {
            concat!($key, ".one")
        } else {
            concat!($key, ".other")
        };
        $crate::sentences::filled(
            key,
            &[
                ("count", &count as &dyn std::fmt::Display),
                $((stringify!($hole), &$value as &dyn std::fmt::Display)),*
            ],
        )
    }};
}

pub(crate) use {say, say_count};

/// The sentence of `key`, in the window's language, or in English when that language has none yet.
/// A key with no sentence says nothing, never the key.
pub fn said(key: &'static str) -> &'static str {
    match t!(key) {
        Cow::Borrowed(sentence) if sentence != key => sentence,
        _ => "",
    }
}

/// The sentence of `key` with a value in each of its holes, `%{name}`. Written here rather than
/// with `t!`, which makes a text of each value first: this one allocates what `format!` does.
pub fn filled(key: &'static str, values: &[(&str, &dyn Display)]) -> String {
    let mut rest = said(key);
    let mut text = String::with_capacity(rest.len() * 2);
    while let Some((before, after)) = rest.split_once("%{") {
        text.push_str(before);
        let (name, after) = after.split_once('}').unwrap_or((after, ""));
        if let Some((_, value)) = values.iter().find(|(hole, _)| *hole == name) {
            let _ = write!(text, "{value}");
        }
        rest = after;
    }
    text.push_str(rest);
    text
}

/// Whether a count takes the form `one`, as English has it. A language that counts otherwise
/// brings its rule here with its file.
pub fn is_one(count: u64) -> bool {
    count == 1
}

/// Every sentence of the English file, by its key: what the tests hold.
pub fn english() -> BTreeMap<String, String> {
    crate::_RUST_I18N_BACKEND
        .messages_for_locale("en")
        .unwrap_or_default()
        .into_iter()
        // The version of the file's shape, which `rust-i18n` lists as a sentence.
        .filter(|(key, _)| key != "_version")
        .map(|(key, sentence)| (key.into_owned(), sentence.into_owned()))
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_count_chooses_its_form() {
        for (count, said) in [(0, "0 days"), (1, "1 day"), (7, "7 days")] {
            assert_eq!(say_count!("settings.sessions.days", count), said);
        }
        let hour = say_count!("settings.compaction.lifetime.hours", 1, title = "Claude");
        assert_eq!(hour, "Claude: an hour");
    }
}

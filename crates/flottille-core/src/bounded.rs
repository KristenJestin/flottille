//! What an answer gives of a value it cannot give whole (#2217): each long text and each long list
//! cut, with how much is left out said in place, until the whole fits the bytes it may take.

use serde_json::{Map, Value, json};

/// The characters of a text and the items of a list a bounded value never goes under: an id, a
/// path or a name stays itself.
const FLOOR: (usize, usize) = (200, 1);

/// What was left out of a value, in all.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cut {
    pub chars: usize,
    pub items: usize,
}

impl Cut {
    /// `{"chars", "items"}`, or `null` when nothing was left out.
    pub fn to_json(self) -> Value {
        match self == Cut::default() {
            true => Value::Null,
            false => json!({"chars": self.chars, "items": self.items}),
        }
    }
}

/// `value` with its texts cut at `chars` characters and its lists at `items` items, both halved
/// until it weighs at most `bytes` as JSON; its keys are cut as its texts, and an object's entries
/// as a list's items. What no such cut brings under `bytes` is the start of it, as text. A value whole under these is given back as it is.
pub fn within(value: &Value, chars: usize, items: usize, bytes: usize) -> (Value, Cut) {
    let (mut chars, mut items) = (chars.max(FLOOR.0), items.max(FLOOR.1));
    loop {
        let mut cut = Cut::default();
        let bounded = walk(value, chars, items, &mut cut);
        if bounded.to_string().len() <= bytes {
            return (bounded, cut);
        }
        if (chars, items) == FLOOR {
            // Its nesting alone is past the room: the start of it as text, never nothing.
            let text = value.to_string();
            let mut cut = Cut::default();
            // Six bytes a character at most once escaped, the mark beside.
            let kept = cut_text(&text, (bytes / 6).saturating_sub(40), &mut cut);
            return (kept.into(), cut);
        }
        (chars, items) = ((chars / 2).max(FLOOR.0), (items / 2).max(FLOOR.1));
    }
}

/// The fields an object keeps at least: those of what Flottille writes itself are all kept.
const FIELDS: usize = 20;

/// `text` up to `chars` characters, then how many more there are, which `cut` counts.
fn cut_text(text: &str, chars: usize, cut: &mut Cut) -> String {
    match text.char_indices().nth(chars) {
        None => text.to_owned(),
        Some((at, _)) => {
            let left = text[at..].chars().count();
            cut.chars += left;
            format!("{}‹+{left} chars›", &text[..at])
        }
    }
}

/// `text` left out whole: how many characters it has, which `cut` counts.
pub fn left_out(text: &str, cut: &mut Cut) -> String {
    cut_text(text, 0, cut)
}

fn walk(value: &Value, chars: usize, items: usize, cut: &mut Cut) -> Value {
    match value {
        Value::String(text) => cut_text(text, chars, cut).into(),
        Value::Array(list) => {
            let mut kept: Vec<Value> = list
                .iter()
                .take(items)
                .map(|item| walk(item, chars, items, cut))
                .collect();
            let left = list.len() - kept.len();
            cut.items += left;
            // A list of sentences says it in its own last line; another kind keeps its shape.
            if left > 0 && list.iter().all(Value::is_string) {
                kept.push(format!("‹+{left} more›").into());
            }
            Value::Array(kept)
        }
        Value::Object(map) => {
            let fields = items.max(FIELDS);
            cut.items += map.len().saturating_sub(fields);
            Value::Object(
                map.iter()
                    .take(fields)
                    .map(|(key, value)| {
                        let key = cut_text(key, chars, cut);
                        (key, walk(value, chars, items, cut))
                    })
                    .collect::<Map<_, _>>(),
            )
        }
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_that_fits_is_given_as_it_is() {
        let value = json!({"path": "a.txt", "says": ["one", "two"], "n": 3});
        assert_eq!(
            within(&value, 8_000, 100, 10_000),
            (value.clone(), Cut::default())
        );
        assert_eq!(Cut::default().to_json(), Value::Null);
    }

    #[test]
    fn a_long_text_and_a_long_list_are_cut_and_say_how_much_is_left_out() {
        let says: Vec<String> = (0..14_285).map(|n| format!("sentence {n}")).collect();
        let value = json!({"says": says, "text": "é".repeat(9_000), "files": vec![json!({}); 150]});
        let (bounded, cut) = within(&value, 8_000, 100, 100_000);
        assert_eq!(bounded["says"].as_array().unwrap().len(), 101);
        assert_eq!(bounded["says"][100], "‹+14185 more›");
        assert!(bounded["text"].as_str().unwrap().ends_with("‹+1000 chars›"));
        assert_eq!(bounded["files"].as_array().unwrap().len(), 100);
        assert_eq!(cut.to_json(), json!({"chars": 1_000, "items": 14_235}));
    }

    #[test]
    fn a_value_is_always_under_its_bytes_whatever_makes_it_large() {
        for value in [
            json!({"text": "\u{1}".repeat(3_000_000)}),
            json!({"list": vec!["x".repeat(400); 20_000]}),
            json!({"lists": vec![vec![vec!["y"; 100]; 100]; 100]}),
            json!({"k".repeat(130_000): "v"}),
            (0..5_000)
                .map(|n| (format!("key-{n}"), json!(n)))
                .collect::<Map<_, _>>()
                .into(),
            (0..60).fold(
                json!("x".repeat(500)),
                |deep, _| json!({"a": deep, "b": "x".repeat(500)}),
            ),
        ] {
            let (bounded, cut) = within(&value, 8_000, 100, 20_000);
            assert!(bounded.to_string().len() <= 20_000);
            assert!(!bounded.is_null());
            assert_ne!(cut, Cut::default());
        }
    }
}

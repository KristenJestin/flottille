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
/// until it weighs at most `bytes` as JSON. A value whole under these is given back as it is.
pub fn within(value: &Value, chars: usize, items: usize, bytes: usize) -> (Value, Cut) {
    let (mut chars, mut items) = (chars.max(FLOOR.0), items.max(FLOOR.1));
    loop {
        let mut cut = Cut::default();
        let bounded = walk(value, chars, items, &mut cut);
        if bounded.to_string().len() <= bytes {
            return (bounded, cut);
        }
        if (chars, items) == FLOOR {
            // Nothing but keys and nesting is left to cut: no answer of ours is made so.
            return (Value::Null, cut);
        }
        (chars, items) = ((chars / 2).max(FLOOR.0), (items / 2).max(FLOOR.1));
    }
}

fn walk(value: &Value, chars: usize, items: usize, cut: &mut Cut) -> Value {
    match value {
        Value::String(text) => match text.char_indices().nth(chars) {
            None => value.clone(),
            Some((at, _)) => {
                let left = text[at..].chars().count();
                cut.chars += left;
                format!("{}‹+{left} chars›", &text[..at]).into()
            }
        },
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
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, value)| (key.clone(), walk(value, chars, items, cut)))
                .collect::<Map<_, _>>(),
        ),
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
        ] {
            let (bounded, cut) = within(&value, 8_000, 100, 20_000);
            assert!(bounded.to_string().len() <= 20_000);
            assert!(!bounded.is_null());
            assert_ne!(cut, Cut::default());
        }
    }
}

//! The condition of what a bot listens to (`docs/bots.md`, "What it listens to"): on one field of an
//! event's data, met or not by the same code on the machine that hears it and on the bot's.

use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::{Number, Value};

/// How many events one wake tells, the last ones: the others are counted.
pub const MOST_TOLD: usize = 5;

/// A condition on one field of an event's data.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Condition {
    /// The field, by its name; one inside another by both, `result.score`.
    pub field: String,
    pub is: Is,
    /// A number or a text.
    pub value: Value,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Is {
    Equal,
    Different,
    Less,
    More,
}

impl Condition {
    /// Why it is no condition to keep.
    pub fn check(&self) -> Result<(), String> {
        let field = &self.field;
        if field.trim() != field || field.is_empty() || field.chars().count() > 100 {
            return Err("a condition names a field of the data, 100 characters at most".into());
        }
        if field.chars().any(char::is_control) {
            return Err("a condition's field is one line".into());
        }
        match (&self.value, self.is) {
            (Value::Number(_), _) => Ok(()),
            (Value::String(text), Is::Equal | Is::Different) => match text.chars().count() {
                0..=200 => Ok(()),
                _ => Err("the text a condition compares with is 200 characters at most".into()),
            },
            (Value::String(_), _) => {
                Err("less and more compare with a number: give value without quotes".into())
            }
            _ => Err("a condition compares with a number or a text".into()),
        }
    }

    /// The field of `data` it looks at, when it is there.
    pub fn field_of<'a>(&self, data: &'a Value) -> Option<&'a Value> {
        data.get(&self.field).or_else(|| {
            self.field
                .split('.')
                .try_fold(data, |inside, name| inside.get(name))
        })
    }

    /// Whether `data` meets it. A field that is missing, or that is not of the type it is compared
    /// with, does not, `different` included.
    pub fn met(&self, data: &Value) -> bool {
        use std::cmp::Ordering;
        let whole = |number: &Number| {
            let signed = number.as_i64().map(i128::from);
            signed.or_else(|| number.as_u64().map(i128::from))
        };
        let order = match (self.field_of(data), &self.value) {
            (Some(Value::Number(found)), Value::Number(value)) => {
                match (whole(found), whole(value)) {
                    // Whole numbers exactly: an identifier may be past what a float tells apart.
                    (Some(found), Some(value)) => Some(found.cmp(&value)),
                    _ => found
                        .as_f64()
                        .zip(value.as_f64())
                        .and_then(|(found, value)| found.partial_cmp(&value)),
                }
            }
            (Some(Value::String(found)), Value::String(value)) => Some(found.cmp(value)),
            _ => None,
        };
        match (order, self.is) {
            (None, _) => false,
            (Some(order), Is::Equal) => order == Ordering::Equal,
            (Some(order), Is::Different) => order != Ordering::Equal,
            (Some(order), Is::Less) => order == Ordering::Less,
            (Some(order), Is::More) => order == Ordering::Greater,
        }
    }
}

impl fmt::Display for Condition {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sign = match self.is {
            Is::Equal => "=",
            Is::Different => "≠",
            Is::Less => "<",
            Is::More => ">",
        };
        write!(f, "{} {sign} {}", self.field, self.value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn condition(field: &str, is: Is, value: Value) -> Condition {
        Condition {
            field: field.into(),
            is,
            value,
        }
    }

    #[test]
    fn a_condition_compares_a_number_or_a_text() {
        let data = json!({"score": 51, "ratio": 0.5, "disk": "home",
            "result": {"errors": 3}, "a.b": 1, "id": 9_007_199_254_740_993_i64, "big": u64::MAX});
        for (field, is, value, met) in [
            ("score", Is::Less, json!(60), true),
            ("score", Is::Less, json!(51), false),
            ("score", Is::More, json!(50.5), true),
            ("score", Is::Equal, json!(51.0), true),
            ("score", Is::Different, json!(51), false),
            ("ratio", Is::More, json!(0), true),
            ("disk", Is::Equal, json!("home"), true),
            ("disk", Is::Different, json!("root"), true),
            ("result.errors", Is::More, json!(2), true),
            ("a.b", Is::Equal, json!(1), true),
            ("id", Is::Equal, json!(9_007_199_254_740_992_i64), false),
            ("big", Is::Equal, json!(u64::MAX), true),
            ("big", Is::Equal, json!(u64::MAX - 1), false),
            ("big", Is::More, json!(u64::MAX - 1), true),
            ("big", Is::More, json!(-1), true),
        ] {
            let condition = condition(field, is, value);
            assert!(condition.check().is_ok(), "{condition}");
            assert_eq!(condition.met(&data), met, "{condition}");
        }
    }

    #[test]
    fn a_missing_field_or_one_of_another_type_does_not_meet_it() {
        for data in [
            json!({}),
            json!(null),
            json!([51]),
            json!("score"),
            json!({"score": "51"}),
            json!({"score": null}),
            json!({"score": true}),
            json!({"score": {"of": 51}}),
        ] {
            for is in [Is::Equal, Is::Different, Is::Less, Is::More] {
                assert!(!condition("score", is, json!(60)).met(&data), "{data}");
            }
        }
    }

    #[test]
    fn a_condition_that_compares_nothing_is_refused() {
        for bad in [
            condition("", Is::Equal, json!(1)),
            condition("score", Is::Less, json!("60")),
            condition("score", Is::Equal, json!(null)),
            condition("score", Is::Equal, json!([1])),
        ] {
            assert!(bad.check().is_err(), "{bad}");
        }
    }
}

//! A ` ```chart ` fence of a reply (#1732): JSON naming bars or lines, read into the kit's chart
//! data. Only bar and line, and nothing beyond
//! `{ "type", "title", "unit", "x": [...], "series": [{ "name", "values": [...] }] }`: anything
//! else says why it cannot be drawn, so the agent learns the format from the reason.

use gpui_design_system::{ChartData, Series};
use serde_json::{Map, Value};

/// The longest source read; longer stays its source and says why.
const LONGEST: usize = 12 * 1024;
/// The most labels along a chart.
const MOST_LABELS: usize = 200;
/// The most series of a line chart: more lines than this cannot be told apart.
const MOST_SERIES: usize = 6;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Type {
    Bar,
    Line,
}

impl Type {
    pub fn name(self) -> &'static str {
        match self {
            Type::Bar => "bar",
            Type::Line => "line",
        }
    }
}

/// A chart block read.
#[derive(Clone, Debug, PartialEq)]
pub struct Chart {
    pub kind: Type,
    pub title: Option<String>,
    pub data: ChartData,
}

fn text(field: &str, value: &Value) -> Result<String, String> {
    match value {
        Value::String(text) => Ok(text.clone()),
        _ => Err(format!("`{field}` is a string")),
    }
}

/// What a value is, said without echoing it whole: a short string as it is, anything else by its
/// JSON kind.
fn kind(value: &Value) -> String {
    match value {
        Value::String(text) if text.chars().count() <= 16 => format!("\"{text}\""),
        Value::String(_) => "a longer string".to_owned(),
        Value::Number(_) => "a number".to_owned(),
        Value::Bool(_) => "true or false".to_owned(),
        Value::Null => "null".to_owned(),
        Value::Array(_) => "a list".to_owned(),
        Value::Object(_) => "an object".to_owned(),
    }
}

/// `count` `what`, plural when it is not one: "1 value", "2 values".
fn counted(count: usize, what: &str) -> String {
    match count {
        1 => format!("1 {what}"),
        _ => format!("{count} {what}s"),
    }
}

/// Reads a chart block, or says why it cannot be drawn.
pub fn read(source: &str) -> Result<Chart, String> {
    if source.len() > LONGEST {
        return Err(format!(
            "it is {} KB, longer than the {} KB a chart is drawn from",
            source.len().div_ceil(1024),
            LONGEST / 1024
        ));
    }
    let value: Value = serde_json::from_str(source).map_err(|error| error.to_string())?;
    let Value::Object(fields) = value else {
        return Err("a chart is a JSON object".to_owned());
    };
    if let Some(unknown) = fields
        .keys()
        .find(|key| !["type", "title", "unit", "x", "series"].contains(&key.as_str()))
    {
        return Err(format!(
            "`{unknown}` is not a field of a chart (type, title, unit, x, series)"
        ));
    }
    let kind = match fields.get("type") {
        Some(Value::String(kind)) if kind == "bar" => Type::Bar,
        Some(Value::String(kind)) if kind == "line" => Type::Line,
        Some(other) => {
            return Err(format!(
                "`type` is \"bar\" or \"line\", not {}",
                kind(other)
            ));
        }
        None => return Err("`type` is missing (\"bar\" or \"line\")".to_owned()),
    };
    let optional = |field: &str, fields: &Map<String, Value>| {
        fields
            .get(field)
            .map(|value| text(field, value))
            .transpose()
    };
    let title = optional("title", &fields)?.filter(|title| !title.trim().is_empty());
    let unit = optional("unit", &fields)?;
    let labels: Vec<String> = match fields.get("x") {
        Some(Value::Array(labels)) if !labels.is_empty() => labels
            .iter()
            .map(|label| match label {
                Value::String(label) => Ok(label.clone()),
                Value::Number(label) => Ok(label.to_string()),
                _ => Err("`x` holds strings or numbers".to_owned()),
            })
            .collect::<Result<_, _>>()?,
        Some(Value::Array(_)) => return Err("`x` is empty".to_owned()),
        Some(_) => return Err("`x` is a list of labels".to_owned()),
        None => return Err("`x` is missing".to_owned()),
    };
    if labels.len() > MOST_LABELS {
        return Err(format!(
            "`x` has {} labels, more than the {MOST_LABELS} a chart draws",
            labels.len()
        ));
    }
    let series = match fields.get("series") {
        Some(Value::Array(series)) if !series.is_empty() => series,
        Some(Value::Array(_)) => return Err("`series` is empty".to_owned()),
        Some(_) => return Err("`series` is a list of { name, values }".to_owned()),
        None => return Err("`series` is missing".to_owned()),
    };
    match kind {
        Type::Bar if series.len() > 1 => {
            return Err(format!(
                "a bar chart draws one series, and this one has {}: draw several as a line chart",
                series.len()
            ));
        }
        Type::Line if series.len() > MOST_SERIES => {
            return Err(format!(
                "a line chart draws {MOST_SERIES} series at most, and this one has {}",
                series.len()
            ));
        }
        _ => {}
    }
    let series = series
        .iter()
        .enumerate()
        .map(|(at, one)| {
            let Value::Object(one) = one else {
                return Err(format!("series {} is an object {{ name, values }}", at + 1));
            };
            if let Some(unknown) = one
                .keys()
                .find(|key| !["name", "values"].contains(&key.as_str()))
            {
                return Err(format!(
                    "`{unknown}` is not a field of a series (name, values)"
                ));
            }
            let name = match one.get("name") {
                Some(name) => text("name", name)?,
                None => format!("Series {}", at + 1),
            };
            let values = match one.get("values") {
                Some(Value::Array(values)) => values
                    .iter()
                    .map(|value| {
                        value
                            .as_f64()
                            .filter(|value| value.is_finite())
                            .ok_or_else(|| format!("the values of \"{name}\" are numbers"))
                    })
                    .collect::<Result<Vec<_>, _>>()?,
                _ => return Err(format!("\"{name}\" has no list of `values`")),
            };
            if values.len() != labels.len() {
                return Err(format!(
                    "\"{name}\" has {} for {} of `x`",
                    counted(values.len(), "value"),
                    counted(labels.len(), "label")
                ));
            }
            Ok(Series::new(name, values))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut data = ChartData::new(labels, series);
    if let Some(unit) = unit {
        data = data.unit(unit);
    }
    Ok(Chart { kind, title, data })
}

#[cfg(test)]
mod tests {
    use super::{Type, read};

    #[test]
    fn a_bar_and_a_line_are_read() {
        let bar = read(r#"{"type":"bar","title":"Builds","unit":"runs","x":["Mon","Tue"],"series":[{"name":"Builds","values":[3,7.5]}]}"#).unwrap();
        assert_eq!(bar.kind, Type::Bar);
        assert_eq!(bar.title.as_deref(), Some("Builds"));
        assert_eq!(bar.data.text(), "\tBuilds (runs)\nMon\t3\nTue\t7.5\n");
        let line = read(r#"{"type":"line","x":[2024,2025],"series":[{"name":"A","values":[1,2]},{"name":"B","values":[3,4]}]}"#).unwrap();
        assert_eq!(line.kind, Type::Line);
        assert_eq!(line.data.text(), "\tA\tB\n2024\t1\t3\n2025\t2\t4\n");
    }

    #[test]
    fn what_cannot_be_drawn_says_why() {
        let why = |source: &str| read(source).unwrap_err();
        assert!(
            why("{ not json").contains("key must be a string"),
            "{}",
            why("{ not json")
        );
        assert_eq!(why("[1, 2]"), "a chart is a JSON object");
        assert_eq!(
            why(r#"{"type":"pie","x":["a"],"series":[{"name":"A","values":[1]}]}"#),
            "`type` is \"bar\" or \"line\", not \"pie\""
        );
        assert_eq!(
            why(r#"{"type":"bar","color":"red","x":["a"],"series":[]}"#),
            "`color` is not a field of a chart (type, title, unit, x, series)"
        );
        assert_eq!(
            why(
                r#"{"type":"bar","x":["a","b"],"series":[{"name":"A","values":[1,2]},{"name":"B","values":[3,4]}]}"#
            ),
            "a bar chart draws one series, and this one has 2: draw several as a line chart"
        );
        assert_eq!(
            why(r#"{"type":"line","x":["a","b"],"series":[{"name":"A","values":[1]}]}"#),
            "\"A\" has 1 value for 2 labels of `x`"
        );
        assert_eq!(
            why(r#"{"type":"line","x":["a"],"series":[{"name":"A","values":["1"]}]}"#),
            "the values of \"A\" are numbers"
        );
        assert_eq!(why(r#"{"type":"line","series":[]}"#), "`x` is missing");
        assert_eq!(
            why(r#"{"type":{"nested":[1,2,3]},"x":["a"],"series":[]}"#),
            "`type` is \"bar\" or \"line\", not an object"
        );
        assert_eq!(
            why(r#"{"type":"a very long kind of chart","x":["a"],"series":[]}"#),
            "`type` is \"bar\" or \"line\", not a longer string"
        );
        assert_eq!(
            why(r#"{"type":"line","x":["a"],"series":[{"name":"A","values":[1,2]}]}"#),
            "\"A\" has 2 values for 1 label of `x`"
        );
        let long = format!(r#"{{"type":"bar","title":"{}"}}"#, "a".repeat(13 * 1024));
        assert!(
            why(&long).contains("longer than the 12 KB"),
            "{}",
            why(&long)
        );
    }
}

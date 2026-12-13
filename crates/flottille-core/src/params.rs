//! A task's parameters (`docs/projects.md`, "Parameters"): typed, bounded values, each of which
//! becomes whole arguments of the task's line, never through a shell. A value is checked against
//! its bounds before anything starts or is asked, so that the task is judged as it is declared,
//! whatever value within them is given.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// One parameter of a task, as the project's file declares it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskParam {
    pub name: String,
    pub kind: ParamKind,
    /// A `string`'s bounds: a regular expression the whole value matches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<String>,
    /// A `choice`'s bounds: the values it takes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<String>,
    /// The value is the Nth argument after the line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<u32>,
    /// The value follows this flag (`--from <value>`); a boolean is the flag alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flag: Option<String>,
    /// It may be left out. A boolean left out is false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub optional: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParamKind {
    String,
    Boolean,
    Choice,
}

impl TaskParam {
    /// Whether a run must give it.
    pub fn required(&self) -> bool {
        self.kind != ParamKind::Boolean && !self.optional
    }

    /// Its bounds and where it goes, in words: `a string matching ^app$, as --from <value>,
    /// optional`.
    pub fn bounds(&self) -> String {
        let mut said = match self.kind {
            ParamKind::String => format!(
                "a string matching {}",
                self.pattern.as_deref().unwrap_or_default()
            ),
            ParamKind::Boolean => "true or false".to_owned(),
            ParamKind::Choice => format!("one of {}", self.values.join(", ")),
        };
        match (&self.flag, self.position, self.kind) {
            (Some(flag), _, ParamKind::Boolean) => said.push_str(&format!(", as {flag}")),
            (Some(flag), _, _) => said.push_str(&format!(", as {flag} <value>")),
            (None, Some(position), _) => said.push_str(&format!(", argument {position}")),
            (None, None, _) => {}
        }
        if self.optional && self.kind != ParamKind::Boolean {
            said.push_str(", optional");
        }
        said
    }

    /// `<name>: <bounds>`.
    pub fn said(&self) -> String {
        format!("{}: {}", self.name, self.bounds())
    }

    /// A value given for it, checked against its bounds: the text it puts on the line, none for a
    /// boolean that is false.
    pub fn value(&self, value: &Value) -> Result<Option<String>, String> {
        let name = &self.name;
        match self.kind {
            ParamKind::Boolean => match value {
                Value::Bool(set) => Ok(set.then(String::new)),
                _ => Err(format!("{name} must be true or false")),
            },
            ParamKind::String => {
                let pattern = self.pattern.as_deref().unwrap_or_default();
                // Before the pattern, whatever it allows: a value is always an argument, never
                // an option of the program (`--mirror`, `--upload-pack=…`), and one line.
                if let Some(text) = value.as_str() {
                    if text.chars().any(char::is_control) {
                        return Err(format!("{name} must not hold a control character"));
                    }
                    if text.starts_with('-') {
                        return Err(format!(
                            "{name} must not start with a dash: a value is never an option of \
                             the program"
                        ));
                    }
                }
                match value.as_str() {
                    Some(text) if anchored(pattern).is_ok_and(|p| p.is_match(text)) => {
                        Ok(Some(text.to_owned()))
                    }
                    _ => Err(format!("{name} must match {pattern}")),
                }
            }
            ParamKind::Choice => match value.as_str() {
                Some(text) if self.values.iter().any(|v| v == text) => Ok(Some(text.to_owned())),
                _ => Err(format!("{name} must be one of {}", self.values.join(", "))),
            },
        }
    }
}

/// The pattern, judged on the whole value.
fn anchored(pattern: &str) -> Result<regex::Regex, regex::Error> {
    regex::Regex::new(&format!("^(?:{pattern})$"))
}

/// What is wrong with the parameters of a task, as `.params…: <what>` to follow `tasks.<name>`.
pub fn check(params: &[TaskParam]) -> Result<(), String> {
    for (at, param) in params.iter().enumerate() {
        let key = format!(".params[{at}]");
        let name = &param.name;
        let valid = name.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
            && name.len() <= 40
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
        if !valid {
            return Err(format!(
                "{key}.name: must be 1 to 40 letters, digits, dashes or underscores, starting \
                 with a letter, not \"{name}\""
            ));
        }
        if params[..at].iter().any(|other| other.name == *name) {
            return Err(format!("{key}.name: another parameter is named {name}"));
        }
        match param.kind {
            ParamKind::String => match &param.pattern {
                None => {
                    return Err(format!(
                        "{key}.pattern: a string parameter needs the pattern its values match"
                    ));
                }
                Some(pattern) => {
                    if let Err(error) = anchored(pattern) {
                        let why = error.to_string();
                        let why = why.lines().last().unwrap_or_default();
                        return Err(format!(
                            "{key}.pattern: {pattern} is not a regular expression ({})",
                            why.strip_prefix("error: ").unwrap_or(why)
                        ));
                    }
                }
            },
            ParamKind::Boolean | ParamKind::Choice if param.pattern.is_some() => {
                return Err(format!("{key}.pattern: only a string parameter has one"));
            }
            _ => {}
        }
        match param.kind {
            ParamKind::Choice if param.values.is_empty() => {
                return Err(format!("{key}.values: a choice needs the values it takes"));
            }
            ParamKind::Choice => {
                for (index, value) in param.values.iter().enumerate() {
                    if value.is_empty() {
                        return Err(format!("{key}.values[{index}]: must not be empty"));
                    }
                    if value.chars().any(char::is_control) {
                        return Err(format!(
                            "{key}.values[{index}]: must not hold a control character"
                        ));
                    }
                    if param.values[..index].contains(value) {
                        return Err(format!("{key}.values[{index}]: {value} is there twice"));
                    }
                }
            }
            _ if !param.values.is_empty() => {
                return Err(format!("{key}.values: only a choice has them"));
            }
            _ => {}
        }
        match (param.kind, &param.flag, param.position) {
            (ParamKind::Boolean, _, Some(_)) | (ParamKind::Boolean, None, _) => {
                return Err(format!(
                    "{key}.flag: a boolean is a flag present or not: give it a flag and no \
                     position"
                ));
            }
            (_, Some(_), Some(_)) | (_, None, None) => {
                return Err(format!("{key}: must hold exactly one of position, flag"));
            }
            (_, None, Some(0)) => {
                return Err(format!("{key}.position: must be at least 1"));
            }
            _ => {}
        }
        if let Some(flag) = &param.flag {
            if flag.len() < 2 || !flag.starts_with('-') || flag.contains(char::is_whitespace) {
                return Err(format!(
                    "{key}.flag: must be one word starting with a dash, like --from, not \"{flag}\""
                ));
            }
            if params[..at]
                .iter()
                .any(|other| other.flag.as_ref() == Some(flag))
            {
                return Err(format!("{key}.flag: another parameter is {flag}"));
            }
        }
    }
    // The values given are the arguments 1 to N after the line, none missing: a required one
    // after an optional one could not be told apart from it.
    let mut positioned: Vec<&TaskParam> = params.iter().filter(|p| p.position.is_some()).collect();
    positioned.sort_by_key(|param| param.position);
    for (at, param) in positioned.iter().enumerate() {
        let position = param.position.unwrap_or_default();
        if position as usize != at + 1 {
            return Err(format!(
                ".params: the positions must be 1 to {} with none twice: {} has {position}",
                positioned.len(),
                param.name
            ));
        }
        if at > 0 && param.required() && !positioned[at - 1].required() {
            return Err(format!(
                ".params: {} is required and comes after {}, which is optional",
                param.name,
                positioned[at - 1].name
            ));
        }
    }
    Ok(())
}

/// The arguments the values `given` put after the line of the task `task`, its positional ones in
/// order, then its flags in the order they are declared; `refused: …` naming the parameter and its
/// bounds for a value outside them, an unknown one, a required one missing, or any value given to
/// a task with none.
pub fn arguments(
    task: &str,
    params: &[TaskParam],
    given: Option<&Map<String, Value>>,
) -> Result<Vec<String>, String> {
    let empty = Map::new();
    let given = given.unwrap_or(&empty);
    if params.is_empty() {
        if given.is_empty() {
            return Ok(Vec::new());
        }
        return Err(format!(
            "refused: task {task} takes no parameters: run it with {{\"task\": \"{task}\"}}"
        ));
    }
    for name in given.keys() {
        if !params.iter().any(|param| param.name == *name) {
            let names: Vec<&str> = params.iter().map(|param| param.name.as_str()).collect();
            return Err(format!(
                "refused: task {task} has no parameter {name}: its parameters are {}",
                names.join(", ")
            ));
        }
    }
    let mut values = Vec::new();
    for param in params {
        let value = match given.get(&param.name) {
            None | Some(Value::Null) if param.required() => {
                return Err(format!(
                    "refused: task {task} needs {} ({})",
                    param.name,
                    param.bounds()
                ));
            }
            None | Some(Value::Null) => None,
            Some(value) => param
                .value(value)
                .map_err(|why| format!("refused: {why}"))?,
        };
        values.push((param, value));
    }
    let mut positioned: Vec<_> = values
        .iter()
        .filter(|(param, _)| param.position.is_some())
        .collect();
    positioned.sort_by_key(|(param, _)| param.position);
    let mut words = Vec::new();
    let mut missing: Option<&str> = None;
    for (param, value) in positioned {
        match (value, missing) {
            (Some(_), Some(before)) => {
                return Err(format!(
                    "refused: {} is argument {} and {before} before it is not given: give \
                     {before} too",
                    param.name,
                    param.position.unwrap_or_default()
                ));
            }
            (Some(value), None) => words.push(value.clone()),
            (None, _) => missing = missing.or(Some(&param.name)),
        }
    }
    for (param, value) in &values {
        if let (Some(flag), Some(value)) = (&param.flag, value) {
            words.push(flag.clone());
            if param.kind != ParamKind::Boolean {
                words.push(value.clone());
            }
        }
    }
    Ok(words)
}

/// The line with the arguments its parameters put after it, as it is shown: an argument that
/// holds a space or a quote quoted, as the line would be written to give it whole.
pub fn shown(line: &str, args: &[String]) -> String {
    let mut shown = line.to_owned();
    for arg in args {
        shown.push(' ');
        match arg.contains(|c: char| c.is_whitespace() || c == '\'' || c == '"') || arg.is_empty() {
            true if !arg.contains('\'') => shown.push_str(&format!("'{arg}'")),
            true => shown.push_str(&format!("\"{arg}\"")),
            false => shown.push_str(arg),
        }
    }
    shown
}

/// The values of an example run of a task with these parameters, for an agent: each required
/// parameter given and, without one, the first.
pub fn example(params: &[TaskParam]) -> Map<String, Value> {
    let mut given = Map::new();
    let wanted: Vec<&TaskParam> = match params.iter().any(TaskParam::required) {
        true => params.iter().filter(|param| param.required()).collect(),
        false => params.iter().take(1).collect(),
    };
    for param in wanted {
        let value = match param.kind {
            ParamKind::Boolean => Value::Bool(true),
            ParamKind::Choice => param.values.first().cloned().unwrap_or_default().into(),
            ParamKind::String => "…".into(),
        };
        given.insert(param.name.clone(), value);
    }
    given
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn db_own() -> Vec<TaskParam> {
        serde_json::from_value(json!([
            {"name": "name", "kind": "string", "pattern": "^[a-z0-9-]{1,40}$", "position": 1, "optional": true},
            {"name": "from", "kind": "string", "pattern": "^app(-[a-z0-9-]+)?$", "flag": "--from", "optional": true},
            {"name": "no_seed", "kind": "boolean", "flag": "--no-seed"},
        ]))
        .unwrap()
    }

    fn args(params: &[TaskParam], given: Value) -> Result<Vec<String>, String> {
        arguments("db-own", params, given.as_object())
    }

    #[test]
    fn the_issue_s_example_is_a_valid_declaration() {
        assert_eq!(check(&db_own()), Ok(()));
    }

    #[test]
    fn each_value_becomes_whole_arguments() {
        let params = db_own();
        assert_eq!(args(&params, json!({})), Ok(vec![]));
        assert_eq!(
            args(&params, json!({"from": "app"})),
            Ok(vec!["--from".into(), "app".into()])
        );
        assert_eq!(
            args(&params, json!({"no_seed": true})),
            Ok(vec!["--no-seed".into()])
        );
        assert_eq!(args(&params, json!({"no_seed": false})), Ok(vec![]));
        assert_eq!(
            args(
                &params,
                json!({"no_seed": true, "from": "app-x", "name": "login"})
            ),
            Ok(vec![
                "login".into(),
                "--from".into(),
                "app-x".into(),
                "--no-seed".into()
            ])
        );
    }

    #[test]
    fn a_pattern_is_judged_on_the_whole_value() {
        let params: Vec<TaskParam> = serde_json::from_value(
            json!([{"name": "n", "kind": "string", "pattern": "[a-z]+", "position": 1}]),
        )
        .unwrap();
        assert_eq!(args(&params, json!({"n": "abc"})), Ok(vec!["abc".into()]));
        assert_eq!(
            args(&params, json!({"n": "abc; rm -rf ~"})),
            Err("refused: n must match [a-z]+".into())
        );
    }

    #[test]
    fn a_value_outside_its_bounds_unknown_or_missing_is_refused_naming_it() {
        let params = db_own();
        assert_eq!(
            args(&params, json!({"from": "prod"})),
            Err("refused: from must match ^app(-[a-z0-9-]+)?$".into())
        );
        assert_eq!(
            args(&params, json!({"seed": true})),
            Err("refused: task db-own has no parameter seed: its parameters are name, from, no_seed".into())
        );
        assert_eq!(
            arguments("plain", &[], json!({"x": 1}).as_object()),
            Err(
                "refused: task plain takes no parameters: run it with {\"task\": \"plain\"}".into()
            )
        );
        let required: Vec<TaskParam> = serde_json::from_value(
            json!([{"name": "scenario", "kind": "choice", "values": ["login", "checkout"], "flag": "--scenario"}]),
        )
        .unwrap();
        assert_eq!(
            arguments("e2e", &required, None),
            Err(
                "refused: task e2e needs scenario (one of login, checkout, as --scenario <value>)"
                    .into()
            )
        );
        assert_eq!(
            arguments("e2e", &required, json!({"scenario": "signup"}).as_object()),
            Err("refused: scenario must be one of login, checkout".into())
        );
    }

    #[test]
    fn a_string_value_starting_with_a_dash_is_refused_positional_or_flagged() {
        let params: Vec<TaskParam> = serde_json::from_value(json!([
            {"name": "branch", "kind": "string", "pattern": ".+", "position": 1},
            {"name": "from", "kind": "string", "pattern": ".+", "flag": "--from", "optional": true},
        ]))
        .unwrap();
        for given in [
            json!({"branch": "--mirror"}),
            json!({"branch": "-f"}),
            json!({"branch": "main", "from": "--upload-pack=evil"}),
        ] {
            let error = args(&params, given.clone()).unwrap_err();
            assert!(
                error.contains("must not start with a dash"),
                "{given}: {error}"
            );
        }
    }

    #[test]
    fn a_choice_s_own_value_may_start_with_a_dash() {
        let params: Vec<TaskParam> = serde_json::from_value(json!([
            {"name": "mode", "kind": "choice", "values": ["--fast", "--full"], "position": 1},
        ]))
        .unwrap();
        assert_eq!(
            args(&params, json!({"mode": "--fast"})),
            Ok(vec!["--fast".into()])
        );
    }

    #[test]
    fn a_value_holding_a_control_character_is_refused() {
        let params: Vec<TaskParam> = serde_json::from_value(
            json!([{"name": "name", "kind": "string", "pattern": "(?s).+", "position": 1}]),
        )
        .unwrap();
        for value in ["app\nrm", "app\rx", "app\u{0}x", "a\tb"] {
            let error = args(&params, json!({"name": value})).unwrap_err();
            assert!(error.contains("control character"), "{value:?}: {error}");
        }
        let choice: Vec<TaskParam> = serde_json::from_value(
            json!([{"name": "x", "kind": "choice", "values": ["a\nb"], "position": 1}]),
        )
        .unwrap();
        assert!(check(&choice).unwrap_err().contains("control character"));
    }

    #[test]
    fn a_positional_value_after_one_left_out_is_refused() {
        let params: Vec<TaskParam> = serde_json::from_value(json!([
            {"name": "a", "kind": "string", "pattern": ".+", "position": 1, "optional": true},
            {"name": "b", "kind": "string", "pattern": ".+", "position": 2, "optional": true},
        ]))
        .unwrap();
        assert!(
            args(&params, json!({"b": "x"}))
                .unwrap_err()
                .contains("give a too")
        );
    }

    #[test]
    fn a_declaration_out_of_bounds_is_refused_naming_its_key() {
        for (params, said) in [
            (
                json!([{"name": "x", "kind": "string", "position": 1}]),
                ".params[0].pattern",
            ),
            (
                json!([{"name": "x", "kind": "string", "pattern": "(", "position": 1}]),
                ".params[0].pattern",
            ),
            (
                json!([{"name": "x", "kind": "choice", "values": [], "flag": "--x"}]),
                ".params[0].values",
            ),
            (
                json!([{"name": "x", "kind": "boolean", "position": 1}]),
                ".params[0].flag",
            ),
            (
                json!([{"name": "x", "kind": "string", "pattern": "a", "position": 1, "flag": "--x"}]),
                "exactly one of",
            ),
            (
                json!([{"name": "x", "kind": "string", "pattern": "a", "flag": "x"}]),
                ".params[0].flag",
            ),
            (
                json!([{"name": "x", "kind": "string", "pattern": "a", "position": 2}]),
                "positions",
            ),
            (
                json!([{"name": "x", "kind": "boolean", "flag": "--x"}, {"name": "x", "kind": "boolean", "flag": "--y"}]),
                ".params[1].name",
            ),
            (
                json!([
                    {"name": "a", "kind": "string", "pattern": "a", "position": 1, "optional": true},
                    {"name": "b", "kind": "string", "pattern": "a", "position": 2},
                ]),
                "b is required and comes after a",
            ),
        ] {
            let params: Vec<TaskParam> = serde_json::from_value(params.clone()).unwrap();
            let error = check(&params).unwrap_err();
            assert!(error.contains(said), "{params:?}: {error}");
        }
    }

    #[test]
    fn the_bounds_are_said_with_where_the_value_goes() {
        let said: Vec<String> = db_own().iter().map(TaskParam::said).collect();
        assert_eq!(
            said,
            [
                "name: a string matching ^[a-z0-9-]{1,40}$, argument 1, optional",
                "from: a string matching ^app(-[a-z0-9-]+)?$, as --from <value>, optional",
                "no_seed: true or false, as --no-seed",
            ]
        );
    }
}

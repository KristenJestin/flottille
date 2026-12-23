//! A write that is done and never answered (#2354, `docs/forges.md`, "A write cut off"), for the
//! fake `gh`, `bkt` and `acli` alike: the script's `cut` gives, by the first words of a call, what
//! the forge or the tracker holds from then on, `{"pr create": {"pulls": {"acme/app": {…}}}}`. It
//! is laid over the script (an object into the one it has, anything else in its place; `{}` for a
//! write that changed nothing), then the fake says nothing until it is killed, a minute at most.
//! `gateway` says the same of a write whose answer a gateway lost: the fake ends with 1 at once,
//! saying `HTTP 504: 504 Gateway Timeout`. `half` says it of a command of several requests that is
//! refused after the first of them: it ends with 1, saying `HTTP 422: Unprocessable Entity`.
//! `"$now"` in them is the time of the call (`2026-12-23T09:00:00Z`), `"$now_jira"` the same as Jira
//! writes it and `"$now_ms"` in milliseconds since the epoch.

use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

/// Does the write `args` and never comes back, when the script says it is cut, or ends as one whose
/// answer was lost.
pub fn cut(dir: &Path, script: &Value, args: &[String]) {
    let said = args.join(" ");
    let of = |key: &str| {
        script[key]
            .as_object()
            .into_iter()
            .flatten()
            .find(|(call, _)| said.starts_with(call.as_str()))
            .map(|(_, held)| held)
    };
    let said = [
        ("cut", None),
        ("gateway", Some("HTTP 504: 504 Gateway Timeout")),
        ("half", Some("HTTP 422: Unprocessable Entity")),
    ]
    .into_iter()
    .find_map(|(key, said)| Some((of(key)?, said)));
    let Some((held, said)) = said else {
        return;
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("a clock after 1970");
    let mut changed = script.clone();
    laid(&mut changed, held, now);
    // Whole or not at all: another call may read the script now.
    let beside = dir.join("script.json.new");
    std::fs::write(&beside, changed.to_string()).expect("the script");
    std::fs::rename(&beside, dir.join("script.json")).expect("the script");
    if let Some(said) = said {
        eprintln!("{said}");
        std::process::exit(1);
    }
    std::thread::sleep(Duration::from_secs(60));
    std::process::exit(1);
}

fn laid(on: &mut Value, over: &Value, now: Duration) {
    match (on, over) {
        (Value::Object(on), Value::Object(over)) => {
            for (key, value) in over {
                laid(on.entry(key).or_insert(Value::Null), value, now);
            }
        }
        (on, over) => *on = timed(over, now),
    }
}

/// `value` with the time of the call where it asks for it.
fn timed(value: &Value, now: Duration) -> Value {
    match value {
        Value::String(text) => match text.as_str() {
            "$now" => json!(format!("{}Z", written(now))),
            "$now_jira" => json!(format!("{}.000+0000", written(now))),
            "$now_ms" => json!(now.as_millis() as u64),
            _ => value.clone(),
        },
        Value::Array(values) => values.iter().map(|value| timed(value, now)).collect(),
        Value::Object(fields) => fields
            .iter()
            .map(|(key, value)| (key.clone(), timed(value, now)))
            .collect::<serde_json::Map<_, _>>()
            .into(),
        _ => value.clone(),
    }
}

/// `2026-12-23T09:00:00`, in UTC.
fn written(now: Duration) -> String {
    let seconds = now.as_secs();
    // Howard Hinnant's `civil_from_days`, for a day after 1970.
    let z = seconds / 86_400 + 719_468;
    let (era, doe) = (z / 146_097, z % 146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    let clock = seconds % 86_400;
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}",
        clock / 3600,
        clock / 60 % 60,
        clock % 60
    )
}

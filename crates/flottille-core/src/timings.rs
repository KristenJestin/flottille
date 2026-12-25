//! The timings of Developer mode (`docs/developer.md`, "Timings"): one JSON line per measured step,
//! appended by the daemon and the window to `timings.jsonl` of the state folder, and the summary
//! that says where the time goes. A line holds names, counts, sizes and durations, never a text of
//! the user's: it is made to be sent back.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::OpenOptions;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

use serde_json::{Map, Value, json};

use crate::store::now_ms;

/// Past this size the file is moved aside, to `timings.jsonl.1`, and a new one begun.
pub const LIMIT: u64 = 5 * 1024 * 1024;

/// `<state>/timings.jsonl`.
pub fn file(state: &Path) -> PathBuf {
    state.join("timings.jsonl")
}

/// The window's own file beside the daemon's `file`: each writer moves only its own file aside.
pub fn window_file(file: &Path) -> PathBuf {
    file.with_file_name("timings-window.jsonl")
}

fn previous(file: &Path) -> PathBuf {
    file.with_extension("jsonl.1")
}

/// A duration in milliseconds, to the tenth.
pub fn ms(duration: Duration) -> f64 {
    (duration.as_secs_f64() * 10_000.0).round() / 10.0
}

/// Appends lines to a file from a thread of its own: the caller formats a line and goes on,
/// never waiting on the disk. Lines sent together are written in one append.
#[derive(Default)]
pub struct Writer {
    open: Mutex<Option<(PathBuf, Sender<String>)>>,
}

impl Writer {
    /// Appends `fields`, with `at` and `kind` first, to `file`.
    pub fn line(&self, file: &Path, kind: &str, fields: Value) {
        let mut line = Map::new();
        line.insert("at".into(), now_ms().into());
        line.insert("kind".into(), kind.into());
        if let Value::Object(fields) = fields {
            line.extend(fields);
        }
        let mut text = Value::Object(line).to_string();
        text.push('\n');
        let mut open = self.open.lock().unwrap_or_else(|e| e.into_inner());
        if open.as_ref().is_none_or(|(at, _)| at != file) {
            let (sender, lines) = channel::<String>();
            let to = file.to_owned();
            let started = std::thread::Builder::new()
                .name("flottille-timings".into())
                .spawn(move || {
                    while let Ok(mut batch) = lines.recv() {
                        while let Ok(more) = lines.try_recv() {
                            batch.push_str(&more);
                        }
                        if let Err(error) = append(&to, LIMIT, batch.as_bytes()) {
                            eprintln!("flottille: the timings {}: {error}", to.display());
                        }
                    }
                });
            if started.is_err() {
                return;
            }
            *open = Some((file.to_owned(), sender));
        }
        if let Some((_, sender)) = open.as_ref() {
            let _ = sender.send(text);
        }
    }
}

/// Opened for each batch: the daemon and the window both append, and either may have moved the
/// file aside meanwhile.
fn append(file: &Path, limit: u64, text: &[u8]) -> std::io::Result<()> {
    let size = std::fs::metadata(file).map_or(0, |m| m.len());
    if size > 0 && size + text.len() as u64 > limit {
        std::fs::rename(file, previous(file))?;
    }
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(file)?
        .write_all(text)
}

/// The lines of the file and of the one moved aside before it, the older first; a line that is
/// not JSON is left out.
pub fn read(file: &Path) -> Vec<Value> {
    [previous(file), file.to_owned()]
        .iter()
        .filter_map(|path| std::fs::read_to_string(path).ok())
        .flat_map(|text| {
            text.lines()
                .filter_map(|line| serde_json::from_str::<Value>(line).ok())
                .collect::<Vec<_>>()
        })
        .collect()
}

fn f(line: &Value, key: &str) -> f64 {
    num(&line[key])
}

fn num(value: &Value) -> f64 {
    value.as_f64().unwrap_or(0.0)
}

fn tenth(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

/// `count`, `p50_ms`, `p95_ms`, `max_ms` of `values`.
fn spread(mut values: Vec<f64>) -> Map<String, Value> {
    values.sort_by(f64::total_cmp);
    let rank = |p: f64| {
        let at = ((p * values.len() as f64).ceil() as usize).clamp(1, values.len()) - 1;
        tenth(values[at])
    };
    let mut map = Map::new();
    map.insert("count".into(), values.len().into());
    map.insert("p50_ms".into(), rank(0.5).into());
    map.insert("p95_ms".into(), rank(0.95).into());
    map.insert("max_ms".into(), tenth(values[values.len() - 1]).into());
    map
}

/// The parts of a request's time, as the summary names them.
const PARTS: [(&str, &str); 4] = [
    ("lock_wait_ms", "waiting for the lock"),
    ("store_ms", "in the store"),
    ("machine_ms", "waiting on another machine"),
    ("forge_ms", "waiting on a forge"),
];

/// The summary of `lines` written at `since` (milliseconds since the Unix epoch) or later: the
/// slowest actions and methods, the lock and the store, and the sentence that says where the time
/// goes (`where`, `null` with nothing to say).
pub fn summary(lines: &[Value], since: Option<u64>) -> Value {
    let lines: Vec<&Value> = lines
        .iter()
        .filter(|line| since.is_none_or(|since| line["at"].as_u64().unwrap_or(0) >= since))
        .collect();
    let of = |kind: &'static str| lines.iter().filter(move |line| line["kind"] == kind);

    let mut actions: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    for line in of("action") {
        if let Some(action) = line["action"].as_str() {
            actions
                .entry(action.to_owned())
                .or_default()
                .push(f(line, "first_frame_ms"));
        }
    }
    let mut actions: Vec<Map<String, Value>> = actions
        .into_iter()
        .map(|(action, values)| {
            let mut map = Map::new();
            map.insert("action".into(), action.into());
            map.extend(spread(values));
            map
        })
        .collect();
    actions.sort_by(|a, b| num(&b["p95_ms"]).total_cmp(&num(&a["p95_ms"])));

    let mut methods: BTreeMap<String, Vec<&Value>> = BTreeMap::new();
    for line in of("request") {
        if let Some(method) = line["method"].as_str() {
            methods.entry(method.to_owned()).or_default().push(line);
        }
    }
    let sum = |lines: &[&Value], key: &str| tenth(lines.iter().map(|l| f(l, key)).sum::<f64>());
    let mut methods: Vec<Map<String, Value>> = methods
        .iter()
        .map(|(method, lines)| {
            let mut map = Map::new();
            map.insert("method".into(), method.clone().into());
            map.extend(spread(lines.iter().map(|l| f(l, "total_ms")).collect()));
            map.insert("total_ms".into(), sum(lines, "total_ms").into());
            for (part, _) in PARTS {
                map.insert(part.into(), sum(lines, part).into());
            }
            map
        })
        .collect();
    methods.sort_by(|a, b| num(&b["total_ms"]).total_cmp(&num(&a["total_ms"])));

    let requests: Vec<&Value> = of("request").copied().collect();
    let mut frames: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    for line in of("slow_frame") {
        if let Some(view) = line["view"].as_str() {
            frames
                .entry(view.to_owned())
                .or_default()
                .push(f(line, "ms"));
        }
    }
    let frames: Vec<Map<String, Value>> = frames
        .into_iter()
        .map(|(view, values)| {
            let mut map = Map::new();
            map.insert("view".into(), view.into());
            map.extend(spread(values));
            map
        })
        .collect();
    // What the window draws while nobody asks anything of it: the last line says it.
    let drawn = of("frames").next_back().map(|line| {
        let seconds = f(line, "over_ms") / 1000.0;
        let mut map = Map::new();
        map.insert(
            "a_second".into(),
            tenth(f(line, "frames") / seconds.max(0.001)).into(),
        );
        for part in [
            "draw_ms",
            "layout_ms",
            "prepaint_ms",
            "paint_ms",
            "present_ms",
        ] {
            map.insert(part.into(), line[part].clone());
        }
        map.insert("built".into(), line["built"].clone());
        map.insert("ticks".into(), line["ticks"].clone());
        map
    });
    let waits: Vec<f64> = of("event_wait").map(|line| f(line, "ms")).collect();

    // A request carried to another machine is all machine time here; that machine's own lines,
    // under the same `hop`, are in its file.
    let carried: Vec<&Value> = requests
        .iter()
        .filter(|line| !line["hop"].is_null() && line["client"] != "remote")
        .copied()
        .collect();
    let place = where_it_goes(&lines, &actions, &methods);
    json!({
        "lines": lines.len(),
        "where": place,
        "actions": actions,
        "methods": methods,
        "lock_wait_ms": sum(&requests, "lock_wait_ms"),
        "lock_held_ms": sum(&requests, "lock_held_ms"),
        "store_ms": sum(&requests, "store_ms"),
        "store_accesses": requests.iter().map(|l| l["store_accesses"].as_u64().unwrap_or(0)).sum::<u64>(),
        "slow_frames": frames,
        "frames": drawn,
        "event_waits": (!waits.is_empty()).then(|| Value::Object(spread(waits))),
        "carried": {"count": carried.len(), "machine_ms": sum(&carried, "machine_ms")},
    })
}

/// The part of `method`'s time that weighs most: its share of the method's total, and what it is.
fn biggest_part(method: &Map<String, Value>) -> Option<(f64, &'static str)> {
    let total = method["total_ms"].as_f64().unwrap_or(0.0);
    if total <= 0.0 {
        return None;
    }
    let parts: f64 = PARTS
        .iter()
        .map(|(part, _)| method[*part].as_f64().unwrap_or(0.0))
        .sum();
    PARTS
        .iter()
        .map(|(part, said)| (method[*part].as_f64().unwrap_or(0.0), *said))
        .chain([((total - parts).max(0.0), "at work in the daemon")])
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(part, said)| ((part / total).min(1.0), said))
}

fn opening(action: &str) -> String {
    match action {
        "settings" => "open Settings".to_owned(),
        action => format!("open a {action}"),
    }
}

fn where_it_goes(
    lines: &[&Value],
    actions: &[Map<String, Value>],
    methods: &[Map<String, Value>],
) -> Value {
    let method_of = |name: &str| methods.iter().find(|m| m["method"] == name);
    if let Some(slowest) = actions.first().and_then(|a| a["action"].as_str()) {
        let mut ids = HashSet::new();
        let mut waited = 0.0;
        for line in lines
            .iter()
            .filter(|l| l["kind"] == "action" && l["action"] == slowest)
        {
            if let Some(id) = line["id"].as_u64() {
                ids.insert(id);
            }
            waited += f(line, "first_frame_ms");
        }
        let mut by_method: HashMap<&str, f64> = HashMap::new();
        for line in lines.iter().filter(|l| l["kind"] == "round_trip") {
            if let (Some(id), Some(method)) = (line["action"].as_u64(), line["method"].as_str())
                && ids.contains(&id)
            {
                *by_method.entry(method).or_default() += f(line, "ms");
            }
        }
        let top = by_method
            .into_iter()
            .max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(a.0)));
        if let Some((method, spent)) = top
            && waited > 0.0
        {
            let share = (spent / waited).min(1.0);
            let opening = opening(slowest);
            return match method_of(method).and_then(biggest_part) {
                Some((part, said)) => json!(format!(
                    "{:.0} % of the wait to {opening} is `{method}` {said}",
                    share * part * 100.0
                )),
                None => json!(format!(
                    "{:.0} % of the wait to {opening} is `{method}`",
                    share * 100.0
                )),
            };
        }
    }
    let Some(method) = methods.first() else {
        return Value::Null;
    };
    let name = method["method"].as_str().unwrap_or_default();
    match biggest_part(method) {
        Some((part, said)) => json!(format!(
            "`{name}` takes the most time, {:.0} ms in all, {:.0} % of it {said}",
            method["total_ms"].as_f64().unwrap_or(0.0),
            part * 100.0
        )),
        None => Value::Null,
    }
}

/// The summary in lines of text, to read or to paste in a message.
pub fn said(summary: &Value) -> Vec<String> {
    let mut lines = vec![format!(
        "{} lines of timings.",
        summary["lines"].as_u64().unwrap_or(0)
    )];
    if let Some(place) = summary["where"].as_str() {
        lines.push(format!("{place}."));
    }
    let spread = |row: &Value| {
        format!(
            "{} × p50 {} ms · p95 {} ms · max {} ms",
            row["count"], row["p50_ms"], row["p95_ms"], row["max_ms"]
        )
    };
    let rows = |key: &str| summary[key].as_array().cloned().unwrap_or_default();
    let actions = rows("actions");
    if !actions.is_empty() {
        lines.push("Slowest actions, to their first frame:".to_owned());
        for row in actions.iter().take(10) {
            lines.push(format!(
                "  {}: {}",
                row["action"].as_str().unwrap_or_default(),
                spread(row)
            ));
        }
    }
    let methods = rows("methods");
    if !methods.is_empty() {
        lines.push("Slowest methods, by their time in all:".to_owned());
        for row in methods.iter().take(10) {
            lines.push(format!(
                "  {}: {} · lock {} ms · store {} ms · machines {} ms · forges {} ms",
                row["method"].as_str().unwrap_or_default(),
                spread(row),
                row["lock_wait_ms"],
                row["store_ms"],
                row["machine_ms"],
                row["forge_ms"]
            ));
        }
    }
    lines.push(format!(
        "The lock: waited {} ms, held {} ms. The store: {} ms over {} accesses.",
        summary["lock_wait_ms"],
        summary["lock_held_ms"],
        summary["store_ms"],
        summary["store_accesses"]
    ));
    let carried = summary["carried"]["count"].as_u64().unwrap_or(0);
    if carried > 0 {
        lines.push(format!(
            "{carried} requests went to another machine, {} ms there in all: that machine's own \
             lines are in its timings file, under the same hop.",
            summary["carried"]["machine_ms"]
        ));
    }
    for row in rows("slow_frames") {
        lines.push(format!(
            "Slow frames of {}: {}",
            row["view"].as_str().unwrap_or_default(),
            spread(&row)
        ));
    }
    let drawn = &summary["frames"];
    if drawn.is_object() {
        lines.push(format!(
            "The window last drew {} frames a second, {} ms each (layout {}, prepaint {}, paint \
             {}), and {} ms to present.",
            drawn["a_second"],
            drawn["draw_ms"],
            drawn["layout_ms"],
            drawn["prepaint_ms"],
            drawn["paint_ms"],
            drawn["present_ms"]
        ));
        let ticks: Vec<String> = (drawn["ticks"].as_array().into_iter().flatten())
            .map(|row| {
                let who = row["who"].as_str().unwrap_or_default();
                format!("{who} × {}", row["count"])
            })
            .collect();
        if !ticks.is_empty() {
            lines.push(format!("  its clock drew for {}", ticks.join(", ")));
        }
        for row in drawn["built"].as_array().into_iter().flatten() {
            lines.push(format!(
                "  built {} × {}",
                row["count"],
                row["view"].as_str().unwrap_or_default()
            ));
        }
    }
    if summary["event_waits"].is_object() {
        lines.push(format!(
            "Events waited before they were handled: {}",
            spread(&summary["event_waits"])
        ));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_is_moved_aside_past_its_limit() {
        let dir = tempfile::tempdir().unwrap();
        let file = file(dir.path());
        for n in 0..10 {
            let line = format!("{{\"n\":{n},\"padding\":\"{}\"}}\n", "x".repeat(40));
            append(&file, 200, line.as_bytes()).unwrap();
        }
        assert!(std::fs::metadata(&file).unwrap().len() <= 200);
        let all = read(&file);
        assert_eq!(all.last().unwrap()["n"], 9);
        assert!(all.len() < 10, "{all:?}");
    }

    #[test]
    fn a_line_sent_reaches_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = file(dir.path());
        let writer = Writer::default();
        writer.line(
            &file,
            "request",
            json!({"method": "agent.list", "total_ms": 1.5}),
        );
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while read(&file).is_empty() {
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        }
        let line = &read(&file)[0];
        assert_eq!(line["kind"], "request");
        assert_eq!(line["method"], "agent.list");
        assert!(line["at"].as_u64().is_some());
    }
}

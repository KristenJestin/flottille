//! `flottille signal`: a program tells Flottille one fact, which wakes who follows it
//! (`docs/cli.md`, "Signals"). It never starts the daemon.

use flottille_core::paths::Paths;
use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde_json::{Value, json};

use crate::client::{self, Client};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub fn say(paths: &Paths, source: &str, name: &str, data: Option<&str>, json: bool) -> Result<()> {
    let data: Value = match data {
        Some(text) => {
            serde_json::from_str(text).map_err(|error| format!("--data is not JSON: {error}"))?
        }
        None => Value::Null,
    };
    client::never_start();
    let said = Client::connect_or_start(paths)?.request(
        "signal.say",
        json!({"source": source, "name": name, "data": data}),
    )?;
    match json {
        true => println!("{said}"),
        false => println!("{}", text(&said)),
    }
    Ok(())
}

pub fn list(paths: &Paths, json: bool) -> Result<()> {
    client::never_start();
    let listed = Client::connect_or_start(paths)?.request("signal.list", json!({}))?;
    if json {
        println!("{listed}");
        return Ok(());
    }
    let sources = listed["sources"].as_array().map_or(&[][..], Vec::as_slice);
    if sources.is_empty() {
        println!("No program said anything yet.");
    }
    for source in sources {
        let about = source["about"]
            .as_str()
            .map(|about| format!(": {about}"))
            .unwrap_or_default();
        println!("{}{about}", source["source"].as_str().unwrap_or_default());
        for signal in source["signals"].as_array().into_iter().flatten() {
            let name = signal["name"].as_str().unwrap_or_default();
            match signal["at"].is_null() {
                true => println!("  {name}: not said yet"),
                false => println!(
                    "  {name}: {} times, last {} {}",
                    signal["count"],
                    when(&signal["at"]),
                    signal["data"]
                ),
            }
        }
    }
    Ok(())
}

fn when(at: &Value) -> String {
    at.as_i64()
        .and_then(|ms| Timestamp::from_millisecond(ms).ok())
        .map(|at| {
            at.to_zoned(TimeZone::system())
                .strftime("%Y-%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

/// Who a signal woke, waits for or is held for, a line each.
fn text(said: &Value) -> String {
    let signal = format!(
        "{} {}",
        said["signal"]["source"].as_str().unwrap_or_default(),
        said["signal"]["name"].as_str().unwrap_or_default()
    );
    if said["counted"] == true {
        return format!("{signal} is counted: too many came, the last is told in a minute.");
    }
    let followed = said["followed"].as_array().map_or(&[][..], Vec::as_slice);
    if followed.is_empty() {
        return format!("Nobody follows {signal}.");
    }
    let line = |one: &Value| {
        let routine = one["routine"].as_str().unwrap_or_default();
        let machine = one["machine"].as_str();
        let on = machine
            .map(|name| format!(" on {name}"))
            .unwrap_or_default();
        let who = match one["bot"].as_str() {
            Some(bot) => format!("{bot}{on} (routine {routine})"),
            None => format!("The routine {routine}{on}"),
        };
        let machine = machine.unwrap_or("its machine");
        match one["state"].as_str().unwrap_or_default() {
            "paused" => match one["bot"].as_str() {
                Some(bot) => format!("{bot}'s routine {routine}{on} is paused."),
                None => format!("The routine {routine}{on} is paused."),
            },
            "held" if one["until"].is_null() => {
                format!("{who} gets it once it can take it, with what comes until then.")
            }
            "held" => format!(
                "{who} gets it at {}, with what comes until then.",
                when(&one["until"])
            ),
            "waits" => format!("{who} gets it once {machine} is back."),
            "lost" => format!("{who} does not get it: too much waits for {machine} already."),
            _ => format!("{who} is woken."),
        }
    };
    followed.iter().map(line).collect::<Vec<_>>().join("\n")
}

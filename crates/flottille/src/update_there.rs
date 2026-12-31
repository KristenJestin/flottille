//! `flottille --machine <name> update` (`docs/remote.md`, "The version"): another machine of the
//! user's takes the next build of its own channel. Each step is that machine's, asked by the
//! methods its own window asks (`update.check`, `update.download`, `update.restart`): it reads its
//! channel, checks the file and restarts once idle as it does for itself, and is told no version.
//! The restart cuts the link, which comes back by itself, and says the version it runs then.

use std::process::ExitCode;
use std::time::{Duration, Instant};

use flottille_core::paths::Paths;
use serde_json::{Value, json};

use crate::client::{Client, DaemonError};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// How often the machine is asked where it is.
const POLL: Duration = Duration::from_millis(500);

/// A restart that has not begun after this waits for what goes on there.
const AT_ONCE: Duration = Duration::from_secs(3);

/// How long a machine that restarts may take to answer again: its bots may compact before it goes.
const BACK: Duration = Duration::from_secs(5 * 60);

/// How long a machine that answers again may take to link at its new version.
const LINKED: Duration = Duration::from_secs(30);

struct There<'a> {
    paths: &'a Paths,
    machine: &'a str,
    client: Option<Client>,
}

impl There<'_> {
    fn ask(&mut self, method: &str, params: Value) -> Result<Value> {
        let mut client = match self.client.take() {
            Some(client) => client,
            None => Client::connect_or_start(self.paths)?,
        };
        let answer = client.request(method, params);
        // Anything else than an answer is a connection that ended: this machine, by its own name,
        // restarted.
        if answer
            .as_ref()
            .err()
            .is_none_or(|error| error.is::<DaemonError>())
        {
            self.client = Some(client);
        }
        answer
    }

    fn shown(&mut self) -> Result<Value> {
        self.ask("update.show", json!({}))
    }

    /// The version this machine runs, and the one that machine said as it linked: none while it is
    /// not linked.
    fn versions(&self) -> Result<(Option<String>, Option<String>)> {
        let Some(mut here) = Client::connect_on(self.paths, None)? else {
            return Ok((None, None));
        };
        let seen = here.request("remote.machines", json!({}))?;
        let version = |machine: &Value| machine["version"].as_str().map(str::to_owned);
        let ours = version(&seen["this"]);
        if seen["this"]["name"] == self.machine {
            return Ok((ours.clone(), ours));
        }
        let theirs = seen["machines"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|machine| machine["name"] == self.machine)
            .and_then(version);
        Ok((ours, theirs))
    }
}

/// What a restart there applies: the build staged, else a newer one installed over its binary.
fn ready(shown: &Value) -> Option<&str> {
    shown["staged"].as_str().or(shown["installed"].as_str())
}

/// Whether `error` may be the machine restarting on its own (Install when idle), not a refusal.
fn went(error: &(dyn std::error::Error + 'static)) -> bool {
    error
        .downcast_ref::<DaemonError>()
        .is_none_or(|error| ["unavailable", "nothing-staged"].contains(&error.code.as_str()))
}

pub fn run(paths: &Paths, machine: &str, json: bool) -> Result<ExitCode> {
    let say = |text: String| {
        if !json {
            println!("{text}");
        }
    };
    let mut there = There {
        paths,
        machine,
        client: None,
    };
    let mut shown = there.ask("update.check", json!({}))?;
    while shown["checking"] == true {
        std::thread::sleep(POLL);
        shown = there.shown()?;
    }
    let (ours, theirs) = there.versions()?;
    let from = theirs.unwrap_or_else(|| shown["version"].as_str().unwrap_or_default().to_owned());
    let end = |version: &str, state: &str| {
        if json {
            println!(
                "{}",
                json!({"machine": machine, "from": from, "version": version, "state": state})
            );
        }
        Ok(ExitCode::SUCCESS)
    };
    let Some(mut version) = shown["latest"]
        .as_str()
        .or(ready(&shown))
        .map(str::to_owned)
    else {
        if let Some(why) = shown["failed"].as_str() {
            return Err(format!("{machine} could not look for an update: {why}").into());
        }
        let mut said = match shown["no_next"].as_str() {
            Some(why) => format!("{machine} runs Flottille {from}: {why}."),
            None => format!(
                "{machine} runs Flottille {from}, and its channel, {}, has nothing newer: nothing \
                 to update.",
                shown["channel"].as_str().unwrap_or_default()
            ),
        };
        if let Some(ours) = ours.filter(|ours| *ours != from) {
            said.push_str(&format!(" This machine runs {ours}."));
        }
        say(said);
        return end(&from, "current");
    };
    if let Some(why) = shown["cannot_install"].as_str() {
        return Err(
            format!("{machine} cannot install Flottille {version} by itself: {why}").into(),
        );
    }
    if ready(&shown) != Some(version.as_str()) {
        shown = there.ask("update.download", json!({}))?;
        say(format!(
            "{machine} runs Flottille {from}, and downloads {version}."
        ));
        while shown["downloading"].is_object() {
            std::thread::sleep(POLL);
            match there.shown() {
                Ok(now) => shown = now,
                Err(error) if went(&*error) => break,
                Err(error) => return Err(error),
            }
        }
        if let Some(why) = shown["download_failed"].as_str() {
            return Err(format!("{machine} did not take Flottille {version}: {why}").into());
        }
        // One published while it downloaded is what it took.
        if let Some(ready) = ready(&shown) {
            version = ready.to_owned();
        }
    }
    match there.ask("update.restart", json!({"when": "idle"})) {
        Err(error) if !went(&*error) => return Err(error),
        _ => {}
    }
    let asked = Instant::now();
    let mut back: Option<Instant> = None;
    let mut last = None;
    loop {
        std::thread::sleep(POLL);
        match there.shown() {
            Ok(shown) if shown["restart"] == "idle" => {
                if asked.elapsed() >= AT_ONCE {
                    say(format!(
                        "Flottille {version} is ready on {machine}, which restarts to apply it \
                         once no agent works there."
                    ));
                    return end(&version, "waiting");
                }
            }
            Ok(shown) => {
                let runs = there.versions()?.1;
                if runs.as_deref() == Some(version.as_str()) {
                    say(format!("{machine} now runs Flottille {version}."));
                    return end(&version, "updated");
                }
                if back.get_or_insert_with(Instant::now).elapsed() > LINKED {
                    return Err(format!(
                        "{machine} did not take Flottille {version}: {}",
                        shown["refused"]
                            .as_str()
                            .unwrap_or("it answers, at another version")
                    )
                    .into());
                }
            }
            Err(error) => {
                if last.is_none() {
                    say(format!("{machine} restarts to apply it."));
                }
                last = Some(error.to_string());
            }
        }
        if asked.elapsed() > BACK {
            return Err(format!(
                "{machine} restarts to apply Flottille {version} and is not back yet: {}",
                last.unwrap_or_default()
            )
            .into());
        }
    }
}

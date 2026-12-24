//! `flottille approvals`, `flottille approve` and `flottille deny`: the requests that reach the
//! user, and their answers (`docs/design.md` §7).

use flottille_core::paths::Paths;
use serde_json::{Value, json};

use crate::client::Client;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub fn approvals(paths: &Paths, json: bool) -> Result<()> {
    let listed = Client::connect_or_start(paths)?.request("approval.list", Value::Null)?;
    if json {
        println!("{listed}");
    } else {
        print!("{}", approvals_text(&listed));
    }
    Ok(())
}

/// One request whole, however long: read by parts, each printed as it comes.
pub fn show(paths: &Paths, number: u64, json: bool) -> Result<()> {
    use std::io::Write as _;
    let mut client = Client::connect_or_start(paths)?;
    let mut from = Some(0);
    let mut whole = String::new();
    while let Some(at) = from {
        let part = client.request("approval.show", json!({"number": number, "from": at}))?;
        let text = part["text"].as_str().unwrap_or_default();
        match json {
            true => whole.push_str(text),
            false => print!("{text}"),
        }
        from = part["next"].as_u64();
    }
    if json {
        println!("{}", json!({"number": number, "text": whole}));
    }
    std::io::stdout().flush()?;
    Ok(())
}

/// `steps`, the teardown steps of a workspace's removal, or the setup steps of its creation, the
/// user chose; those the request checked when none.
pub fn approve(
    paths: &Paths,
    number: u64,
    discard: bool,
    steps: Option<Vec<String>>,
    words: Option<String>,
) -> Result<()> {
    let mut client = Client::connect_or_start(paths)?;
    let mut asked = json!({"number": number, "discard": discard});
    let words = match words {
        Some(words) => Some(words),
        None => {
            let request = request_of(&mut client, number)?;
            let discards = discard && !lost_by(&request).is_empty();
            // What goes for good, or what changed since it was allowed, is read first: said here,
            // with the command that answers it.
            if discards || asked_again(&request) {
                let (whole, words) = whole_of(&mut client, number)?;
                print!("{whole}");
                let (nothing, discard) = match discard {
                    true => ("nothing was discarded", " --discard"),
                    false => ("nothing was allowed", ""),
                };
                return Err(format!(
                    "{nothing}: read what is above, then run `flottille approve \
                     {number}{discard} --read {words}`"
                )
                .into());
            }
            request["words"].as_str().map(str::to_owned)
        }
    };
    if let Some(words) = words {
        asked["words"] = words.into();
    }
    if let Some(steps) = steps {
        asked["steps"] = json!(steps);
    }
    let decided = client.request("approval.approve", asked)?;
    let agent = decided["request"]["agent"].as_str().unwrap_or("?");
    let discarding = match discard {
        true => ", discarding what the workspace's removal would lose,",
        false => "",
    };
    println!(
        "Request #{number} is allowed{discarding}; Flottille performs it and hands the result to \
         agent {agent}."
    );
    Ok(())
}

pub fn deny(paths: &Paths, number: u64) -> Result<()> {
    let decided =
        Client::connect_or_start(paths)?.request("approval.deny", json!({"number": number}))?;
    let agent = decided["request"]["agent"].as_str().unwrap_or("?");
    println!("Request #{number} is denied; agent {agent} is told nothing was done.");
    Ok(())
}

/// The request `number` whole, as text, and the words it says.
fn whole_of(client: &mut Client, number: u64) -> Result<(String, String)> {
    let (mut whole, mut words, mut from) = (String::new(), String::new(), Some(0));
    while let Some(at) = from {
        let part = client.request("approval.show", json!({"number": number, "from": at}))?;
        let now = part["words"].as_str().unwrap_or_default();
        if at > 0 && now != words {
            return Err(
                format!("request #{number} was said again as it was read: try again").into(),
            );
        }
        words = now.to_owned();
        whole.push_str(part["text"].as_str().unwrap_or_default());
        from = part["next"].as_u64();
    }
    Ok((whole, words))
}

/// The request `number`, as the list of those that wait gives it; `null` for one that is not there.
fn request_of(client: &mut Client, number: u64) -> Result<Value> {
    let listed = client.request("approval.list", Value::Null)?;
    let mut requests = listed["requests"].as_array().into_iter().flatten();
    Ok(requests
        .find(|request| request["number"] == number)
        .cloned()
        .unwrap_or_default())
}

/// Whether `request` was allowed once already, and changed.
fn asked_again(request: &Value) -> bool {
    let reasons: Vec<&str> = request["reasons"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    flottille_protocol::words::asked_again(&reasons)
}

/// What goes for good, then what stays on this machine, set in from the request's line.
fn losses_text(losses: &[String]) -> String {
    let groups = flottille_protocol::words::loss_groups(losses);
    flottille_protocol::words::losses_text(&groups)
        .lines()
        .map(|line| format!("    {line}\n"))
        .collect()
}

/// What the removal `request` asks holds that is saved nowhere else, a line each; empty for any other.
fn lost_by(request: &Value) -> Vec<String> {
    let says: Vec<String> = request["says"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|said| said.as_str().unwrap_or_default().to_owned())
        .collect();
    flottille_protocol::words::losses(&says).to_vec()
}

fn approvals_text(listed: &Value) -> String {
    let requests = listed["requests"].as_array().map_or(&[][..], Vec::as_slice);
    if requests.is_empty() {
        return "No request waits for you.\n".into();
    }
    let mut text = request_lines(requests);
    text.push_str("Answer with `flottille approve <n>` or `flottille deny <n>`.\n");
    text
}

/// The requests, each with its call, its reasons and who forwarded it.
pub fn request_lines(requests: &[Value]) -> String {
    let mut text = String::new();
    for request in requests {
        let class = match request["class"].as_str() {
            Some("base") => " [base: always asked]",
            _ => "",
        };
        text.push_str(&format!(
            "#{} agent {}: {} {}{class}\n",
            request["number"],
            request["agent"].as_str().unwrap_or("?"),
            request["tool"].as_str().unwrap_or("?"),
            request["call"]
        ));
        let judgement = &request["judgement"];
        if let (Some(by), Some(verdict)) = (judgement["by"].as_str(), judgement["verdict"].as_str())
        {
            text.push_str(&format!(
                "    judge {by} ({verdict}): {}\n",
                judgement["reason"].as_str().unwrap_or("?")
            ));
        }
        for reason in request["reasons"].as_array().into_iter().flatten() {
            text.push_str(&format!("    {}\n", reason.as_str().unwrap_or("?")));
        }
        // A removal's teardown steps, with their values: what `approve --step` chooses among; and
        // the line of what a call names, a task or a service.
        let names = matches!(request["tool"].as_str(), Some("run" | "services"));
        for said in request["says"].as_array().into_iter().flatten() {
            let said = said.as_str().unwrap_or_default();
            if names
                || said.starts_with(crate::actions::TEARDOWN_CHECKED)
                || said.starts_with(crate::actions::TEARDOWN_UNCHECKED)
            {
                text.push_str(&format!("    {said}\n"));
            }
        }
        // What a removal would lose, and the answer that takes it: a plain approve removes nothing.
        let losses = lost_by(request);
        if !losses.is_empty() {
            text.push_str(&losses_text(&losses));
            text.push_str(&format!(
                "    `flottille approve {0} --discard --read {1}` removes it all the same, \
                 `flottille deny {0}` keeps it\n",
                request["number"],
                request["words"].as_str().unwrap_or_default()
            ));
        }
        if let Some(missing) = flottille_protocol::words::missing(&request["cut"], 0) {
            text.push_str(&format!(
                "    {missing}: `flottille approvals {}` shows it whole\n",
                request["number"]
            ));
        }
        for forward in request["forwards"].as_array().into_iter().flatten() {
            text.push_str(&format!(
                "    forwarded by {}: {}\n",
                forward["by"].as_str().unwrap_or("?"),
                forward["why"].as_str().unwrap_or("?")
            ));
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_is_shown_with_its_call_its_class_the_judge_s_verdict_its_reasons_and_its_forwards()
    {
        let listed = json!({"requests": [{"number": 3, "agent": "3f9a1c0b7d2e", "tool": "fs_read",
            "call": {"path": ".env"}, "reasons": [".env is a sensitive place (.env)"],
            "class": "base",
            "forwards": [{"by": "0a1b2c3d4e5f", "why": "it needs the key"}]},
            {"number": 4, "agent": "3f9a1c0b7d2e", "tool": "run",
            "call": {"line": "git push"}, "reasons": ["git push sends commits to a remote"],
            "class": "judge", "judgement": {"by": "claude haiku", "verdict": "ask",
            "reason": "the user did not ask to push"}, "forwards": []}]});
        assert_eq!(
            approvals_text(&listed),
            "#3 agent 3f9a1c0b7d2e: fs_read {\"path\":\".env\"} [base: always asked]\n    .env \
             is a sensitive place (.env)\n    forwarded by 0a1b2c3d4e5f: it needs the key\n#4 \
             agent 3f9a1c0b7d2e: run {\"line\":\"git push\"}\n    judge claude haiku \
             (ask): the user did not ask to push\n    git push sends commits to a remote\n\
             Answer with `flottille approve <n>` or `flottille deny <n>`.\n"
        );
        assert_eq!(
            approvals_text(&json!({"requests": []})),
            "No request waits for you.\n"
        );
    }
}

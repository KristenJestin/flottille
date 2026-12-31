//! An approval request: a tool call the gate held (`docs/design.md` §7). What the store keeps of
//! it, of the judge's verdict on it, and of the deliveries that carry an answer back.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Who holds a request that is the user's.
pub const USER: &str = "user";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Request {
    /// Given by the store, counted across every agent: what the user names it by.
    pub number: u64,
    /// The agent that asked.
    pub agent: String,
    /// The call's key (`claudecode/toolUseId`): the same key asked twice is the same request.
    pub call_key: Option<String>,
    pub tool: String,
    /// The call's arguments whole, frozen: what is performed once it is allowed.
    pub arguments: Value,
    /// The arguments as they are shown, every text masked; whole since #2217, which `to_json` cuts.
    pub shown: Value,
    /// Why the gate held it, masked.
    pub reasons: Vec<String>,
    /// Its class is base: it always comes to the user, with a strong warning. Otherwise it is
    /// to judge.
    pub base: bool,
    /// What the card shows: a call, or an action said in words.
    pub kind: Kind,
    /// What it changes, in words, one sentence each: what the user allows (an action's).
    pub says: Vec<String>,
    /// The judge's verdict, when the judge saw it (Auto).
    pub judgement: Option<Judgement>,
    /// `USER`, or the id of the agent that holds it.
    pub held_by: String,
    /// The sentences of why given by each agent that forwarded it, in order.
    pub forwards: Vec<Forward>,
    pub state: RequestState,
    pub decision: Option<Decision>,
    pub created_at: u64,
    pub decided_at: Option<u64>,
    /// Where its agent worked when it asked: `main`, or `workspace <name>`; `None` when it was
    /// stored before this was kept. A request is done only where it was asked.
    pub place: Option<String>,
    /// A workspace's removal: the workspace's state when it was asked (`workspaces::digest`),
    /// read before its card. The answer to discard removes it only while it is still that;
    /// `None` when it could not be read. An exception's ask: what it covers, as read when it was
    /// asked (`Scope`, in JSON). A call that names what it runs (a task, a service, a setup's tasks):
    /// a digest of the lines, the folders and the services it named then. `None` for any other
    /// call.
    pub digest: Option<String>,
    /// What the call does, as compared when it is performed: what of `says` a change of voids the
    /// answer. A title, or how two sessions stand to each other, is only how the card names it.
    /// `None` for a request stored before this was kept: its `says` are compared.
    #[serde(default)]
    pub does: Option<Vec<String>>,
    /// What the call does, as Flottille reads it, never in the agent's words: a kind, its values and
    /// the English beside (`flottille_protocol::deeds`), masked. `None` for a request stored before
    /// this was kept.
    #[serde(default)]
    pub deed: Option<Value>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Forward {
    pub by: String,
    pub why: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RequestState {
    Pending,
    Denied,
    /// Allowed: performed, or being performed.
    Allowed,
    /// Never answered: the agent that asked, or the one that held it, ended.
    Cancelled,
}

/// The user's answer: there is no grant, for a tree or for always; each request is allowed or
/// denied once.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Deny,
    /// Allowed, this once.
    Once,
}

/// What a request shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A tool call the gate held.
    #[default]
    Call,
    /// A write of the project an agent asked for (`docs/tools.md`, "The project"), said in words.
    Action,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Call => "call",
            Kind::Action => "action",
        }
    }

    /// A request stored before the classes (a `catalogue` one) reads as a call.
    pub fn parse(text: &str) -> Option<Kind> {
        match text {
            "call" | "catalogue" => Some(Kind::Call),
            "action" => Some(Kind::Action),
            _ => None,
        }
    }
}

/// What the judge said of a call to judge, in Auto (`docs/design.md` §7).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Judgement {
    /// Who judged: `<provider> <model>`.
    pub by: String,
    /// `allow`, `ask`, or `failed` when the judge could not decide (which asks).
    pub verdict: String,
    /// Its one sentence, or why it could not decide.
    pub reason: String,
}

impl RequestState {
    pub fn as_str(self) -> &'static str {
        match self {
            RequestState::Pending => "pending",
            RequestState::Denied => "denied",
            RequestState::Allowed => "allowed",
            RequestState::Cancelled => "cancelled",
        }
    }

    pub fn parse(text: &str) -> Option<RequestState> {
        [
            RequestState::Pending,
            RequestState::Denied,
            RequestState::Allowed,
            RequestState::Cancelled,
        ]
        .into_iter()
        .find(|state| state.as_str() == text)
    }
}

impl Decision {
    pub fn as_str(self) -> &'static str {
        match self {
            Decision::Deny => "deny",
            Decision::Once => "once",
        }
    }

    /// A request allowed for a tree or always, before the classes, reads as allowed once.
    pub fn parse(text: &str) -> Option<Decision> {
        match text {
            "deny" => Some(Decision::Deny),
            "once" | "tree" | "always" => Some(Decision::Once),
            _ => None,
        }
    }
}

/// What a request gives of each of its texts, of each of its lists, and of its call or what it
/// says in all (a quarter of it for each of the rest). A text as
/// long as About you may be (8,000 characters) is given whole: the window signs it from the card.
const REQUEST_CHARS: usize = 8_000;
/// What it gives of each text of its call: enough to know it, the rest being read whole.
const CALL_CHARS: usize = 500;
/// What opens the line of a request that says the first message of the session it starts.
pub const FIRST_MESSAGE: &str = "Its first message: ";

/// `call`, the arguments of a call of `tool` as an event holds them: the brief of a launch that
/// makes its agent's workspace is left out, saying how long it is. The secrets of that workspace
/// are not known yet, and an event is never written again: the brief is read in the request, or
/// from the agent.
pub fn without_brief(tool: &str, call: &mut Value, cut: &mut crate::bounded::Cut) {
    if tool == "agent_launch"
        && (call["new_workspace"].is_string() || call["machine"].is_string())
        && let Some(brief) = call["brief"].as_str()
    {
        let left = crate::bounded::left_out(brief, cut);
        call["brief"] = left.into();
    }
}

const REQUEST_ITEMS: usize = 100;
const REQUEST_BYTES: usize = 64 * 1024;

impl Request {
    /// As a result and an event show it: the frozen arguments are left out, they may hold what
    /// is masked in `shown`. What it holds is bounded whatever wrote it, a store of before
    /// included, and `cut` says how much is left out: one request is always far under what a link
    /// carries (#2217).
    pub fn to_json(&self) -> Value {
        // The window signs About you from its card: it is given whole.
        let call_chars = match self.shown["action"] == "set_about" {
            true => REQUEST_CHARS,
            false => CALL_CHARS,
        };
        // Each field alone: one that is large leaves the others as they are.
        let mut cut = crate::bounded::Cut::default();
        let mut held = |value: Value, chars: usize, bytes: usize| {
            let (bounded, left) = crate::bounded::within(&value, chars, REQUEST_ITEMS, bytes);
            cut.chars += left.chars;
            cut.items += left.items;
            bounded
        };
        let call = held(self.shown.clone(), call_chars, REQUEST_BYTES);
        let says = held(json!(self.says), REQUEST_CHARS, REQUEST_BYTES);
        let reasons = held(json!(self.reasons), REQUEST_CHARS, REQUEST_BYTES / 4);
        let judgement = held(json!(self.judgement), REQUEST_CHARS, REQUEST_BYTES / 4);
        let forwards = held(json!(self.forwards), REQUEST_CHARS, REQUEST_BYTES / 4);
        json!({
            "number": self.number,
            "agent": self.agent,
            "call_key": self.call_key,
            "tool": self.tool,
            "call": call,
            "reasons": reasons,
            "class": if self.base { "base" } else { "judge" },
            "kind": self.kind,
            "says": says,
            "judgement": judgement,
            "deed": self.deed,
            "held_by": self.held_by,
            "forwards": forwards,
            "cut": cut.to_json(),
            "words": self.words(),
            "state": self.state,
            "decision": self.decision,
            "created_at": self.created_at,
            "decided_at": self.decided_at,
        })
    }

    /// As its events hold it: [`Request::to_json`], without the brief of the launch it asks
    /// ([`without_brief`]), which `cut` counts, so that a client offers to read the request whole.
    pub fn to_event(&self) -> Value {
        let mut held = self.clone();
        let mut left = crate::bounded::Cut::default();
        without_brief(&self.tool, &mut held.shown, &mut left);
        if left.chars == 0 {
            return self.to_json();
        }
        for said in &mut held.says {
            if let Some(brief) = said.strip_prefix(FIRST_MESSAGE) {
                // The same text, counted once.
                let brief = crate::bounded::left_out(brief, &mut Default::default());
                *said = format!("{FIRST_MESSAGE}{brief}");
            }
        }
        let mut event = held.to_json();
        let chars = event["cut"]["chars"].as_u64().unwrap_or(0) + left.chars as u64;
        let items = event["cut"]["items"].as_u64().unwrap_or(0);
        event["cut"] = json!({"chars": chars, "items": items});
        event["words"] = self.words().into();
        event
    }

    /// What it shows, whole, named by a hash: an answer says by it which words it answers, so that
    /// a request said otherwise since is not decided on what the user no longer sees (#2217).
    pub fn words(&self) -> String {
        use sha2::Digest as _;
        let mut said = json!([
            self.tool,
            self.shown,
            self.says,
            self.reasons,
            self.judgement,
            self.forwards,
            // Two states of what it acts on may read the same.
            self.digest
        ]);
        // One stored before it was kept is named as it was.
        if let (Some(deed), Some(said)) = (&self.deed, said.as_array_mut()) {
            said.push(deed.clone());
        }
        let hash = sha2::Sha256::digest(said.to_string().as_bytes());
        hash.iter()
            .take(8)
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    /// The request whole, as text: what it does, its call one argument after the other, why it
    /// was held, what the judge and the agents that forwarded it said (`approval.show`).
    pub fn whole(&self) -> String {
        // What a removal would lose is said as its card says it, whole.
        let lost = match self.tool == "workspace" {
            true => flottille_protocol::words::losses_in(&self.says),
            false => None,
        };
        let mut text = match lost {
            Some((heading, lines)) => {
                let around = self.says[..heading].iter().chain(&self.says[lines.end..]);
                let around: String = around.map(|said| format!("{said}\n")).collect();
                let groups = flottille_protocol::words::loss_groups(&self.says[lines]);
                format!(
                    "{}\n{around}",
                    flottille_protocol::words::losses_text(&groups)
                )
            }
            None => self.says.iter().map(|said| format!("{said}\n")).collect(),
        };
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(&format!("{}\n", self.tool));
        match &self.shown {
            Value::Object(arguments) => {
                for (name, value) in arguments {
                    let value = match value {
                        Value::String(value) => value.clone(),
                        other => serde_json::to_string_pretty(other).unwrap_or_default(),
                    };
                    match value.contains('\n') {
                        true => text.push_str(&format!("{name}:\n{value}\n")),
                        false => text.push_str(&format!("{name}: {value}\n")),
                    }
                }
            }
            other => text.push_str(&format!("{other}\n")),
        }
        if !self.reasons.is_empty() {
            text.push_str(&format!("\nHeld because: {}\n", self.reasons.join("; ")));
        }
        if let Some(judgement) = &self.judgement {
            text.push_str(&format!(
                "The judge {}: {}\n",
                judgement.by, judgement.reason
            ));
        }
        for forward in &self.forwards {
            text.push_str(&format!("Forwarded by {}: {}\n", forward.by, forward.why));
        }
        text
    }
}

/// The user's leave for a session to write to another it did not start (`session_send`), one way:
/// given once, in answer to the first message, it lasts until either session ends or the user
/// takes it back.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Leave {
    pub writer: String,
    pub session: String,
    /// The request the user allowed it in.
    pub request: u64,
    pub granted_at: u64,
}

impl Leave {
    pub fn to_json(&self) -> Value {
        json!({"writer": self.writer, "session": self.session, "request": self.request,
            "granted_at": self.granted_at})
    }
}

/// An exception the user accepted for a session (`docs/design.md` §7.3): one rule of the gate
/// that no longer stops that session, until it ends or the user withdraws it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Exception {
    /// The session that asked: an agent's id. Its sub-agents and other sessions still ask.
    pub agent: String,
    /// The rule it lifts, by its name (`force-push`, `merge-blocked`, `forge-state`).
    pub rule: String,
    /// The agent's reason, masked, as the user read it.
    pub why: String,
    /// The request the user allowed it in.
    pub request: u64,
    pub granted_at: u64,
    /// What the user allowed, exactly: a later call outside it is held as before.
    pub scope: Scope,
}

/// What an exception covers, read when it was asked: the repository (its path in the project)
/// and the branch it is for, and for a merge the pull request, its head commit and what blocked
/// it as the card said: a merge whose head or blockers changed since is not covered. Empty for a
/// rule that names none.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Scope {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub repository: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub branch: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocks: Option<String>,
}

impl Exception {
    pub fn to_json(&self) -> Value {
        json!({"agent": self.agent, "rule": self.rule, "why": self.why,
            "request": self.request, "granted_at": self.granted_at, "scope": self.scope})
    }
}

/// A message Flottille hands to an agent, stored before it is sent (`docs/design.md` §5.2,
/// `docs/agents.md`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Delivery {
    /// The idempotency key: `approval-<number>` for a request's answer, so it is stored once.
    pub id: String,
    /// The agent it is for: its lineage, which a replacement keeps.
    pub agent: String,
    /// `^[a-z][a-z-]*$`: `user`, `brief`, `child-report`…
    pub kind: String,
    /// Masked; escaped only when it is sent.
    pub body: String,
    /// `between-turns`, `urgent` or `redirect`.
    pub urgency: String,
    /// `queued`; `sending` while the prompt that holds it is played; `sent`; `superseded`; or
    /// `withdrawn` (the user took it back before the agent read it).
    pub state: String,
    pub created_at: u64,
    pub sent_at: Option<u64>,
    /// The images it carries: names of files in the agent's folder of the data folder.
    #[serde(default)]
    pub images: Vec<String>,
    /// What the user (or a parent) typed, when it used commands and `body` is what the agent
    /// received for it; masked as `body` is. `None` for a message sent as it was written.
    #[serde(default)]
    pub typed: Option<String>,
    /// The commands it used, in the order of their first use: what the judge reads, never the
    /// text.
    #[serde(default)]
    pub commands: Vec<String>,
    /// The passages the message quoted, each with the user's answer and where it was written:
    /// `body` holds them as the agent read them, and `typed` the user's own text.
    #[serde(default)]
    pub quotes: Vec<crate::quote::Quote>,
    /// The asks it answers, as its writer said them.
    #[serde(default)]
    pub seen: Seen,
    /// The things it tells, for what Flottille tells an agent by itself of a source outside the
    /// conversation; none for any other, and for one stored before they were kept.
    #[serde(default)]
    pub came: Vec<crate::came::Came>,
}

/// The asks of an agent a message to it answers (#2219): kept with the message as it is written,
/// never worked out later.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Seen {
    /// A message of the user's stored before this was kept: it answers every ask asked before it,
    /// as it did.
    Before,
    /// What the user had in front of them as they wrote it is not known: it answers none by
    /// itself, and the agent says whether it does.
    #[default]
    Unknown,
    /// Those whose card was in front of the user, or the one a bot said its message answers.
    Asks(Vec<u64>),
}

pub const BETWEEN_TURNS: &str = "between-turns";
pub const URGENT: &str = "urgent";
pub const REDIRECT: &str = "redirect";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_with_one_huge_key_keeps_the_rest_and_says_what_is_cut() {
        let request = Request {
            number: 1,
            agent: "a".into(),
            call_key: None,
            tool: "conn_files".into(),
            arguments: Value::Null,
            shown: json!({"action": "write", "z".repeat(130_000): 1}),
            reasons: vec!["it writes outside".into()],
            base: true,
            kind: Kind::Call,
            says: Vec::new(),
            judgement: None,
            held_by: USER.into(),
            forwards: Vec::new(),
            state: RequestState::Pending,
            decision: None,
            created_at: 0,
            decided_at: None,
            place: None,
            digest: None,
            does: None,
            deed: None,
        };
        // Two states of what it acts on that read the same are two answers.
        let changed = Request {
            digest: Some("another state".into()),
            ..request.clone()
        };
        assert_ne!(changed.words(), request.words());
        let shown = request.to_json();
        assert_eq!(shown["call"]["action"], "write");
        assert_eq!(shown["call"].as_object().unwrap().len(), 2);
        assert_eq!(shown["reasons"], json!(["it writes outside"]));
        assert_eq!(shown["cut"], json!({"chars": 129_500, "items": 0}));
        assert!(shown.to_string().len() < 64 * 1024);
    }

    #[test]
    fn a_state_and_a_decision_read_back_from_their_names() {
        for state in [
            RequestState::Pending,
            RequestState::Denied,
            RequestState::Allowed,
        ] {
            assert_eq!(RequestState::parse(state.as_str()), Some(state));
        }
        for decision in [Decision::Deny, Decision::Once] {
            assert_eq!(Decision::parse(decision.as_str()), Some(decision));
        }
        for kind in [Kind::Call, Kind::Action] {
            assert_eq!(Kind::parse(kind.as_str()), Some(kind));
        }
        assert_eq!(RequestState::parse("gone"), None);
        assert_eq!(Decision::parse("forever"), None);
    }

    #[test]
    fn what_was_stored_before_the_classes_reads_as_a_call_allowed_once() {
        assert_eq!(Kind::parse("catalogue"), Some(Kind::Call));
        assert_eq!(Decision::parse("tree"), Some(Decision::Once));
        assert_eq!(Decision::parse("always"), Some(Decision::Once));
    }
}

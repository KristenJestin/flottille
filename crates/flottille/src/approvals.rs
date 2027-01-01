//! The gate's requests (`docs/design.md` §7, `docs/reference/hemera.md` §4 "Requests"): a held
//! call is written as a request and answered at once with the waiting text; the user allows it or
//! denies it, once (there is no grant); an allowed request is checked again, performed, and its
//! answer stored as the `approval` delivery of the agent that asked, which the deliveries (#7)
//! send.
//!
//! A root's requests are the user's. A child's request is held by its parent, which is told
//! (`child-asks`) and denies it or forwards it up (`approval_answer`, `tree`); the user answers
//! only what reaches them.

use std::collections::BTreeSet;
use std::sync::Arc;

use flottille_core::agent::Agent;
use flottille_core::approval::{self, Decision, Judgement, Kind, Request, RequestState};
use flottille_core::store::Store;
use flottille_protocol::words::{self, ASKED_AGAIN, asked_again};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::actions;
use crate::daemon::Daemon;
use crate::deliveries;
use crate::gate::{self, Verdict};
use crate::mcp::{self, Grant, Outcome};
use crate::projects::Failure;
use crate::tree;

type Answer = Result<Value, Failure>;

/// The text an agent is answered with, at once, when its call is held for the user.
pub fn waiting(number: u64) -> String {
    format!(
        "Waiting for the user's approval, request #{number}. This action has not happened; do \
         not assume it did. Continue with work that does not depend on it, or end your turn \
         saying you wait. The answer will be handed to you when the user gives it."
    )
}

/// What one line of a removal's held answer keeps of what it names, in characters.
const LOSS_CHARS: usize = 300;

/// What the agent is told of a removal held because it would lose something: the first lines of
/// its card, as the user reads them, so that it can save them or say why they can go. `None` for
/// any other request.
fn would_lose(request: &Request) -> Option<String> {
    let lines = match request.tool == "workspace" {
        true => words::losses(&request.says),
        false => &[],
    };
    if lines.is_empty() {
        return None;
    }
    let (mut shown, left) = words::first_losses(&words::loss_groups(lines));
    for line in shown.iter_mut().flat_map(|group| &mut group.lines) {
        line.said = mcp::cut(&line.said, LOSS_CHARS);
        line.commits = mcp::cut(&line.commits, LOSS_CHARS);
    }
    let more = match left {
        0 => String::new(),
        left => format!("({left} more on the user's card)\n"),
    };
    Some(format!(
        "The removal would take what is saved nowhere else, as the user's card says:\n{}{more}\
         Commit and push what is worth keeping, then ask for the removal again, or tell the user \
         why it can go.",
        words::losses_text(&shown)
    ))
}

/// The text a child is answered with, at once, when its call is held for its parent.
fn waiting_on_parent(number: u64) -> String {
    format!(
        "Waiting for approval, request #{number}: your parent decides whether it goes on to the \
         user. This action has not happened; do not assume it did. Continue with work that does \
         not depend on it, or end your turn saying you wait. The answer will be handed to you."
    )
}

/// Who holds an agent's requests: its parent, or the user for a root, for an agent an extension
/// launched, whose parent (the session it reads) has no say in what it does, and for a bot's
/// agent, whose bot answers none of the gate's requests.
fn holder(daemon: &Daemon, agent: &str) -> String {
    if crate::extensions::launched(daemon, agent).is_some() {
        return approval::USER.to_owned();
    }
    let agent = daemon.read(|store| store.agent(agent)).ok().flatten();
    if agent
        .as_ref()
        .is_some_and(|agent| crate::bots::is_bot_child(daemon, agent))
    {
        return approval::USER.to_owned();
    }
    agent
        // A child an agent of another machine launched: that agent, stood in for here, holds it,
        // whose machine is told, or gives it to the user while it is off. One stored before it had
        // its parent here is held by that agent's id.
        .and_then(|agent| {
            agent
                .parent
                .clone()
                .or_else(|| crate::across::caller_of(daemon, &agent, "child"))
        })
        .unwrap_or_else(|| approval::USER.to_owned())
}

/// Writes the request for a held call, or finds the one its call key already made, and answers
/// the agent at once. `card` is what it changes, in words, for the user; `deed` what it does, as
/// Flottille reads it (`mcp::deed`); `judgement` what the judge said of it, in Auto; `digest`, for a workspace's removal, the workspace's state read
/// before its card, and for an exception's ask what it covers (`approval::Scope`).
///
/// `masks`, read just before: nothing it writes is unmasked, and nothing waits here.
#[allow(clippy::too_many_arguments)]
pub fn ask(
    daemon: &Arc<Daemon>,
    grant: &Grant,
    tool: &str,
    args: &Value,
    key: Option<&str>,
    ask: gate::Ask,
    card: actions::Card,
    deed: Value,
    judgement: Option<Judgement>,
    digest: Option<String>,
    masks: &mcp::Masks,
) -> (Outcome, Option<u64>) {
    let place = place_of(grant.place.workspace.as_deref());
    // A call decided slowly (the judge) may come back after its agent left the place it was
    // decided in: it is not asked of the user for a place the agent no longer works in.
    let now = daemon
        .read(|store| store.agent(&grant.agent))
        .ok()
        .flatten()
        .map(|agent| place_of(agent.workspace.as_deref()));
    if now.is_some_and(|now| now != place) {
        return (Outcome::Refused(format!("refused: {}", left(&place))), None);
    }
    let leave = gate::asks_leave(&ask);
    let card = card.masked_with(masks);
    // The call as the bot made it, its project named again: the card says where it reads or acts.
    let arguments = crate::bots::unplaced(daemon, grant, tool, args);
    let asked = Request {
        number: 0,
        agent: grant.agent.clone(),
        call_key: key.map(str::to_owned),
        tool: tool.to_owned(),
        shown: {
            let mut shown = mcp::whole_with(&arguments, masks);
            // How another machine's daemon names its launch is no word of its bot's.
            if tool == "agent_launch"
                && let Some(shown) = shown.as_object_mut()
            {
                shown.remove("launch");
            }
            // What the window signs on Allow is the card's, whole.
            if actions::sets_about_for_all(tool, args) {
                for (key, text) in actions::about_fields(args) {
                    shown[key] = masks.text(&text).into();
                }
            }
            shown
        },
        // What the agent says of a connection's change is the user's to read, in `shown` alone: a
        // daemon of before performs the rest as it is.
        arguments: crate::extensions::family_arguments(tool, arguments),
        reasons: ask
            .reasons
            .iter()
            .map(|reason| masks.text(reason))
            .collect(),
        base: ask.class == gate::Class::Base,
        kind: kind_of(&card, ask.kind),
        says: card.says,
        judgement,
        held_by: holder(daemon, &grant.agent),
        forwards: Vec::new(),
        state: RequestState::Pending,
        decision: None,
        created_at: 0,
        decided_at: None,
        place: Some(place),
        digest,
        does: Some(card.does),
        deed: Some(mcp::whole_with(&deed, masks)),
    };
    // Two first messages of a pair at once ask the user once: the second finds the first's
    // request in the same lock that writes it.
    let bound = crate::bot_talk::held_under(daemon, &grant.agent);
    let written = daemon.write(|store| {
        if leave && let Some(number) = asking_leave(store, &asked)? {
            return Ok((Err(number), None));
        }
        let (request, event) = store.ask(&asked)?;
        // Its bound goes with it: allowed once the turn is over, it is done under it all the same.
        if let (Some(bound), Some(_)) = (&bound, &event) {
            store.lend_request(request.number, &json!(bound).to_string())?;
        }
        Ok((Ok(request), event))
    });
    let written = match written {
        Ok(Err(number)) => {
            let session = asked.arguments["session"].as_str().unwrap_or_default();
            let named = match daemon.read(|store| store.agent(session)) {
                Ok(Some(agent)) => tree::named(&agent),
                _ => format!("agent {session}"),
            };
            return (
                Outcome::Refused(match tool {
                    "session_read" => format!(
                        "refused: request #{number} already asks the user to let you read \
                         {named}; read it once its answer came"
                    ),
                    _ => format!(
                        "refused: request #{number} already asks the user to let you write to \
                         {named}; this message was not sent: send it once its answer came"
                    ),
                }),
                None,
            );
        }
        Ok(Ok(request)) => Ok(request),
        Err(error) => Err(error),
    };
    match written {
        Ok(request) if request.held_by == approval::USER => {
            let mut said = waiting(request.number);
            if tool == "connections" {
                // The keys it lacks that its agent asked for already are given with it.
                let keys = crate::extensions::family_keys(daemon, args);
                crate::vault::join_request(daemon, &grant.agent, request.number, &keys);
                // It is told up front what its vault entries must be.
                if let Some(note) = crate::extensions::family_held_note(daemon, args) {
                    said.push(' ');
                    said.push_str(&note);
                }
            }
            if let Some(lost) = would_lose(&request) {
                said.push_str("\n\n");
                said.push_str(&lost);
            }
            (Outcome::Held(said), Some(request.number))
        }
        Ok(request) => {
            tree::asks_parent(daemon, &request);
            // Its parent's machine is off: it went to the user at once.
            let users = daemon
                .read(|store| store.request(request.number))
                .ok()
                .flatten()
                .is_some_and(|request| request.held_by == approval::USER);
            let said = match users {
                true => waiting(request.number),
                false => waiting_on_parent(request.number),
            };
            (Outcome::Held(said), Some(request.number))
        }
        Err(error) => {
            eprintln!(
                "flottille daemon: agent {}: a request cannot be written: {error}",
                grant.agent
            );
            (
                Outcome::Refused(
                    "refused: the request for the user could not be made, so nothing was done; \
                     say so and go on with what does not depend on it"
                        .into(),
                ),
                None,
            )
        }
    }
}

/// The kind of a request with this card: what a call names is said in words, which every client
/// shows in place of the bare name.
fn kind_of(card: &actions::Card, asked: Kind) -> Kind {
    match card.pin {
        Some(_) => Kind::Action,
        None => asked,
    }
}

/// The request that already asks the user's leave for the pair `asked` asks it for, other than
/// the one its own call key made: pending, or allowed and still being performed, since the leave
/// is kept only once its first message went.
fn asking_leave(store: &Store, asked: &Request) -> flottille_core::Result<Option<u64>> {
    Ok(store
        .pending_requests(approval::USER)?
        .into_iter()
        .chain(store.unsettled_requests()?)
        .find(|request| {
            // One leave covers reading and writing across projects: a read and a message for the
            // same pair are one card.
            request.agent == asked.agent
                && matches!(request.tool.as_str(), "session_send" | "session_read")
                && request.arguments["session"] == asked.arguments["session"]
                && request
                    .reasons
                    .iter()
                    .any(|reason| reason == gate::LEAVE || reason == gate::READ_LEAVE)
                && (request.call_key.is_none() || request.call_key != asked.call_key)
        })
        .map(|request| request.number))
}

/// An agent's place as a request keeps it: `main`, or `workspace <name>`.
fn place_of(workspace: Option<&str>) -> String {
    match workspace {
        Some(name) => format!("workspace {name}"),
        None => "main".into(),
    }
}

/// Why a request asked in `place` is not done once its agent works elsewhere.
fn left(place: &str) -> String {
    format!("not run: asked in the {place}, which you have left; ask again if it is still needed")
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct List {
    /// A root, or any agent of its tree: every request of the tree that reached the user.
    #[serde(default)]
    tree: Option<String>,
    /// Without `tree`: the page after this place.
    #[serde(default)]
    cursor: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Show {
    number: u64,
    /// Where the part asked starts, as `next` of the one before said; its start when left out.
    #[serde(default)]
    from: usize,
}

/// The bytes one part of a request's text takes at most, as JSON: far under a frame of the link.
const PART_BYTES: usize = 256 * 1024;

/// The part of `text` from the byte `from`, and where the next one starts: `None` for a `from`
/// that is no place of it.
fn part_of(text: &str, from: usize) -> Option<(&str, Option<usize>)> {
    let rest = text.get(from..)?;
    let mut bytes = 0;
    for (at, character) in rest.char_indices() {
        // What JSON escapes takes six bytes at most.
        bytes += match character {
            '"' | '\\' => 2,
            c if c.is_control() => 6,
            c => c.len_utf8(),
        };
        if bytes > PART_BYTES {
            return Some((&rest[..at], Some(from + at)));
        }
    }
    Some((rest, None))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Approve {
    number: u64,
    /// For a workspace's removal: removed even with what would be lost.
    #[serde(default)]
    discard: bool,
    /// For a workspace's removal: the labels of the teardown steps to run, in place of those the
    /// card checked.
    #[serde(default)]
    steps: Option<Vec<String>>,
    /// The words the answer is to (`words` of the request as it was shown): refused once it says
    /// something else. A client of before names none.
    #[serde(default)]
    words: Option<String>,
    /// For a connection's `add` or `edit`: the keys it names that the vault lacks, which the user
    /// typed. Read by hand (`connections::requests`): no refusal repeats one.
    #[serde(default)]
    keys: Value,
    /// For a connection's `add` or `edit`: what it needs of the entries that exist, as
    /// `connection.proposed` said it (`allows`) and the user read it.
    #[serde(default)]
    allow: Vec<Value>,
    /// The user is in front of it: a locked keyring may ask them to open it, for `keys`.
    #[serde(default)]
    unlock: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Deny {
    number: u64,
}

/// The `approval.*` methods (`docs/protocol.md`).
pub async fn call(daemon: Arc<Daemon>, method: &str, params: Value) -> Answer {
    let params = if params.is_null() { json!({}) } else { params };
    match method {
        "approval.list" => {
            let List { tree, cursor } = serde_json::from_value(params)?;
            let requests = match tree {
                None => {
                    crate::fits::made_place(cursor.as_deref())?;
                    let waiting = daemon.read(|store| store.pending_requests(approval::USER))?;
                    let count = waiting.len();
                    let page = crate::fits::page(
                        waiting,
                        cursor.as_deref(),
                        |request| crate::fits::made_at(request.number, ""),
                        |request| card(&daemon, request),
                    );
                    let mut answer = crate::fits::answer("requests", page);
                    answer["waiting"] = count.into();
                    return Ok(answer);
                }
                Some(agent) => {
                    let found = daemon.read(|store| store.agent(&agent))?.ok_or_else(|| {
                        Failure::new("not-found", format!("there is no agent {agent}"))
                    })?;
                    // The sessions its tree launched are its tree's, as `agent.tree` shows them:
                    // what they ask the user is asked on its page (#1696).
                    let root = tree::root_of(&daemon, &found.id);
                    let ids = tree::ids_with_launches(&daemon, &root)?;
                    daemon.read(|store| store.requests_reaching(approval::USER, &ids))?
                }
            };
            // Those that wait first, the oldest that fit in one answer (`fits`); then, of the
            // decided ones, the latest that fit in what is left: they never push out one that
            // waits (#2217).
            let (waiting, decided): (Vec<Request>, Vec<Request>) = requests
                .into_iter()
                .partition(|request| request.state == RequestState::Pending);
            let count = waiting.len();
            let mut requests: Vec<Value> = waiting
                .iter()
                .map(|request| card(&daemon, request))
                .collect();
            let mut more = crate::fits::fit(&mut requests, 0, crate::fits::Keep::First);
            let mut room = crate::fits::PAGE_BYTES
                .saturating_sub(requests.iter().map(|r| r.to_string().len() + 1).sum());
            let mut after = Vec::new();
            for request in decided.iter().rev() {
                let said = card(&daemon, request);
                let size = said.to_string().len() + 1;
                if more || size > room {
                    more = true;
                    break;
                }
                room -= size;
                after.push(said);
            }
            requests.extend(after.into_iter().rev());
            Ok(json!({"requests": requests, "waiting": count, "more": more}))
        }
        "approval.show" => {
            let Show { number, from } = serde_json::from_value(params)?;
            let request = daemon
                .read(|store| store.request(number))?
                .filter(|request| request.held_by == approval::USER)
                .ok_or_else(|| {
                    Failure::new("not-found", format!("no request #{number} reached you"))
                })?;
            let text = request.whole();
            let (part, next) = part_of(&text, from).ok_or_else(|| {
                Failure::new(
                    "invalid-params",
                    format!("request #{number} has no part {from}"),
                )
            })?;
            Ok(
                json!({"number": number, "text": part, "next": next, "bytes": text.len(),
                "words": request.words()}),
            )
        }
        "approval.approve" => {
            let asked: Approve = serde_json::from_value(params)?;
            // Each boxed: every method is served by one future, whose size a thread's stack holds.
            let (keys, allow) = (asked.keys.clone(), asked.allow.clone());
            let no_key = keys.is_null() || keys.as_object().is_some_and(|keys| keys.is_empty());
            if no_key && allow.is_empty() {
                return Box::pin(decide_steps(&daemon, asked)).await;
            }
            let request = daemon
                .read(|store| store.request(asked.number))?
                .filter(|request| {
                    request.held_by == approval::USER && request.state == RequestState::Pending
                });
            let Some(request) = request else {
                // Refused by the decision, which says why: no key is kept for it.
                return Box::pin(decide_steps(&daemon, asked)).await;
            };
            // The daemon's own work: a client that goes away never leaves a key without its
            // connection.
            crate::daemon::uncut(async move {
                let given = (keys, allow, asked.unlock);
                let accept = Box::pin(decide_steps(&daemon, asked));
                Box::pin(crate::extensions::family_given(
                    &daemon, &request, given, accept,
                ))
                .await
            })
            .await
        }
        "approval.deny" => {
            let asked: Deny = serde_json::from_value(params)?;
            decide(&daemon, asked.number, Decision::Deny, false, None, None).await
        }
        method => Err(Failure::new(
            "unknown-method",
            format!("unknown method `{method}`"),
        )),
    }
}

/// The user's approval, `steps` choosing the teardown steps of a workspace's removal, or the
/// setup steps of a workspace's creation: refused for any other request, and for a label with no
/// step, before anything is decided.
async fn decide_steps(daemon: &Arc<Daemon>, asked: Approve) -> Answer {
    let Approve {
        number,
        discard,
        steps,
        words,
        ..
    } = asked;
    let Some(steps) = steps else {
        return decide(daemon, number, Decision::Once, discard, None, words).await;
    };
    let request = daemon
        .read(|store| store.request(number))?
        .ok_or_else(|| Failure::new("not-found", format!("there is no request #{number}")))?;
    if request.state != RequestState::Pending {
        return Err(already(&request));
    }
    let creates = creates_a_workspace(&request);
    if !creates && !removes_a_workspace(&request) {
        return Err(Failure::refused(format!(
            "steps answer only a request that creates or removes a workspace, and request \
             #{number} ({}) does neither: approve it without steps",
            request.tool
        )));
    }
    let agent = daemon
        .read(|store| store.agent(&request.agent))?
        .ok_or_else(|| Failure::new("not-found", "the agent that asked no longer exists"))?;
    if creates {
        // The setup of the project the workspace is made in, the caller's own or the one named.
        let project = request.arguments["project"]
            .as_str()
            .filter(|project| !project.trim().is_empty())
            .unwrap_or(&agent.project);
        let project = crate::projects::load_project(daemon, project)?;
        crate::workspaces::chosen_setup(&project, Some(&steps))?;
        return decide(daemon, number, Decision::Once, discard, Some(steps), words).await;
    }
    let name = request.arguments["name"]
        .as_str()
        .map(str::to_owned)
        .or(agent.workspace.clone());
    if let Some(name) = name
        && let Some(workspace) = daemon.read(|store| store.workspace(&agent.project, &name))?
    {
        crate::workspaces::chosen_teardown(&workspace, Some(&steps))?;
    }
    decide(daemon, number, Decision::Once, discard, Some(steps), words).await
}

/// A request as a client's card reads it: with the `routine` it is asked for (`{id, name}`), when a
/// run a bot leads asks it, so that the card names it whatever its session is called.
fn card(daemon: &Daemon, request: &Request) -> Value {
    let mut said = request.to_json();
    if let Ok(Some(routine)) = daemon.read(|store| store.asks_for_routine(&request.agent)) {
        said["routine"] = routine;
    }
    said
}

/// The refusal of an answer to words the request no longer says, with what it says now.
fn said_otherwise(request: &Request) -> Failure {
    let card = request.to_json();
    let says: Vec<&str> = card["says"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    Failure::refused(format!(
        "request #{} says something else since you read it, and still waits: read it again. It \
         now says: {}",
        request.number,
        says.join("; ")
    ))
}

/// The user's decision: refused for a request they do not hold, and one already decided. A denial is answered to the agent now; an allowed
/// request is performed in the background, and the user is answered once it is decided. `discard`
/// answers only a workspace's removal.
async fn decide(
    daemon: &Arc<Daemon>,
    number: u64,
    decision: Decision,
    discard: bool,
    steps: Option<Vec<String>>,
    words: Option<String>,
) -> Answer {
    let request = daemon
        .read(|store| store.request(number))?
        .ok_or_else(|| Failure::new("not-found", format!("there is no request #{number}")))?;
    if request.held_by != approval::USER {
        return Err(Failure::refused(format!(
            "request #{number} is held by agent {}: it reaches you only if that agent forwards it",
            request.held_by
        )));
    }
    if request.state != RequestState::Pending {
        return Err(already(&request));
    }
    // A removal is allowed as this Flottille says it, never as an older one did.
    let request = match decision != Decision::Deny
        && removes_a_workspace(&request)
        && request.created_at < daemon.started_at
    {
        true => {
            reword(daemon, &request).await;
            let now = daemon
                .read(|store| store.request(number))?
                .unwrap_or_else(|| request.clone());
            // A client of before, which names no words, may show the old ones.
            if words.is_none() && now.says != request.says {
                return Err(said_otherwise(&now));
            }
            now
        }
        false => request,
    };
    // Accept waits, the request held, until the vault entries it names exist.
    if decision != Decision::Deny
        && request.tool == "connections"
        && let Some(why) = crate::extensions::family_waits(daemon, &request.arguments)
    {
        return Err(Failure::refused(why));
    }
    // Allowed so, it would be refused and asked again, for ever (#2217): it still waits.
    if decision != Decision::Deny
        && !discard
        && removes_a_workspace(&request)
        && !flottille_protocol::words::losses(&request.says).is_empty()
    {
        return Err(Failure::refused(format!(
            "request #{number} removes a workspace with what its card says would be lost, so a \
             plain Allow would remove nothing: allow it with discard (`flottille approve \
             {number} --discard`), or deny it"
        )));
    }
    if discard && !removes_a_workspace(&request) {
        return Err(Failure::refused(format!(
            "discard answers only a request that removes a workspace, and request #{number} \
             ({}) removes none: approve it without discard",
            request.tool
        )));
    }
    // What is lost for good is lost on words the user read, which only they can name.
    if discard && words.is_none() {
        return Err(Failure::refused(format!(
            "an answer that discards says which words it answers, and this client names none: \
             update it, or answer with `flottille approve {number} --discard`"
        )));
    }
    // Compared in the same lock as the decision: nothing is said otherwise in between.
    let decided = daemon.write(|store| {
        if let Some(now) = store.request(number)?
            && now.state == RequestState::Pending
            && match &words {
                Some(words) => now.words() != *words,
                // One asked again keeps its number: an Allow that names no words may be to what
                // it said before. A denial does nothing either way.
                None => decision != Decision::Deny && asked_again(&now.reasons),
            }
        {
            return Ok((Err(now), None));
        }
        Ok(match store.decide(number, decision, approval::USER)? {
            Some((request, event)) => (Ok(Some(request)), Some(event)),
            None => (Ok(None), None),
        })
    })?;
    let decided = decided.map_err(|now| said_otherwise(&now))?;
    let Some(request) = decided else {
        // Decided meanwhile.
        let request = daemon
            .read(|store| store.request(number))?
            .unwrap_or(request);
        return Err(already(&request));
    };
    // The steps the user chose are those the removal or the creation runs, whatever the agent
    // asked.
    let request = match steps {
        Some(steps) => {
            let mut request = request;
            request.arguments["steps"] = json!(steps);
            request
        }
        None => request,
    };
    // Another machine's launch: its answer is for no agent of this machine.
    if let Some(launch) = crate::launches::held_by_request(daemon, number) {
        // The daemon's, not the call's: a window that goes away does not cut it.
        let allowed = decision != Decision::Deny;
        let decided = crate::launches::decided(daemon.clone(), launch, request.clone(), allowed);
        if let Err(error) = tokio::spawn(decided).await {
            eprintln!("flottille daemon: request #{number}: its answer failed: {error}");
            // Held, it would wait for the next start of the daemon.
            crate::launches::interrupted(daemon, &request, "Flottille failed there to set it up");
        }
        return Ok(json!({"request": request.to_json()}));
    }
    // After a launch: its caller there is told by the launch's answer, never as a lead.
    crate::subscriptions::request_answered(
        daemon,
        &request.agent,
        crate::subscriptions::kind_of(&request.tool),
        number,
        answered_again(&request),
        &crate::subscriptions::request_said(&request),
        match decision {
            Decision::Deny => "denied it",
            _ => "allowed it",
        },
    );
    if decision == Decision::Deny {
        let body = match asked_again(&request.reasons) {
            false => format!(
                "Request #{number} ({}) was refused by the user. Nothing was done.",
                request.tool
            ),
            // Its first try may have stopped the commands of a workspace.
            true => format!(
                "Request #{number} ({}) was refused by the user, who had allowed it before it \
                 changed. It was not done.",
                request.tool
            ),
        };
        let body = body + &crate::bot_models::told_denied(daemon, &request);
        store_answer(daemon, &request, "refused", &body);
    } else if request.tool == "connections" {
        // A connection's write is waited for, as the user's own Save is: the answer says whether
        // the connection now waits for the user's review, so that the window leads into it. The
        // task is the daemon's, not the call's: a window that goes away does not cancel it.
        let settled = tokio::spawn(settle(daemon.clone(), request.clone(), discard)).await;
        let mut answer = json!({"request": request.to_json()});
        if let Ok((outcome, body, connection)) = settled {
            // What the write came to, said as it is: a write that failed is not "being saved".
            answer["outcome"] = json!(outcome);
            if outcome != "done" {
                answer["failure"] = json!(body);
            }
            if let Some(connection) = connection {
                answer["connection"] = connection;
            }
        }
        return Ok(answer);
    } else {
        tokio::spawn(settle(daemon.clone(), request.clone(), discard));
    }
    Ok(json!({"request": request.to_json()}))
}

/// When a request that had been asked again was answered: another answer than the one its leads
/// were told.
pub fn answered_again(request: &Request) -> Option<u64> {
    request.decided_at.filter(|_| asked_again(&request.reasons))
}

fn removes_a_workspace(request: &Request) -> bool {
    request.tool == "workspace" && request.arguments["action"] == "remove"
}

/// The numbers of the setup steps of a creation the user's answer checked and the agent's call
/// did not, as the gate numbers them (their place in the setup): none for any other request, and
/// when the answer chose none.
fn added_steps(daemon: &Daemon, agent: &Agent, request: &Request) -> Vec<usize> {
    if !creates_a_workspace(request) {
        return Vec::new();
    }
    let Ok(Some(asked)) = daemon.read(|store| store.request(request.number)) else {
        return Vec::new();
    };
    let project = request.arguments["project"]
        .as_str()
        .filter(|project| !project.trim().is_empty())
        .unwrap_or(&agent.project);
    let Ok(project) = crate::projects::load_project(daemon, project) else {
        return Vec::new();
    };
    let chosen = |arguments: &Value| {
        let steps: Option<Vec<String>> =
            serde_json::from_value(arguments["steps"].clone()).unwrap_or_default();
        crate::workspaces::chosen_setup(&project, steps.as_deref()).unwrap_or_default()
    };
    let (theirs, ours) = (chosen(&asked.arguments), chosen(&request.arguments));
    ours.iter()
        .zip(theirs.iter().chain(std::iter::repeat(&false)))
        .enumerate()
        .filter(|(_, (ours, theirs))| **ours && !**theirs)
        .map(|(at, _)| at + 1)
        .collect()
}

/// A request that makes a workspace, and plays the setup steps the user's answer may choose.
fn creates_a_workspace(request: &Request) -> bool {
    match request.tool.as_str() {
        "workspace" => request.arguments["action"] == "create",
        "agent_launch" => {
            request.arguments["new_workspace"].is_string()
                && request.arguments["workspace"].is_null()
        }
        _ => false,
    }
}

fn already(request: &Request) -> Failure {
    Failure::refused(format!(
        "request #{} is already decided: it was {}",
        request.number,
        request.state.as_str()
    ))
}

tokio::task_local! {
    /// The number of the request whose call is performed now.
    static PERFORMING: u64;
}

/// The request the user allowed whose call is performed now, if this is one.
pub fn performing() -> Option<u64> {
    PERFORMING.try_with(|number| *number).ok()
}

/// Checks an allowed request again, performs it, and stores its answer.
///
/// A connection's write answers what became of the connection (`family_settled`), and how the
/// write ended.
async fn settle(
    daemon: Arc<Daemon>,
    request: Request,
    discard: bool,
) -> (&'static str, String, Option<Value>) {
    // Its card made again, its verdict and the call itself: all under the bound it was held under.
    let performed = PERFORMING.scope(
        request.number,
        Box::pin(performed(&daemon, &request, discard)),
    );
    let (outcome, body, pictures) = crate::bot_talk::under(&daemon, &request, performed).await;
    // The agent still waits: it is answered once the user is.
    if outcome != WAITS_AGAIN {
        store_answer_with(&daemon, &request, outcome, &body, &pictures);
    }
    let connection = match request.tool == "connections" {
        true => crate::extensions::family_settled(&daemon, &request, outcome == "done"),
        false => None,
    };
    (outcome, body, connection)
}

/// The agent of an allowed request, while it may still be performed: why not otherwise.
fn still_to_perform(daemon: &Daemon, request: &Request) -> Result<Agent, String> {
    let agent = match daemon.read(|store| store.agent(&request.agent)) {
        Ok(Some(agent)) => agent,
        Ok(None) => return Err("the agent that asked no longer exists.".into()),
        Err(error) => return Err(format!("{error}.")),
    };
    if agent.state.is_final() {
        return Err("the agent that asked has ended.".into());
    }
    if let Some(place) = &request.place
        && *place != place_of(agent.workspace.as_deref())
    {
        return Err(format!("{}.", left(place)));
    }
    if let Some(why) = crate::workspaces::being_removed(daemon, &agent.id, &request.tool) {
        return Err(format!("{why}."));
    }
    Ok(agent)
}

/// The grant the call of `request` is played with: its agent's, or for a caller of another machine
/// the one its call was played with.
fn grant_for(daemon: &Arc<Daemon>, agent: &Agent, request: &Request) -> Result<mcp::Grant, String> {
    match crate::across::is_stand_in(&agent.id) {
        true => Ok(crate::across::stand_in_grant_for(
            daemon,
            agent,
            crate::across::removal_launch(request.call_key.as_deref()),
            &request.tool,
            &request.arguments,
        )),
        false => mcp::grant_of(daemon, agent),
    }
}

/// Says again the cards of the removals that waited when the daemon started, each on its own: one
/// whose repository is stuck delays no other.
pub fn reword_at_start(daemon: &Arc<Daemon>) {
    let waiting = daemon
        .read(|store| store.pending_requests(approval::USER))
        .unwrap_or_default();
    for request in waiting.into_iter().filter(removes_a_workspace) {
        let daemon = daemon.clone();
        tokio::spawn(async move { reword(&daemon, &request).await });
    }
}

/// Says again the card of the removal `request` asks, made before this daemon started: one an
/// older Flottille worded otherwise would be refused as changed once allowed, though its workspace
/// is as it was (#2217). One whose workspace is no longer in the state it was asked in is left as
/// it is.
async fn reword(daemon: &Arc<Daemon>, request: &Request) {
    let said = crate::workspaces::looked_once(crate::bot_talk::under(
        daemon,
        request,
        said_now(daemon, request),
    ));
    let Some((says, digest)) = said.await else {
        return;
    };
    let written = daemon.write(|store| {
        let event = store.reword_request(request.number, &says, &digest)?;
        Ok(((), event))
    });
    if let Err(error) = written {
        eprintln!("flottille daemon: request #{}: {error}", request.number);
    }
}

/// What the removal `request` asks says now, and its workspace's state, when that is the one it
/// was asked in.
async fn said_now(daemon: &Arc<Daemon>, request: &Request) -> Option<(Vec<String>, String)> {
    let agent = still_to_perform(daemon, request).ok()?;
    let grant = Arc::new(grant_for(daemon, &agent, request).ok()?);
    let (grant, arguments) =
        match crate::bots::placed(daemon, &grant, &request.tool, &request.arguments) {
            Some((placed, arguments)) => (Arc::new(placed), arguments),
            None => (grant, request.arguments.clone()),
        };
    let masks = mcp::Masks::read(&grant.place).await.ok()?;
    let states = actions::removal_states(daemon, &grant, &arguments).await?;
    let asked = request.digest.as_ref()?;
    // A state named before #2217 left out what is in no repository, which the card named, each
    // file on its own line: the same files are the same state.
    let before = || {
        let named: BTreeSet<&str> = request
            .says
            .iter()
            .filter_map(|said| said.strip_suffix(" is in no repository"))
            .collect();
        let loose: Vec<String> = states.loose.iter().map(|path| masks.text(path)).collect();
        *asked == states.before && named == loose.iter().map(String::as_str).collect()
    };
    if *asked != states.digest && !before() {
        return None;
    }
    let card = actions::prepared(daemon, &grant, &request.tool, &arguments)
        .await
        .ok()?;
    let card = card.masked_with(&masks);
    Some((card.says, states.digest))
}

/// The outcome of an allowed request that waits for the user again (`ask_again`).
const WAITS_AGAIN: &str = "asked_again";

/// Whether what the call of `request` does, as `card` says it now, is no longer what the user
/// allowed: never whether the card reads the same, which a session's title changes.
fn does_otherwise(request: &Request, card: &actions::Card) -> bool {
    match &request.does {
        Some(does) => card.does != *does,
        // Asked before that was kept: its words are compared, unless they only say its arguments.
        None => {
            !card.does.is_empty()
                && actions::compared(&card.says) != actions::compared(&request.says)
        }
    }
}

/// Why a call allowed cannot be judged again.
fn why_of(outcome: Outcome, masks: &mcp::Masks) -> String {
    let (Outcome::Refused(why)
    | Outcome::Invalid(why)
    | Outcome::Failed(why)
    | Outcome::Unknown(why)
    | Outcome::Held(why)
    | Outcome::Done(why)) = outcome;
    masks.text(&why)
}

/// A call as it is now, made as when it was asked (`mcp::played_through`).
struct Now {
    /// Masked.
    card: actions::Card,
    /// The gate's, with the exception asked for it, if one still is.
    verdict: Verdict,
    /// What it starts first.
    first: Vec<String>,
    /// What that exception would cover.
    scope: Option<String>,
    /// What masks the words of its verdict, as it masked its card.
    masks: mcp::Masks,
}

/// The call `tool` as it is now, asked with the exception `why` when it was asked with one; or why
/// it is refused.
async fn card_now(
    daemon: &Arc<Daemon>,
    grant: &Arc<Grant>,
    tool: &str,
    arguments: &Value,
    why: Option<&str>,
) -> Result<Now, String> {
    // Read first: nothing waits between what is found here and what the caller does of it.
    let masks = mcp::Masks::read(&grant.place)
        .await
        .map_err(|why| format!("{why}."))?;
    let (mut verdict, first) = mcp::judged_off(daemon, grant, tool, arguments).await;
    let mut scope = None;
    if let Some(why) = why {
        let judged = verdict.clone();
        let asked =
            crate::exceptions::asked(daemon, grant, tool, arguments, judged, why, true).await;
        // What held it is gone: it is the call the gate judged, with no exception.
        if !matches!(&asked.0, Verdict::Deny(why) if crate::exceptions::needless(why)) {
            (verdict, scope) = asked;
        }
    }
    if let Verdict::Deny(why) = &verdict {
        return Err(masks.text(why));
    }
    let mut card = match actions::prepared(daemon, grant, tool, arguments).await {
        Ok(card) => card,
        Err(refused) => return Err(why_of(refused, &masks)),
    };
    if tool == "forge" {
        // One the gate lets through was asked for its exception: its card is made as it was.
        let mut lifted = gate::Ask {
            reasons: Vec::new(),
            base: 0,
            class: gate::Class::Judge,
            kind: Kind::Call,
            pin: None,
        };
        let ask = match &mut verdict {
            Verdict::Ask(ask) => ask,
            _ => &mut lifted,
        };
        if let Err(refused) = actions::read_before(daemon, grant, arguments, ask, &mut card).await {
            return Err(why_of(refused, &masks));
        }
    }
    Ok(Now {
        card: card.masked_with(&masks),
        verdict,
        first,
        scope,
        masks,
    })
}

/// The request `number` as its call would be asked now, made as when it was first asked
/// (`mcp::served`), of the arguments its agent gave; or why it cannot be asked.
async fn as_now(daemon: &Arc<Daemon>, number: u64) -> Result<Request, String> {
    let request = daemon
        .read(|store| store.request(number))
        .map_err(|error| format!("{error}."))?
        .ok_or_else(|| format!("there is no request #{number}."))?;
    let agent = still_to_perform(daemon, &request)?;
    let grant = Arc::new(grant_for(daemon, &agent, &request)?);
    let tool = request.tool.as_str();
    let (grant, arguments) = match crate::bots::placed(daemon, &grant, tool, &request.arguments) {
        Some((placed, arguments)) => (Arc::new(placed), arguments),
        None => (grant, request.arguments.clone()),
    };
    let removes = removes_a_workspace(&request);
    let excepted = crate::exceptions::granted_by(&request.reasons).map(|(_, why)| why);
    // Read before its card, so that anything written since tells.
    let read = crate::workspaces::looked_once(async {
        let digest = match removes {
            true => actions::removal_digest(daemon, &grant, &arguments).await,
            false => request.digest.clone(),
        };
        let now = card_now(daemon, &grant, tool, &arguments, excepted.as_deref()).await;
        (digest, now)
    });
    let (digest, now) = read.await;
    let Now {
        card,
        verdict,
        first,
        scope,
        masks,
    } = now?;
    let lasts = match &verdict {
        Verdict::Ask(ask) => gate::deeds::lasts(ask),
        _ => None,
    };
    let deed = mcp::deed(daemon, &grant, tool, &arguments, &first, lasts).await;
    let (mut reasons, base, digest) = match verdict {
        Verdict::Deny(why) => return Err(masks.text(&why)),
        // Nothing its exception lifted holds it any more: it asks none.
        Verdict::Allow if excepted.is_some() => (Vec::new(), request.base, None),
        Verdict::Allow => (request.reasons.clone(), request.base, digest),
        Verdict::Ask(mut ask) => {
            if removes && actions::removal_loses(&card.says) {
                mcp::losing(&mut ask);
            }
            let reasons = ask
                .reasons
                .iter()
                .map(|reason| masks.text(reason))
                .collect();
            let digest = match (scope, ask.pin) {
                (Some(scope), _) => Some(scope),
                (None, Some(pin)) if !removes => Some(pin),
                (None, None) if excepted.is_some() => None,
                _ => digest,
            };
            (reasons, ask.class == gate::Class::Base, digest)
        }
    };
    let kind = kind_of(&card, request.kind);
    let digest = card.pin.or(digest);
    reasons.retain(|reason| !reason.starts_with(ASKED_AGAIN));
    // For whom it is asked, as when it was held.
    if let Some(by) = crate::bot_talk::held_by(daemon, &agent.id)
        && !reasons.contains(&by)
    {
        reasons.push(by);
    }
    reasons.push(ASKED_AGAIN.into());
    Ok(Request {
        says: card.says,
        does: Some(card.does),
        deed: Some(mcp::whole_with(&deed, &masks)),
        kind,
        reasons,
        base,
        digest,
        ..request
    })
}

/// The user allowed something else than what the call would do now: nothing is done, and the
/// request waits for them again with its new card, its agent told nothing. One that can no longer
/// be asked is answered `why`. `unsaid`: its card does not say why by itself, so its last reason
/// does.
async fn ask_again(
    daemon: &Arc<Daemon>,
    number: u64,
    tool: &str,
    unsaid: bool,
    why: String,
) -> (&'static str, String, Vec<String>) {
    let why = match as_now(daemon, number).await {
        Ok(mut asked) => {
            // It is not decided any more: no new call is to be made.
            let still = why.replace(crate::workspaces::DECIDED, "");
            if unsaid && let Some(last) = asked.reasons.last_mut() {
                // What it would do now is what its card says.
                let said = still.split("; it would now: ").next().unwrap_or_default();
                last.push_str(&format!(": {said}"));
            }
            let written = daemon.write(|store| {
                let event = store.ask_again(&asked)?;
                Ok((event.is_some(), event))
            });
            match written {
                Ok(true) => {
                    let body = format!(
                        "Request #{number} ({tool}) was not executed and waits for you again: \
                         {still}"
                    );
                    return (WAITS_AGAIN, body, Vec::new());
                }
                Ok(false) => why,
                Err(error) => format!("{error}."),
            }
        }
        Err(why) => why,
    };
    (
        "not_executed",
        format!("Request #{number} ({tool}) was not executed: {why}"),
        Vec::new(),
    )
}

/// An allowed call refused `why` where it was done. A removal whose workspace changed since it was
/// checked, up to its own last look, is asked again: nothing of it had begun. Any other call was
/// checked before it was made, and may have done a part of it: it is not executed.
async fn refused_or_asked_again(
    daemon: &Arc<Daemon>,
    request: &Request,
    why: String,
) -> (&'static str, String, Vec<String>) {
    let changed = removes_a_workspace(request)
        // Asked again once it had begun, its teardown would run twice.
        && !why.contains(crate::workspaces::BEGUN)
        && as_now(daemon, request.number).await.is_ok_and(|now| {
            let card = actions::Card {
                says: now.says,
                does: now.does.unwrap_or_default(),
                pin: None,
            };
            does_otherwise(request, &card) || now.digest != request.digest
        });
    match changed {
        true => ask_again(daemon, request.number, &request.tool, true, why).await,
        false => (
            "not_executed",
            format!(
                "Request #{} ({}) was not executed: {why}",
                request.number, request.tool
            ),
            Vec::new(),
        ),
    }
}

/// What became of an allowed request: its outcome's word, the answer's text, masked, and the
/// pictures the answer carries (files of the agent's folder of images).
async fn performed(
    daemon: &Arc<Daemon>,
    request: &Request,
    discard: bool,
) -> (&'static str, String, Vec<String>) {
    let (number, tool) = (request.number, request.tool.as_str());
    let not_executed = |why: String| {
        (
            "not_executed",
            format!("Request #{number} ({tool}) was not executed: {why}"),
            Vec::new(),
        )
    };
    let agent = match still_to_perform(daemon, request) {
        Ok(agent) => agent,
        Err(why) => return not_executed(why),
    };
    let grant = match grant_for(daemon, &agent, request) {
        Ok(grant) => Arc::new(grant),
        Err(why) => return not_executed(format!("{why}.")),
    };
    if !grant.tools.contains(&tool) {
        return not_executed(format!("the agent has no tool {tool}."));
    }
    crate::across::bot_again(daemon, &agent.id, tool, &request.arguments);
    // A bot's call in a project of its scope is played there, as it was held: its project's
    // main checkout and its arguments without the project (`bots::placed`).
    let (grant, arguments) = match crate::bots::placed(daemon, &grant, tool, &request.arguments) {
        Some((placed, arguments)) => (Arc::new(placed), arguments),
        None => (grant, request.arguments.clone()),
    };
    let excepted = crate::exceptions::granted_by(&request.reasons).map(|(_, why)| why);
    // The situation may have changed since the request was made. A creation is judged with the
    // setup steps the user's answer chose: a line refused outright is still refused.
    let about = actions::sets_about_for_all(tool, &arguments);
    let (card, verdict, first, scope, masks) = match about {
        // Its card says what the values were, which the user's device changed already.
        true => {
            let masks = match mcp::Masks::read(&grant.place).await {
                Ok(masks) => masks,
                Err(why) => return not_executed(format!("{why}.")),
            };
            let (verdict, first) = mcp::judged_off(daemon, &grant, tool, &arguments).await;
            (None, verdict, first, None, masks)
        }
        false => match card_now(daemon, &grant, tool, &arguments, excepted.as_deref()).await {
            Ok(now) => (Some(now.card), now.verdict, now.first, now.scope, now.masks),
            Err(why) => return not_executed(why),
        },
    };
    // What it would act on now, or what its exception would cover, told apart exactly.
    let pin = match &verdict {
        Verdict::Ask(ask) if excepted.is_none() => ask.pin.clone(),
        _ => scope,
    };
    // Its card states what is on the disk too, which changes while the request waits: the files it
    // takes, whether git keeps them. Read again, it is what the user allowed or it is asked again. A
    // service it no longer has to start is less of the same.
    let stated = match &request.deed {
        Some(read) => {
            let lasts = read["lasts"].as_str();
            let starts = gate::deeds::allowed_first(read, &first);
            let now = mcp::deed(daemon, &grant, tool, &arguments, &starts, lasts).await;
            crate::bot_models::same_deed(read, &mcp::whole_with(&now, &masks))
        }
        None => true,
    };
    let added = added_steps(daemon, &agent, request);
    // A connection's write compares once more, where it writes, what it does with what the user
    // read: the words go with it.
    let first = match tool {
        "connections" => request.says.clone(),
        _ => first,
    };
    let changed = match verdict {
        Verdict::Deny(why) => return not_executed(masks.text(&why)),
        Verdict::Ask(ask) => {
            let new: Vec<String> = ask
                .reasons
                .iter()
                .map(|reason| masks.text(reason))
                .filter(|reason| {
                    let same = |read: &String| crate::exceptions::same_reason(read, reason);
                    !request.reasons.iter().any(same)
                })
                // A setup step the user's answer added asks for what the user just gave, the
                // step read on the card, which is held to below.
                .filter(|reason| {
                    !crate::actions::setup_reason_of(reason).is_some_and(|n| added.contains(&n))
                })
                .collect();
            (!new.is_empty()).then(|| {
                format!(
                    "the situation changed since you allowed it: {}",
                    new.join("; ")
                )
            })
        }
        Verdict::Allow => None,
    };
    // What the user allowed is the line it named as they read it, whatever the gate says of the one
    // it names now. One asked before that was kept has none, and is asked again too.
    if let Some(card) = &card
        && actions::renamed(request.digest.as_deref(), card.pin.as_deref())
    {
        let why = format!(
            "{} changed since the user allowed it",
            actions::names(tool, &arguments)
        );
        return ask_again(daemon, number, tool, true, why).await;
    }
    if let Some(why) = changed {
        return ask_again(daemon, number, tool, false, why).await;
    }
    // What the user allowed is what the call did as they read it: one that does something else
    // meanwhile (its command was edited, its skill removed) is asked again. A verdict on a pull
    // request is read on its head, a ticket goes in the milestone its card named, not one merely
    // named so now, a reply goes out with the quote it showed, a worklog is changed as it was.
    if let Some(card) = &card
        && does_otherwise(request, card)
    {
        // The words of a review are the agent's own: only the head can differ.
        let why = match gate::decides_a_review(tool, &arguments) {
            true => "new commits came since the user allowed it",
            false => "what it does changed since the user allowed it",
        };
        let why = format!("{why}; it would now: {}", card.says.join("; "));
        return ask_again(daemon, number, tool, false, why).await;
    }
    if !stated {
        let why = "what its card says is no longer so".to_owned();
        return ask_again(daemon, number, tool, true, why).await;
    }
    if pin.is_some() && pin != request.digest {
        let why = "what it acts on changed since the user allowed it".to_owned();
        return ask_again(daemon, number, tool, true, why).await;
    }
    // A change of all machines' About you stands only once the values carry it: the daemon's
    // approval alone shares nothing (the user's device signs it), and a change signed after it
    // stands instead.
    if about && let Err(why) = actions::about_carried(daemon, &arguments) {
        return not_executed(why);
    }
    // The losses the user discards are the ones they read, up to the removal itself, and so is
    // the state they were read in: a workspace whose state was not read is kept.
    let discarding = match discard {
        true => match actions::approved_losses(daemon, &grant, &arguments, &request.says, &masks)
            .await
        {
            Ok(losses) => match &request.digest {
                Some(digest) => Some((losses, digest.clone())),
                None => {
                    return not_executed(
                        "the workspace's state could not be read when it was asked, so what it \
                         would lose is not discarded; nothing was touched: call workspace remove \
                         again for a new request."
                            .into(),
                    );
                }
            },
            Err(
                Outcome::Refused(why)
                | Outcome::Invalid(why)
                | Outcome::Failed(why)
                | Outcome::Unknown(why)
                | Outcome::Held(why),
            ) => {
                let why = masks.text(&why);
                return refused_or_asked_again(daemon, request, why).await;
            }
            Err(Outcome::Done(_)) => None,
        },
        false => None,
    };
    let class = if request.base {
        gate::Class::Base
    } else {
        gate::Class::Judge
    };
    let recorded = mcp::call_recorded(tool, &arguments, &masks);
    // The agent may have ended, or its workspace begun to go, while the call was judged again.
    // Nothing waits from the comparison above to the call, which takes all it is to do before it
    // waits for anything (`runs::request_of`).
    if let Err(why) = still_to_perform(daemon, request) {
        return not_executed(why);
    }
    // A connection's result may carry images: the answer is a message of the agent's, which
    // carries them as any message does.
    let pinned = gate::pinned(request.digest.as_deref());
    // An exception the user accepted is the session's once its call is what they read, for the
    // call to find: it keeps it when the call was carried out.
    let granted = crate::exceptions::grant(
        daemon,
        &request.agent,
        &request.reasons,
        request.digest.as_deref(),
        number,
    );
    let performing = mcp::with_pictures(mcp::performed(
        daemon,
        &grant,
        tool,
        arguments.clone(),
        recorded,
        (&masks, removes_a_workspace(request)),
        number,
        class,
        &pinned,
        &first,
        discarding,
    ));
    let (outcome, pictures) = match crate::across::is_stand_in(&agent.id) {
        // What it showed is read back by its caller's machine, from the call's record.
        true => mcp::with_said(performing).await.0,
        false => performing.await,
    };
    if let Some(granted) = granted
        && !matches!(outcome, Outcome::Done(_))
    {
        crate::exceptions::take_back(daemon, granted);
    }
    // The user allowed the first message of a pair: the leave is the pair's from now on.
    if matches!(outcome, Outcome::Done(_))
        && matches!(tool, "session_send" | "session_read")
        && request
            .reasons
            .iter()
            .any(|reason| reason == gate::LEAVE || reason == gate::READ_LEAVE)
        && let Some(session) = arguments["session"].as_str()
    {
        tree::grant_leave(daemon, &request.agent, session, number);
    }
    // What the call wrote may be a secret of its place: read again. A removal takes its place with
    // it, maybe still being deleted: what masked its card masks its answer, which leaves out a
    // secret that its teardown would have written meanwhile and printed.
    let masks = match removes_a_workspace(request) {
        true => Ok(masks),
        // With what was one before: a secret the call took away is one still.
        false => mcp::Masks::read(&grant.place)
            .await
            .map(|now| now.and(masks)),
    };
    let approved = match asked_again(&request.reasons) {
        true => "was approved by the user as it is now, changed since they first allowed it",
        false => "was approved by the user",
    };
    let (word, body) = match outcome {
        Outcome::Done(text) => (
            "done",
            format!(
                "Request #{number} ({tool}) {approved}, and Flottille has now done it. Its \
                 result:\n\n{text}"
            ),
        ),
        Outcome::Unknown(why) => (
            UNKNOWN,
            format!(
                "Request #{number} ({tool}) {approved}, but how it ended is not certain: {why}"
            ),
        ),
        Outcome::Failed(why) => (
            "failed",
            format!(
                "Request #{number} ({tool}) was approved by the user, but nothing was done: {why}"
            ),
        ),
        Outcome::Refused(why) => {
            let why = match &masks {
                Ok(masks) => masks.text(&why),
                Err(unread) => format!("what it says cannot be shown: {unread}"),
            };
            return refused_or_asked_again(daemon, request, why).await;
        }
        // Sent, and held again by the machine it runs on, whose gate judges it there.
        Outcome::Held(why) if gate::for_other_model(&request.reasons) => (
            "done",
            format!("Request #{number} ({tool}) {approved}, and Flottille sent it: {why}"),
        ),
        Outcome::Invalid(why) | Outcome::Held(why) => {
            let (word, body, _) = not_executed(why);
            (word, body)
        }
    };
    let pictures = if word == "done" { pictures } else { Vec::new() };
    let body = match masks {
        Ok(masks) => masks.text(&body),
        Err(why) => format!(
            "Request #{number} ({tool}) {approved}. It ended ({word}), and what it said cannot be \
             shown: {why}"
        ),
    };
    (word, body, pictures)
}

/// How a performed request ended when nobody knows whether it was done: stored as `failed`, the word
/// released clients know, with `unknown` beside it (`Store::settle`).
const UNKNOWN: &str = "unknown";

/// Stores the answer as the agent's `approval` delivery, once, and rings the agent.
pub fn store_answer(daemon: &Arc<Daemon>, request: &Request, outcome: &str, body: &str) {
    store_answer_with(daemon, request, outcome, body, &[]);
}

/// [`store_answer`] with the pictures the answer carries: names of files in the agent's folder
/// of images, which the delivery sends with the text.
fn store_answer_with(
    daemon: &Arc<Daemon>,
    request: &Request,
    outcome: &str,
    body: &str,
    pictures: &[String],
) {
    // One answer for the connection and for the keys asked with it.
    let body = &match request.tool == "connections" {
        true => format!(
            "{body}{}",
            crate::vault::answered_with(daemon, request.number)
        ),
        false => body.to_owned(),
    };
    if let Err(error) =
        daemon.write(|store| Ok(((), store.settle(request, outcome, body, pictures)?)))
    {
        eprintln!(
            "flottille daemon: request #{}: its answer cannot be stored: {error}",
            request.number
        );
        return;
    }
    // A caller of another machine is told on its machine, as it would be here.
    if crate::across::answer_back(daemon, request, body) {
        return;
    }
    deliveries::ring(daemon, &request.agent);
    // The user's own answer: a parent's denial leaves a session signed out waiting for them.
    if request.held_by == approval::USER && request.decision.is_some() {
        crate::agents::wake_the_signed_out(daemon, &request.agent);
    }
}

/// At start: a request allowed whose answer was never stored was being performed by a daemon
/// that stopped; the agent is told so, since nobody knows whether it took effect.
pub fn settle_at_start(daemon: &Arc<Daemon>) {
    let unsettled = match daemon.read(Store::unsettled_requests) {
        Ok(unsettled) => unsettled,
        Err(error) => {
            eprintln!("flottille daemon: reading the requests: {error}");
            return;
        }
    };
    for request in unsettled {
        let body = format!(
            "Request #{} ({}) was approved by the user, but Flottille stopped while it was doing \
             it, and cannot tell whether it took effect: check before asking again.",
            request.number, request.tool
        );
        store_answer(daemon, &request, "interrupted", &body);
    }
}

/// The agents waiting for the user: the roots of the trees with a request the user holds, and the
/// roots whose question waits for the user's answer (a child waits on its parent, never on the
/// user).
pub fn waiting_for_user(daemon: &Daemon) -> flottille_core::Result<usize> {
    // One access, over the live agents only: the window asks it with `daemon.status` every 15 s.
    daemon.read(|store| {
        let mut agents: Vec<String> = store
            .pending_requests(approval::USER)?
            .into_iter()
            .map(|request| tree::root_in(store, &request.agent))
            .collect();
        // A bot's question waits for the user as a root's does.
        let bots = store.bot_records()?;
        agents.extend(
            store
                .live_agents()?
                .into_iter()
                .chain(bots.into_iter().filter(|bot| !bot.state.is_final()))
                .filter(|agent| tree::asks_the_user_in(store, agent))
                .map(|agent| agent.id),
        );
        agents.sort();
        agents.dedup();
        Ok(agents.len())
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use flottille_core::agent::{Agent, AgentState, Choices, GateMode};

    fn a_session(id: &str) -> Agent {
        Agent {
            id: id.into(),
            provider: "claude".into(),
            role: "lead".into(),
            project: "app".into(),
            workspace: Some("login".into()),
            folder: "/data/workspaces/app/login".into(),
            state: AgentState::Starting,
            state_reason: None,
            created_at: 1_792_843_730_808,
            updated_at: 1_792_843_730_808,
            active_at: None,
            exchanged_at: None,
            ended_at: None,
            chosen: Choices {
                model: Some("haiku".into()),
                ..Choices::default()
            },
            taken: Choices::default(),
            pending: Choices::default(),
            native_id: None,
            agent_version: None,
            instructions: "shared\n\n__SYSTEM_PROMPT_DYNAMIC_BOUNDARY__\n\nsession".into(),
            tools: vec!["mcp__flottille__fs_read".into()],
            parent: None,
            depth: 0,
            epoch: 0,
            title: None,
            brief: Some("hello".into()),
            reported_at: None,
            quiet_turns: 0,
            waiting_on_answer: false,
            reopens: false,
            images: None,
            gate_mode: GateMode::Auto,
            pinned: false,
            launched_by: None,
            led: false,
            detached_from: None,
            routine: None,
            titled_by: None,
            account: None,
            other_accounts: Default::default(),
        }
    }

    pub(crate) fn a_first_message(writer: &str, session: &str, key: &str) -> Request {
        Request {
            number: 0,
            agent: writer.into(),
            call_key: Some(key.into()),
            tool: "session_send".into(),
            arguments: json!({"session": session, "text": "Hello."}),
            shown: json!({"session": session, "text": "Hello."}),
            reasons: vec![gate::LEAVE.into(), gate::SESSION_SEND.into()],
            base: true,
            kind: Kind::Action,
            says: Vec::new(),
            judgement: None,
            held_by: approval::USER.into(),
            forwards: Vec::new(),
            state: RequestState::Pending,
            decision: None,
            created_at: 0,
            decided_at: None,
            place: None,
            digest: None,
            does: None,
            deed: None,
        }
    }

    #[test]
    fn a_leave_allowed_and_being_performed_is_not_asked_twice() {
        let mut store = Store::open_in_memory().unwrap();
        for id in ["writer000000", "session00000"] {
            store
                .create_agent(&a_session(id), ("agent.created", json!({})))
                .unwrap();
        }
        let (first, _) = store
            .ask(&a_first_message("writer000000", "session00000", "toolu_01"))
            .unwrap();
        let again = a_first_message("writer000000", "session00000", "toolu_02");
        assert_eq!(asking_leave(&store, &again).unwrap(), Some(first.number));

        let (allowed, _) = store
            .decide(first.number, Decision::Once, approval::USER)
            .unwrap()
            .unwrap();

        assert_eq!(asking_leave(&store, &again).unwrap(), Some(first.number));
        store.settle(&allowed, "done", "Sent.", &[]).unwrap();
        assert_eq!(asking_leave(&store, &again).unwrap(), None);
    }
}

//! The ACP client side of one agent process, its provider's ACP agent (`docs/agents.md`): start
//! it, shake hands, open the session (resume, else load, else new), set the options, then play the
//! prompts it is given until it is released, stopped, or dies.
//!
//! Built on the official `agent-client-protocol` crate, over the process's stdio. Its callbacks
//! run in its dispatch loop, in the order messages arrive: an update is stored before the answer
//! that follows it is seen, which is what flags a load's replay exactly.

use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::process::ExitStatus;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::schema::v1::{
    BlobResourceContents, CancelNotification, ClientCapabilities, ContentBlock, EmbeddedResource,
    EmbeddedResourceResource, HttpHeader, ImageContent, Implementation, InitializeRequest,
    ListSessionsRequest, LoadSessionRequest, McpServer, McpServerHttp, NewSessionRequest,
    PermissionOptionKind, PromptRequest, PromptResponse, RequestPermissionOutcome,
    RequestPermissionRequest, RequestPermissionResponse, ResumeSessionRequest,
    SelectedPermissionOutcome, SessionConfigOptionValue, SessionNotification,
    SetSessionConfigOptionRequest, TextContent,
};
use agent_client_protocol::{Agent as AcpAgent, Client, ConnectionTo, ErrorCode, Lines};
use flottille_core::agent::{Agent, Choices, Used};
use flottille_core::protocol::attached::Marker;
use flottille_core::provider;
use flottille_core::secrets::Secrets;
use flottille_core::store::now_ms;
use serde_json::{Map, Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin};
use tokio::sync::mpsc::UnboundedReceiver;

use crate::VERSION;
use crate::agents::{Order, Turns};
use crate::attached::Shown;
use crate::deliveries::{self, Prompt};
use crate::opencode_events::{self, Foreign, Said, Watch};
use crate::providers::{self, MCP_SERVER, Provider};

/// A prompt as it may be sent: only one that starts with a delivery's marker. An agent may read a
/// prompt starting otherwise as its own: OpenCode runs one whose text starts with `/` as a command,
/// and a command can run a shell outside the gate (`docs/agents.md`, "Bare mode for OpenCode").
fn prompt_text(text: String) -> Result<String, String> {
    if deliveries::is_delivery(&text) {
        Ok(text)
    } else {
        Err(
            "Flottille refused to send a prompt that does not start with a delivery's marker"
                .into(),
        )
    }
}

/// The blocks of a prompt: its text cut at the place of each image and document, the block after
/// the text before it. ACP's blocks are a list, so the agent reads each where the user put it.
fn interleaved(
    text: &str,
    given: impl IntoIterator<Item = (usize, ContentBlock)>,
) -> Vec<ContentBlock> {
    let mut blocks = Vec::new();
    let mut from = 0;
    for (place, block) in given {
        let place = place.clamp(from, text.len());
        if place > from {
            blocks.push(ContentBlock::Text(TextContent::new(&text[from..place])));
        }
        blocks.push(block);
        from = place;
    }
    if from < text.len() || blocks.is_empty() {
        blocks.push(ContentBlock::Text(TextContent::new(&text[from..])));
    }
    blocks
}

/// `text` with each scan's marker saying what became of it, `places` moved with it, and the block
/// of each scan shown, after its marker.
fn said_in_place(
    text: &mut String,
    places: &mut [usize],
    scans: Vec<Shown>,
) -> Vec<(usize, ContentBlock)> {
    let mut blocks: Vec<(usize, ContentBlock)> = Vec::new();
    // From the last, so that the places of the others stay.
    for scan in scans.into_iter().rev() {
        let (range, end) = (scan.range.clone(), scan.range.start + scan.said.len());
        let moved = |place: usize| match place >= range.end {
            true => place - range.end + end,
            false => place,
        };
        for place in places.iter_mut() {
            *place = moved(*place);
        }
        for (place, _) in &mut blocks {
            *place = moved(*place);
        }
        text.replace_range(range.clone(), &scan.said);
        if let Some(data) = scan.data {
            blocks.push((end, pdf_block(scan.title, &scan.path, data)));
        }
    }
    blocks.reverse();
    blocks
}

/// A PDF as ACP carries one: a binary resource, its title beside it.
fn pdf_block(title: String, path: &str, data: String) -> ContentBlock {
    let resource = BlobResourceContents::new(data, format!("file://{path}"))
        .mime_type("application/pdf".to_owned());
    ContentBlock::Resource(
        EmbeddedResource::new(EmbeddedResourceResource::BlobResourceContents(resource))
            .meta(json!({"flottille": {"title": title}}).as_object().cloned()),
    )
}

/// How often a turn that runs is looked at for a call that runs too long.
const LOOKS: Duration = Duration::from_secs(1);
/// A text kept in an event is cut here.
const TEXT_LIMIT: usize = 64 * 1024;

/// How the process's session ended, as far as the session loop saw it.
pub enum Exit {
    /// Idle for the release time: let go, to be started again by the next prompt.
    Released,
    /// The daemon stops, or the agent is stopped.
    Stopped,
    /// The process ended by itself.
    Died(ExitStatus),
    /// Its session is to be replaced, for this reason.
    Replace(String),
    /// The agent said its session is gone (lost or unreadable), in these words: a new one
    /// replaces it.
    Unloaded(String),
    /// Its conversation was summarised: a new session goes on from the summary.
    Compact(Box<crate::compaction::Compacted>),
    /// The user reloads its tools: let go between turns, to be started again on its session with
    /// the tools its role has now.
    Reload,
    /// The user changed the account it runs on: let go between turns, for a new session there.
    ChangeAccount,
    /// Its turn failed for a reason that leaves its session usable (`turn_failures`), which the
    /// state line says: let go, to be started again on its session by the next prompt.
    TurnFailed(&'static str),
    /// Its agent ran `tool`, which its bare mode shuts off, in `session`: neither goes on.
    Breached { session: String, tool: String },
}

/// What the session loop tells the agent's owner as it goes.
pub trait Events: Send + Sync + 'static {
    /// An event of the agent's conversation; `activity` when it is a sign of activity.
    fn conversation(&self, name: &str, data: Value, activity: bool);
    /// What the session offers in its config options: once it is open, and once the choices
    /// are set. `fresh` when it is a new session none was set on yet: its model is the default;
    /// `own_effort` when no effort was set on the new session: its effort is its model's own.
    fn offered(&self, options: &Value, fresh: bool, own_effort: bool);
    /// The session is open: how, its id, the agent's version, what the agent took, and whether
    /// the agent can resume or load a session (`reopens`).
    fn opened(
        &self,
        opened: &str,
        native_id: &str,
        agent_version: &str,
        taken: Choices,
        reopens: bool,
        images: bool,
    );
    /// The model and the effort the user changed to, to set before the next prompt.
    fn pending(&self) -> Option<Choices>;
    /// What setting them came to: `settled` is what of the change is done with (taken, replaced
    /// or refused), `changed` the values the agent has now for what it changed, `taken` all it
    /// has now, `options` its config options, `refused` why it did not take the rest.
    fn options_set(
        &self,
        settled: Choices,
        changed: Choices,
        taken: Choices,
        options: &Value,
        refused: Vec<String>,
    );
    /// The effort the session was stored on was refused as it opened: it goes from its choice.
    fn effort_dropped(&self);
    /// The next prompt, taken from what was delivered, when there is one.
    fn pump(&self) -> Option<Prompt>;
    /// `prompt`, taken before, as it goes to the agent now: what is next in its place when what it
    /// asked is no longer asked.
    fn still_asked(&self, prompt: Prompt) -> Option<Prompt>;
    /// The user asked to reload the agent's tools since this process was given them.
    fn reloading(&self) -> bool;
    /// The user changed the account the agent runs on, which a session of its own there takes now
    /// (`taken`: a prompt waits here).
    fn changes_account(&self, taken: bool) -> bool;
    /// An image a prompt carries, as its MIME type and its bytes in base64.
    fn image(&self, name: &str) -> Option<(&'static str, String)>;
    /// What becomes of the PDFs with no text a prompt brings, `scans`: each shown to the agent
    /// once, when it `takes` a PDF and its session `native_id` has room for it.
    fn scans(&self, native_id: &str, takes: bool, scans: Vec<Marker>) -> Vec<Shown>;
    /// `typed`: the prompt's `Prompt::typed`.
    fn turn_started(&self, text: &str, images: &[String], typed: &Value, deliveries: &[String]);
    /// The message being said ends: the checks of the pictures of the turn's messages still
    /// running, which end before the turn's end is told.
    fn settle(&self) -> Vec<tokio::task::JoinHandle<()>>;
    /// The end of a turn, with what it used, one entry per model. A turn ended `failed` gives
    /// its deliveries back.
    fn turn_ended(&self, stop_reason: &str, usage: Value, used: Vec<Used>);
    /// The agent's tools as they are now: its role may have gained some since the session began
    /// (`docs/tools.md`, "When the tools change").
    fn tools(&self) -> Vec<String>;
}

/// What a turn used, from the prompt's answer (`docs/reference/acp.md`, "What a turn used"):
/// Flottille's bridges say it per model in `_meta.flottille.usage`, another agent may give ACP's
/// `usage`, and an agent that says nothing gives one entry without counts.
pub fn used(answer: &Value) -> Vec<Used> {
    let of = |usage: &Value| Used {
        model: usage["model"].as_str().map(str::to_owned),
        input: usage["inputTokens"].as_u64(),
        output: usage["outputTokens"].as_u64(),
        cache_read: usage["cachedReadTokens"].as_u64(),
        cache_write: usage["cachedWriteTokens"].as_u64(),
        reasoning: usage["thoughtTokens"].as_u64(),
        cost_usd: (usage["cost"]["currency"] == "USD")
            .then(|| usage["cost"]["amount"].as_f64())
            .flatten(),
    };
    match answer["_meta"]["flottille"]["usage"].as_array() {
        Some(models) if !models.is_empty() => models.iter().map(of).collect(),
        _ => vec![of(&answer["usage"])],
    }
}

/// Flottille's MCP server as the agent's session gets it: its address and the process's token.
pub struct Server {
    pub url: String,
    pub token: String,
}

/// Runs the session over the process's stdio until it ends. An error is a failure of the
/// session itself (a refused option, an ACP error): the caller stops the process.
#[allow(clippy::too_many_arguments)]
pub async fn session(
    agent: &Agent,
    provider: &'static Provider,
    child: &mut Child,
    events: Arc<dyn Events>,
    orders: &mut UnboundedReceiver<Order>,
    turns: &mut Turns,
    idle: Duration,
    server: Server,
    own: Option<opencode_events::Server>,
    watch: Option<Watch>,
    folder: &Path,
) -> Result<Exit, String> {
    let stdin = child.stdin.take().ok_or("the process has no stdin")?;
    let stdout = child.stdout.take().ok_or("the process has no stdout")?;
    let incoming = futures::stream::unfold(BufReader::new(stdout).lines(), |mut lines| async {
        match lines.next_line().await {
            Ok(Some(line)) => Some((Ok(line), lines)),
            Ok(None) => None,
            Err(error) => Some((Err(error), lines)),
        }
    });
    let outgoing = futures::sink::unfold(stdin, |mut stdin: ChildStdin, line: String| async move {
        stdin.write_all(line.as_bytes()).await?;
        stdin.write_all(b"\n").await?;
        stdin.flush().await?;
        Ok::<_, std::io::Error>(stdin)
    });
    let transport = Lines::new(Box::pin(outgoing), Box::pin(incoming));

    let replay = Arc::new(AtomicBool::new(false));
    let (updates, answers) = (events.clone(), events.clone());
    let replaying = replay.clone();
    // What it says of its provider by ACP, which its own server says when it is listened to.
    let (say, by_acp) = tokio::sync::mpsc::unbounded_channel();
    let says_by_acp = provider.name == "opencode" && own.is_none();
    let watch = watch.map(|watch| Arc::new(Mutex::new(watch)));
    let watching = watch.clone();
    let (breach, breaches) = tokio::sync::mpsc::unbounded_channel();
    let result = Client
        .builder()
        .name("flottille")
        .on_receive_notification(
            async move |notification: SessionNotification, _cx| {
                let replay = replaying.load(Ordering::SeqCst);
                let update = serde_json::to_value(&notification.update);
                if says_by_acp
                    && !replay
                    && let Ok(update) = &update
                    && let Some(said) = opencode_events::retried(update, now_ms())
                {
                    let _ = say.send(said);
                }
                if !replay
                    && let (Ok(update), Some(watch)) = (&update, &watching)
                    && let Some(foreign) = watch.lock().unwrap().heard(update)
                {
                    let _ = breach.send(foreign);
                }
                if let Ok(update) = update
                    && let Some((name, mut data)) = event_of(&update)
                {
                    data.insert("replay".into(), replay.into());
                    updates.conversation(name, Value::Object(data), !replay);
                }
                Ok(())
            },
            agent_client_protocol::on_receive_notification!(),
        )
        .on_receive_request(
            async move |request: RequestPermissionRequest, responder, _cx| {
                let (tool, outcome, allowed) =
                    answer_permission(&request, &answers.tools(), provider);
                answers.conversation(
                    "agent.permission_answered",
                    json!({"tool": tool, "allowed": allowed, "replay": false}),
                    true,
                );
                responder.respond(RequestPermissionResponse::new(outcome))
            },
            agent_client_protocol::on_receive_request!(),
        )
        .connect_with(transport, async |cx: ConnectionTo<AcpAgent>| {
            Ok(drive(
                cx, agent, provider, child, &events, &replay, orders, turns, idle, &server, own,
                by_acp, watch, breaches, folder,
            )
            .await)
        })
        .await;
    match result {
        Ok(exit) => exit,
        // The connection ended under the loop: the process is gone, or going.
        Err(error) => match tokio::time::timeout(Duration::from_secs(2), child.wait()).await {
            Ok(Ok(status)) => Ok(Exit::Died(status)),
            _ => Err(format!("the connection to the agent failed: {error}")),
        },
    }
}

/// Why the agent's session did not open again, as the session loop goes on with it. Only an
/// agent that says the session is gone (ACP's "resource not found", which both bridges answer for
/// a session their CLI no longer has; OpenCode has words of its own, `turn_failures::not_reopened`)
/// gets a new one: anything else keeps it, since a new session throws the old one away. A login
/// gone is said as a turn's, whether or not the process exited after it; a process that died is a
/// death; the rest fails the agent, its session kept to be resumed.
#[allow(clippy::too_many_arguments)]
async fn not_reopened(
    cx: &ConnectionTo<AcpAgent>,
    child: &mut Child,
    provider: &Provider,
    error: agent_client_protocol::Error,
    session: &str,
    folder: &Path,
    lists: bool,
    verb: &str,
) -> Result<Exit, String> {
    use crate::turn_failures::Refused;
    let gone = provider.name == "opencode"
        && match crate::turn_failures::not_reopened(&error) {
            Refused::Gone => true,
            Refused::Unsaid => lists && no_longer_listed(cx, session, folder).await,
            Refused::Other => false,
        };
    if error.code == ErrorCode::ResourceNotFound || gone {
        return Ok(Exit::Unloaded(error.message));
    }
    // Before the death check: an agent that refuses the login and then exits is a login to say,
    // not a death to count and bring back until it keeps failing.
    let code = error.data.as_ref().and_then(|data| data["code"].as_str());
    if let Some(said) = crate::turn_failures::recognise(provider.name, code, &error.message) {
        return Ok(Exit::TurnFailed(said));
    }
    if let Ok(Ok(status)) = tokio::time::timeout(Duration::from_secs(1), child.wait()).await {
        return Ok(Exit::Died(status));
    }
    Err(format!("the agent could not {verb} its session: {error}"))
}

/// The most pages of sessions read to look for one.
const PAGES: usize = 200;

/// Whether the agent lists the sessions it has in `folder`, all of them, and not `session`.
async fn no_longer_listed(cx: &ConnectionTo<AcpAgent>, session: &str, folder: &Path) -> bool {
    let mut cursor = None;
    for _ in 0..PAGES {
        let mut request = ListSessionsRequest::new();
        request.cwd = Some(folder.to_owned());
        request.cursor = cursor;
        let Ok(page) = cx.send_request(request).block_task().await else {
            return false;
        };
        let page = serde_json::to_value(&page).unwrap_or_default();
        let Some(sessions) = page["sessions"].as_array() else {
            return false;
        };
        if sessions.iter().any(|one| one["sessionId"] == session) {
            return false;
        }
        cursor = page["nextCursor"].as_str().map(str::to_owned);
        if cursor.is_none() || sessions.is_empty() {
            return true;
        }
    }
    false
}

type Turn<'a> =
    Pin<Box<dyn Future<Output = Result<PromptResponse, agent_client_protocol::Error>> + Send + 'a>>;

#[allow(clippy::too_many_arguments)]
async fn drive(
    cx: ConnectionTo<AcpAgent>,
    agent: &Agent,
    provider: &Provider,
    child: &mut Child,
    events: &Arc<dyn Events>,
    replay: &AtomicBool,
    orders: &mut UnboundedReceiver<Order>,
    turns: &mut Turns,
    idle: Duration,
    server: &Server,
    own: Option<opencode_events::Server>,
    by_acp: UnboundedReceiver<Said>,
    watch: Option<Arc<Mutex<Watch>>>,
    mut breaches: UnboundedReceiver<Foreign>,
    folder: &Path,
) -> Result<Exit, String> {
    let acp = |error: agent_client_protocol::Error| error.to_string();
    let capabilities = ClientCapabilities::new().meta(
        json!({"jetbrains": {"air": {"version": 1, "capabilities": ["recommendedValue", "sessionFailure"]}}})
            .as_object()
            .cloned(),
    );
    let initialized = cx
        .send_request(
            InitializeRequest::new(ProtocolVersion::V1)
                .client_capabilities(capabilities)
                .client_info(Implementation::new("Flottille", VERSION)),
        )
        .block_task()
        .await
        .map_err(|e| format!("the agent refused to start: {e}"))?;
    let initialized = serde_json::to_value(&initialized).unwrap_or_default();
    let loads = initialized["agentCapabilities"]["loadSession"] == true;
    let resumes = !initialized["agentCapabilities"]["sessionCapabilities"]["resume"].is_null();
    let lists = !initialized["agentCapabilities"]["sessionCapabilities"]["list"].is_null();
    let takes_images = initialized["agentCapabilities"]["promptCapabilities"]["image"] == true;
    // ACP's `embeddedContext` does not say that a PDF is read (an adapter may drop a binary
    // resource without a word), so only an agent that says it takes one is given one.
    let takes_pdf = initialized["agentCapabilities"]["_meta"]["flottille"]["pdf"] == true;
    let agent_version = format!(
        "{} {}",
        initialized["agentInfo"]["name"].as_str().unwrap_or("agent"),
        initialized["agentInfo"]["version"].as_str().unwrap_or("?")
    );

    let meta = (provider.session_meta)(&agent.instructions, &agent.tools)
        .as_object()
        .cloned();
    let servers = vec![mcp_server(server)];
    let (opened, native_id, options) = match &agent.native_id {
        Some(native) if resumes => {
            let answer = cx
                .send_request(
                    ResumeSessionRequest::new(native.clone(), folder)
                        .mcp_servers(servers)
                        .meta(meta),
                )
                .block_task()
                .await;
            let answer = match answer {
                Ok(answer) => serde_json::to_value(&answer).unwrap_or_default(),
                Err(e) => {
                    return not_reopened(&cx, child, provider, e, native, folder, lists, "resume")
                        .await;
                }
            };
            ("resumed", native.clone(), answer["configOptions"].clone())
        }
        Some(native) if loads => {
            replay.store(true, Ordering::SeqCst);
            let answer = cx
                .send_request(
                    LoadSessionRequest::new(native.clone(), folder)
                        .mcp_servers(servers)
                        .meta(meta),
                )
                .block_task()
                .await;
            replay.store(false, Ordering::SeqCst);
            let answer = match answer {
                Ok(answer) => serde_json::to_value(&answer).unwrap_or_default(),
                Err(e) => {
                    return not_reopened(&cx, child, provider, e, native, folder, lists, "load")
                        .await;
                }
            };
            ("loaded", native.clone(), answer["configOptions"].clone())
        }
        // Opening a new one would leave the agent without what it said.
        // Counted, as a replacement: an agent that never reopens would otherwise start anew,
        // with a compactor call, at each process.
        Some(_) => {
            return Ok(Exit::Replace(
                "the agent can neither resume nor load a session".to_owned(),
            ));
        }
        None => {
            let answer = cx
                .send_request(
                    NewSessionRequest::new(folder)
                        .mcp_servers(servers)
                        .meta(meta),
                )
                .block_task()
                .await;
            let answer = match answer {
                Ok(answer) => serde_json::to_value(&answer).unwrap_or_default(),
                // A login refused at the first open is said as a turn's is, not failed with the
                // provider's words: the session was never made, the user signs in and writes.
                Err(e) => {
                    let code = e.data.as_ref().and_then(|data| data["code"].as_str());
                    return match crate::turn_failures::recognise(provider.name, code, &e.message) {
                        Some(said) => Ok(Exit::TurnFailed(said)),
                        None => Err(format!("the agent could not open a session: {e}")),
                    };
                }
            };
            let id = answer["sessionId"]
                .as_str()
                .ok_or("the agent opened a session without an id")?
                .to_owned();
            ("new", id, answer["configOptions"].clone())
        }
    };

    let new = opened == "new";
    events.offered(&options, new, new);
    // The user's choices, in this order, each checked: a model is never silently replaced.
    let mut options = options;
    let chosen = [
        ("model", "model", &agent.chosen.model),
        ("thought_level", "effort", &agent.chosen.effort),
        ("mode", "mode", &agent.chosen.mode),
    ];
    // A model the user changed to since replaces the chosen one, which the agent may no longer
    // offer: it is set first, and the chosen effort only when the change named none and the new
    // model has it.
    let replaced = events.pending().filter(|pending| pending.model.is_some());
    let mut held = false;
    if let Some(pending) = &replaced {
        held = apply_pending(&cx, &native_id, &mut options, events, pending).await;
    }
    // A new session is never left on the provider's own choice: what it stands for is set by
    // its name, unless a change waiting names it.
    let waiting = events.pending().unwrap_or_default();
    let mut set_any = false;
    // A model or an effort the agent does not offer is a setting to fix, never a reason to end
    // the session: it runs on what replaces it, said in its conversation.
    let mut model_replaced = false;
    let mut effort_refused = false;
    let mut why_replaced = Vec::new();
    for (category, word, value) in chosen {
        // The model the session was stored on, and why another runs instead.
        let mut instead = None;
        let value = match (category, value) {
            ("model", Some(asked)) if replaced.is_none() => match runs_instead(&options, asked) {
                Some((runs, why)) => {
                    instead = Some((asked, why));
                    Some(runs)
                }
                None => Some(asked.clone()),
            },
            _ => value.clone(),
        };
        let own = match (category, &value) {
            (_, Some(_)) => None,
            ("model", None) if new && waiting.model.is_none() => own_choice(&options, category),
            // Not only a new session: a process that opens on the agent's own choice again (a
            // resumed session, none having chosen its effort) runs with a named effort too.
            ("thought_level", None) if waiting.effort.is_none() => own_choice(&options, category),
            _ => None,
        };
        let Some(value) = value.as_ref().or(own.as_ref()) else {
            continue;
        };
        set_any = true;
        if let Some(pending) = &replaced {
            let offered = find_option(&options, category)
                .is_some_and(|option| providers::values(&option).contains(value));
            match category {
                "model" => continue,
                "thought_level" if pending.effort.is_some() || !offered => continue,
                _ => {}
            }
        }
        let mut set = set_option(&cx, &native_id, &options, category, word, value).await;
        // The newest of its family refused too: the default runs, said once.
        if let (Err(Unset::Refused(_)), Some((asked, _))) = (&set, &instead)
            && let Some((default, why)) = default_instead(&options, asked)
            && default != *value
        {
            instead = Some((asked, why));
            set = set_option(&cx, &native_id, &options, category, word, &default).await;
        }
        options = match set {
            Ok((set, None)) => {
                if let Some((_, why)) = instead {
                    why_replaced.push(why);
                    model_replaced = true;
                }
                set
            }
            // The session goes on with what the agent has; the stored choice follows it.
            Ok((set, Some(reason))) if category != "mode" => {
                why_replaced.push(reason);
                model_replaced |= category == "model";
                set
            }
            Err(Unset::Refused(reason)) if category != "mode" => {
                why_replaced.push(reason);
                model_replaced |= category == "model";
                effort_refused |= category == "thought_level";
                options
            }
            Ok((_, Some(reason))) | Err(Unset::Refused(reason) | Unset::Broken(reason)) => {
                return Err(reason);
            }
        };
    }
    if set_any {
        // The effort a session keeps once a model is set may be the previous model's: no effort
        // is learned from it.
        events.offered(&options, false, false);
    }
    if !why_replaced.is_empty() {
        // The effort refused goes from the stored choice: said once, not at every start.
        if effort_refused {
            events.effort_dropped();
        }
        let taken = taken_of(&options);
        let changed = Choices {
            model: taken.model.clone().filter(|_| model_replaced),
            effort: None,
            mode: None,
        };
        events.options_set(Choices::default(), changed, taken, &options, Vec::new());
        for why in why_replaced {
            events.conversation("agent.options_replaced", json!({"reason": why}), false);
        }
    }
    // A change the user made since the process last ran waits for it, and is not a failure.
    if replaced.is_none()
        && let Some(pending) = events.pending()
    {
        held = apply_pending(&cx, &native_id, &mut options, events, &pending).await;
    }
    events.opened(
        opened,
        &native_id,
        &agent_version,
        taken_of(&options),
        loads || resumes,
        takes_images,
    );

    // What the agent says of its provider beside ACP, when it does.
    let mut provider_says = match own {
        Some(own) => Some(own.listen(native_id.clone()).await),
        None => Some(by_acp),
    };
    // In the turn that runs: its provider's limit was reached, and it was cut for that; its
    // request was refused for a limit; the user or a delivery cut it.
    let (mut limited, mut refused, mut cut_short) = (false, false, false);
    let mut turn: Option<Turn> = None;
    // A compaction that came while a turn ran: its new session starts once the turn ended.
    let mut compacting: Option<Box<crate::compaction::Compacted>> = None;
    // The deliveries the turn that runs was given.
    let mut playing: Vec<String> = Vec::new();
    // Its process is to go once no turn runs.
    let mut released = false;
    loop {
        if turn.is_none()
            && let Some(compacted) = compacting.take()
        {
            return Ok(Exit::Compact(compacted));
        }
        // A reload never cuts a turn: the process goes once it ended, before the next prompt,
        // which the next process plays.
        if turn.is_none() && events.reloading() {
            return Ok(Exit::Reload);
        }
        if turn.is_none() && released {
            return Ok(Exit::Released);
        }
        // Nor does a change of account, whose new session takes what waits.
        if turn.is_none() && events.changes_account(!turns.queued.is_empty()) {
            return Ok(Exit::ChangeAccount);
        }
        // Between turns only: what was chosen during one is set once it ended, before the next
        // prompt goes. A change the agent could not answer is tried again only then.
        if turn.is_none()
            && !held
            && let Some(pending) = events.pending()
        {
            held = apply_pending(&cx, &native_id, &mut options, events, &pending).await;
        }
        if turn.is_none()
            && turns.queued.is_empty()
            && let Some(prompt) = events.pump()
        {
            turns.queued.push_back(prompt);
        }
        if turn.is_none()
            && let Some(prompt) = turns.queued.pop_front()
            && let Some(prompt) = events.still_asked(prompt)
        {
            if held && let Some(pending) = events.pending() {
                held = apply_pending(&cx, &native_id, &mut options, events, &pending).await;
            }
            let mut text = prompt_text(prompt.text)?;
            let mut places = prompt.places;
            let documents = if prompt.scans.is_empty() {
                Vec::new()
            } else {
                let (events, native, scans) = (events.clone(), native_id.clone(), prompt.scans);
                crate::timings::spawn_blocking(move || events.scans(&native, takes_pdf, scans))
                    .await
                    .map(|scans| said_in_place(&mut text, &mut places, scans))
                    .unwrap_or_default()
            };
            // What cannot go to the agent is said in the text, which the event keeps: the
            // user's words are never lost, and the window shows why a picture is not there.
            // Each image goes where its marker is in the text (`places`).
            let mut sent = Vec::new();
            let mut notes = Vec::new();
            if !takes_images && !prompt.images.is_empty() {
                let count = prompt.images.len();
                notes.push(format!(
                    "[{count} image{} not sent: this agent takes no images]",
                    if count == 1 { "" } else { "s" }
                ));
            } else {
                for (name, place) in prompt.images.into_iter().zip(places) {
                    match events.image(&name) {
                        Some((mime, data)) => sent.push((name, place, mime, data)),
                        None => notes.push(format!("[image {name} is missing]")),
                    }
                }
            }
            for note in notes {
                text.push_str("\n\n");
                text.push_str(&note);
            }
            let names: Vec<String> = sent.iter().map(|(name, ..)| name.clone()).collect();
            events.turn_started(&text, &names, &prompt.typed, &prompt.deliveries);
            playing = prompt.deliveries;
            turns.running = true;
            let mut given: Vec<(usize, ContentBlock)> = sent
                .into_iter()
                .map(|(_, place, mime, data)| {
                    (place, ContentBlock::Image(ImageContent::new(data, mime)))
                })
                .chain(documents)
                .collect();
            given.sort_by_key(|(place, _)| *place);
            let blocks = interleaved(&text, given);
            let request = PromptRequest::new(native_id.clone(), blocks);
            // Of the turn before.
            while provider_says
                .as_mut()
                .is_some_and(|says| says.try_recv().is_ok())
            {}
            (limited, refused, cut_short) = (false, false, false);
            turn = Some(Box::pin(cx.send_request(request).block_task()));
        }
        let due = watch.as_ref().and_then(|watch| watch.lock().unwrap().due());
        tokio::select! {
            answer = async { turn.as_mut().expect("guarded").as_mut().await }, if turn.is_some() => {
                turn = None;
                // Said before the turn's end.
                let foreign = std::iter::from_fn(|| breaches.try_recv().ok())
                    .find(|foreign| !(foreign.failed && (cut_short || limited)));
                if let Some(Foreign { tool, .. }) = foreign {
                    return Ok(Exit::Breached { session: native_id, tool });
                }
                if let Some(watch) = &watch {
                    watch.lock().unwrap().turn_ended();
                }
                let answer = match answer {
                    Ok(answer) => serde_json::to_value(&answer).unwrap_or_default(),
                    // A process that dies mid-turn fails its prompt first: its end is the news.
                    Err(error) => {
                        let ended = tokio::time::timeout(Duration::from_secs(1), child.wait()).await;
                        if let Ok(Ok(status)) = ended {
                            return Ok(Exit::Died(status));
                        }
                        // The provider failed the turn, not the session, which goes on.
                        let said = crate::turn_failures::of_the_provider(provider.name, &error);
                        if limited || said.is_some() {
                            while let Some(Ok(said)) = provider_says.as_mut().map(|s| s.try_recv()) {
                                refused |= said == Said::Refused;
                            }
                            let limit = crate::turn_failures::limit_of(&error);
                            refused |= limit.is_some();
                            if let Some(message) = said.filter(|_| !limited) {
                                let name = match refused {
                                    true => "agent.provider_limit",
                                    false => "agent.provider_error",
                                };
                                let mut data = json!({"message": message, "replay": false});
                                if let Some(wait) = limit.flatten() {
                                    data["reset_at"] = (now_ms() + wait).into();
                                }
                                events.conversation(name, data, true);
                            }
                            json!({"stopReason": "end_turn"})
                        } else {
                            return match crate::turn_failures::recognise(
                                provider.name,
                                error.data.as_ref().and_then(|data| data["code"].as_str()),
                                &error.message,
                            ) {
                                Some(said) => {
                                    turns.running = false;
                                    for check in events.settle() {
                                        let _ = check.await;
                                    }
                                    events.turn_ended("failed", Value::Null, Vec::new());
                                    Ok(Exit::TurnFailed(said))
                                }
                                None => Err(acp(error)),
                            };
                        }
                    }
                };
                turns.running = false;
                // What its messages showed is said before its end.
                for check in events.settle() {
                    let _ = check.await;
                }
                let stop = match answer["stopReason"].as_str() {
                    // Cut for the limit alone, it ends as one the provider refused.
                    Some("cancelled") if limited && !cut_short => "end_turn",
                    stop => stop.unwrap_or("end_turn"),
                };
                events.turn_ended(
                    stop,
                    answer.get("usage").cloned().unwrap_or(Value::Null),
                    used(&answer),
                );
            }
            said = async { provider_says.as_mut().expect("guarded").recv().await },
                if turn.is_some() && !limited && provider_says.is_some() =>
            {
                match said {
                    Some(Said::Retrying(message)) => {
                        let data = json!({"message": message, "replay": false});
                        events.conversation("agent.provider_wait", data, true);
                    }
                    // Asked again it would be refused again: the turn is over, and said so now.
                    Some(Said::Limit { message, reset_at }) => {
                        let data = json!({"message": message, "reset_at": reset_at, "replay": false});
                        events.conversation("agent.provider_limit", data, true);
                        limited = true;
                        cx.send_notification(CancelNotification::new(native_id.clone()))
                            .map_err(acp)?;
                    }
                    Some(Said::Refused) => refused = true,
                    None => provider_says = None,
                }
            }
            // A tool of its own ran: its process ends with the turn, now.
            Some(foreign) = breaches.recv() => {
                if !(foreign.failed && (cut_short || limited)) {
                    return Ok(Exit::Breached { session: native_id, tool: foreign.tool });
                }
            }
            () = async { tokio::time::sleep_until(due.expect("guarded").into()).await },
                if due.is_some() =>
            {
                let overdue = watch.as_ref().and_then(|watch| watch.lock().unwrap().overdue());
                if let Some(Foreign { tool, .. }) = overdue {
                    return Ok(Exit::Breached { session: native_id, tool });
                }
            }
            // A call may have begun since `due` was read.
            () = tokio::time::sleep(LOOKS), if turn.is_some() && watch.is_some() && due.is_none() => {}
            order = orders.recv() => match order {
                None | Some(Order::Stop) => return Ok(Exit::Stopped),
                Some(Order::Replace(reason)) => return Ok(Exit::Replace(reason)),
                // The agent's prompts wait while it is summarised, so no turn should run; one that
                // started before is never cut.
                Some(Order::Compact(compacted)) if turn.is_none() => {
                    return Ok(Exit::Compact(compacted));
                }
                Some(Order::Compact(compacted)) => compacting = Some(compacted),
                // What was delivered is pumped at the top of the loop, once no turn runs.
                Some(Order::Ring) => {}
                Some(Order::Release) => released = true,
                Some(order @ (Order::Cut(_) | Order::CutFor(_))) => {
                    let cut = match &order {
                        Order::Cut(delivery) => playing.contains(delivery),
                        Order::CutFor(delivery) => !playing.contains(delivery),
                        _ => false,
                    };
                    if turn.is_some() && cut {
                        cut_short = true;
                        cx.send_notification(CancelNotification::new(native_id.clone()))
                            .map_err(acp)?;
                    }
                }
                Some(Order::Cancel(answer)) => {
                    let running = turn.is_some();
                    if running {
                        cut_short = true;
                        cx.send_notification(CancelNotification::new(native_id.clone()))
                            .map_err(acp)?;
                    }
                    let _ = answer.send(running);
                }
            },
            status = child.wait() => {
                return status.map(Exit::Died).map_err(|e| e.to_string());
            }
            _ = tokio::time::sleep(idle), if turn.is_none() && turns.queued.is_empty() => {
                return Ok(Exit::Released);
            }
        }
    }
}

/// Flottille's MCP server, the session's only one, with the process's token in a header (which
/// keeps it out of the prompt cache's way).
pub(crate) fn mcp_server(server: &Server) -> McpServer {
    let mut http = McpServerHttp::new(MCP_SERVER, server.url.clone());
    http.headers = vec![HttpHeader::new(
        "Authorization",
        format!("Bearer {}", server.token),
    )];
    McpServer::Http(http)
}

/// What the agent has now, a value named `default` standing for the agent's recommended one when
/// it names it.
fn taken_of(options: &Value) -> Choices {
    let current = |category| {
        let option = find_option(options, category)?;
        let value = option["currentValue"].as_str()?;
        let recommended = option["_meta"]["jetbrains"]["air"]["recommendedValue"].as_str();
        Some(match recommended {
            Some(recommended) if value == "default" => recommended.to_owned(),
            _ => value.to_owned(),
        })
    };
    // An effort is never kept as `default`: it is the one Flottille applies for it, else none.
    let effort = match current("thought_level") {
        Some(effort) if effort == provider::OWN_CHOICE => own_choice(options, "thought_level"),
        effort => effort,
    };
    Choices {
        model: current("model"),
        effort,
        mode: current("mode"),
    }
}

/// What a session left on its provider's own choice (`default`) of a model or an effort runs
/// with, by its name: what the agent says it stands for, else the first model it lists or the
/// middle of the efforts it offers. `None` when the option already names a value.
fn own_choice(options: &Value, category: &str) -> Option<String> {
    let option = find_option(options, category)?;
    if option["currentValue"].as_str()? != provider::OWN_CHOICE {
        return None;
    }
    let offered = providers::values(&option);
    let recommended = option["_meta"]["jetbrains"]["air"]["recommendedValue"].as_str();
    let found = match category {
        "model" => provider::default_model(
            offered.iter().map(String::as_str),
            providers::alias_of(&option),
        ),
        _ => recommended
            .filter(|r| offered.iter().any(|o| o == r))
            .or_else(|| provider::middle_effort(&offered).map(String::as_str)),
    };
    found.map(str::to_owned)
}

/// What runs instead of the model a session was stored on when the agent does not offer it as it
/// is: the newest offered of its family (`provider::resolved_model`), else the agent's default;
/// with why, as the conversation says it. `None` when it is offered, or nothing can replace it.
fn runs_instead(options: &Value, asked: &str) -> Option<(String, String)> {
    let option = find_option(options, "model")?;
    let offered = providers::values(&option);
    let ids = || offered.iter().map(String::as_str);
    if provider::listed_model(ids(), asked).is_some() {
        return None;
    }
    if let Some(newest) = provider::resolved_model(ids(), asked) {
        let why = format!("the model {asked} is no longer offered by the agent: running {newest}");
        return Some((newest.to_owned(), why));
    }
    default_instead(options, asked)
}

/// The agent's default model, run instead of `asked`; with why, as the conversation says it.
fn default_instead(options: &Value, asked: &str) -> Option<(String, String)> {
    let option = find_option(options, "model")?;
    let offered = providers::values(&option);
    let default = provider::default_model(
        offered.iter().map(String::as_str),
        providers::alias_of(&option),
    )?;
    let why = format!("the agent does not offer the model {asked}: running {default}, its default");
    Some((default.to_owned(), why))
}

/// Why an option was not set: the agent refused the value, or could not answer (its process or
/// its service failed), which says nothing of the value.
enum Unset {
    Refused(String),
    Broken(String),
}

/// Sets one option as the user chose it: the agent's options as they are then, with why when it
/// took another value than the one asked; or why it could not.
async fn set_option(
    cx: &ConnectionTo<AcpAgent>,
    native_id: &str,
    options: &Value,
    category: &str,
    word: &str,
    value: &str,
) -> Result<(Value, Option<String>), Unset> {
    let option = find_option(options, category).ok_or_else(|| {
        Unset::Refused(format!(
            "the agent has no {word} option: it cannot take {value}"
        ))
    })?;
    let offered = providers::values(&option);
    // A model may be asked without its date suffix: the session's own id is what is set.
    let listed = match category {
        "model" => {
            flottille_core::provider::listed_model(offered.iter().map(String::as_str), value)
        }
        _ => offered
            .iter()
            .map(String::as_str)
            .find(|offered| *offered == value),
    };
    let Some(value) = listed.map(str::to_owned) else {
        return Err(Unset::Refused(format!(
            "the agent does not offer the {word} {value}: it offers {}",
            offered.join(", ")
        )));
    };
    let id = option["id"].as_str().unwrap_or_default().to_owned();
    let answer = cx
        .send_request(SetSessionConfigOptionRequest::new(
            native_id.to_owned(),
            id,
            SessionConfigOptionValue::value_id(value.clone()),
        ))
        .block_task()
        .await
        .map_err(|e| {
            let reason = format!(
                "the agent refused the {word} {value}: {e}; it offers {}",
                offered.join(", ")
            );
            // An agent refuses a value as invalid; any other error is its process's or its
            // service's.
            match e.code {
                ErrorCode::InvalidParams
                | ErrorCode::InvalidRequest
                | ErrorCode::MethodNotFound => Unset::Refused(reason),
                _ => Unset::Broken(format!("the agent could not set the {word} {value}: {e}")),
            }
        })?;
    let options = serde_json::to_value(&answer).unwrap_or_default()["configOptions"].clone();
    let taken = find_option(&options, category).map(|o| o["currentValue"].clone());
    let other = (taken.as_ref().and_then(Value::as_str) != Some(value.as_str())).then(|| {
        format!(
            "the agent took the {word} {} when {value} was asked",
            taken.unwrap_or_default()
        )
    });
    Ok((options, other))
}

/// Sets the model and the effort the user changed to, the model first. A value the agent refuses
/// never fails it: it goes on with its previous options, and the refusal is said; one it replaced
/// with another is what it has now. Whether a value could not be answered at all: it stays
/// pending, for the next prompt.
async fn apply_pending(
    cx: &ConnectionTo<AcpAgent>,
    native_id: &str,
    options: &mut Value,
    events: &Arc<dyn Events>,
    pending: &Choices,
) -> bool {
    let mut settled = Choices::default();
    let mut changed = Choices::default();
    let mut refused = Vec::new();
    let mut held = false;
    for (category, word, value, settled, changed) in [
        (
            "model",
            "model",
            &pending.model,
            &mut settled.model,
            &mut changed.model,
        ),
        (
            "thought_level",
            "effort",
            &pending.effort,
            &mut settled.effort,
            &mut changed.effort,
        ),
    ] {
        let Some(value) = value else { continue };
        match set_option(cx, native_id, options, category, word, value).await {
            Ok((set, _)) => {
                *options = set;
                *settled = Some(value.clone());
                *changed = find_option(options, category)
                    .and_then(|option| option["currentValue"].as_str().map(str::to_owned));
            }
            Err(Unset::Refused(reason)) => {
                *settled = Some(value.clone());
                refused.push(reason);
            }
            Err(Unset::Broken(reason)) => {
                eprintln!("flottille daemon: session {native_id}: {reason}; kept for later");
                held = true;
            }
        }
    }
    // A model the agent set back on its own effort (the one before is not the new model's) runs
    // with the effort Flottille names for it, as a new session does.
    if pending.effort.is_none()
        && !held
        && let Some(own) = own_choice(options, "thought_level")
    {
        // Nothing waits for it: an agent that does not take it is shown by the name anyway.
        if let Ok((set, _)) =
            set_option(cx, native_id, options, "thought_level", "effort", &own).await
        {
            *options = set;
        }
    }
    events.options_set(settled, changed, taken_of(options), options, refused);
    held
}

fn find_option(options: &Value, category: &str) -> Option<Value> {
    options
        .as_array()?
        .iter()
        .find(|o| o["category"] == category)
        .cloned()
}

/// The agent's own permission prompt, answered at once: one of the session's own tools is
/// allowed, anything else rejected. The tool's name, the outcome, and whether it was allowed.
fn answer_permission(
    request: &RequestPermissionRequest,
    tools: &[String],
    provider: &Provider,
) -> (String, RequestPermissionOutcome, bool) {
    let call = serde_json::to_value(&request.tool_call).unwrap_or_default();
    // Only the tool name the agent states counts: a title is text the model can shape.
    let named = (provider.stated_tool)(&call);
    let tool = named
        .or(call["title"].as_str())
        .unwrap_or_default()
        .to_owned();
    let allowed = named.is_some_and(|name| tools.iter().any(|tool| tool == name));
    let kinds: &[PermissionOptionKind] = if allowed {
        &[PermissionOptionKind::AllowOnce]
    } else {
        &[
            PermissionOptionKind::RejectOnce,
            PermissionOptionKind::RejectAlways,
        ]
    };
    let option = kinds
        .iter()
        .find_map(|kind| request.options.iter().find(|o| &o.kind == kind));
    let outcome = match option {
        Some(option) => RequestPermissionOutcome::Selected(SelectedPermissionOutcome::new(
            option.option_id.clone(),
        )),
        None => RequestPermissionOutcome::Cancelled,
    };
    (tool, outcome, allowed && option.is_some())
}

/// What a session's agent says of its provider's account, not of the session: the windows of its
/// usage limits. A name inside the daemon: no event nor method has it.
pub const PROVIDER_LIMITS: &str = "account_limits";

/// The event of an ACP session update, without its `agent` and `replay`; `None` for an update
/// Flottille does not keep.
fn event_of(update: &Value) -> Option<(&'static str, Map<String, Value>)> {
    let text = || {
        let content = &update["content"];
        if content["type"] != "text" {
            return None;
        }
        // Whole: what records it masks it before it cuts it (`cut`).
        Some(json!({"text": content["text"].as_str()?}))
    };
    let (name, data) = match update["sessionUpdate"].as_str()? {
        "user_message_chunk" => ("agent.user_message", text()?),
        "agent_message_chunk" => {
            let mut data = text()?;
            // The pieces that share an id are one message; another id starts another.
            if let Some(id) = update["messageId"].as_str() {
                data["message_id"] = id.into();
            }
            ("agent.message", data)
        }
        "agent_thought_chunk" => ("agent.thought", text()?),
        kind @ ("tool_call" | "tool_call_update") => {
            let meta = &update["_meta"];
            let compaction = !meta["contextCompaction"].is_null()
                || !meta["jetbrains"]["air"]["contextCompaction"].is_null();
            if compaction && update["status"] == "completed" {
                ("agent.compacted", json!({}))
            } else {
                let mut call =
                    json!({"id": update["toolCallId"], "update": kind == "tool_call_update"});
                for (from, to) in [
                    ("title", "title"),
                    ("kind", "kind"),
                    ("status", "status"),
                    ("locations", "locations"),
                    ("content", "content"),
                    ("rawInput", "raw_input"),
                    ("rawOutput", "raw_output"),
                ] {
                    if let Some(value) = update.get(from) {
                        call[to] = value.clone();
                    }
                }
                // A launch is kept under the kinds every window reads, one of before included.
                let input = &call["raw_input"];
                if input["title"].is_string() && input["brief"].is_string() {
                    call["raw_input"] = crate::mcp::launch_kind(input.clone());
                }
                // A tool's image is a file of the agent's folder, never base64 in an event: the
                // providers' own report of the call holds the bytes the tool answered.
                for key in ["content", "raw_output"] {
                    without_picture_bytes(&mut call[key]);
                }
                ("agent.tool_call", call)
            }
        }
        "plan" => ("agent.plan", json!({"entries": update["entries"]})),
        "usage_update" => (
            "agent.usage",
            // A size of 0 is how an agent that does not know its window yet says so (ACP wants
            // a number): the event says `null`.
            json!({"used": update["used"], "size": update["size"].as_u64().filter(|s| *s > 0),
                "cost": update["cost"]}),
        ),
        "current_mode_update" => (
            "agent.mode_changed",
            json!({"mode": update["currentModeId"]}),
        ),
        "config_option_update" => (
            "agent.options_changed",
            json!({"options": update["configOptions"]}),
        ),
        // The usage limits of the provider's account, from a bridge of Flottille's.
        "session_info_update" if update["_meta"]["flottille"]["limits"].is_array() => (
            PROVIDER_LIMITS,
            json!({"limits": update["_meta"]["flottille"]["limits"]}),
        ),
        "session_info_update" => {
            let failure = &update["_meta"]["jetbrains"]["air"]["sessionFailure"];
            let message = json!({"message": failure["message"]});
            match (failure["severity"].as_str(), failure["category"].as_str()) {
                (Some("warning"), _) => ("agent.provider_wait", message),
                (Some("error"), Some("limit")) => ("agent.provider_limit", message),
                (Some("error"), _) => ("agent.provider_error", message),
                _ => return None,
            }
        }
        _ => return None,
    };
    match data {
        Value::Object(map) => Some((name, map)),
        _ => None,
    }
}

/// The bytes of every image in `value` (MCP `image` content, ACP's, Claude's `source`) replaced by
/// a note: what a reader of the event needs is that there was one.
fn without_picture_bytes(value: &mut Value) {
    const LEFT_OUT: &str = "[image bytes left out]";
    match value {
        Value::Object(object) => {
            if object.get("type").is_some_and(|kind| kind == "image") {
                if object.contains_key("data") {
                    object.insert("data".into(), LEFT_OUT.into());
                }
                if let Some(Value::Object(source)) = object.get_mut("source")
                    && source.contains_key("data")
                {
                    source.insert("data".into(), LEFT_OUT.into());
                }
            }
            object.values_mut().for_each(without_picture_bytes);
        }
        Value::Array(items) => items.iter_mut().for_each(without_picture_bytes),
        _ => {}
    }
}

/// A piece of a text cut at the limit, saying how much was left out; one that is cut is masked
/// whole first, as a cut inside a secret would leave a part no mask knows.
pub(crate) fn cut(text: &str, secrets: &Secrets) -> String {
    if text.len() <= TEXT_LIMIT {
        return text.to_owned();
    }
    let text = secrets.mask(text);
    if text.len() <= TEXT_LIMIT {
        return text;
    }
    let mut end = TEXT_LIMIT;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}‹+{} chars›", &text[..end], text[end..].chars().count())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_prompt_not_starting_with_flottille_s_marker_is_never_sent() {
        for text in [
            "/init",
            " /review src",
            "\n/compact",
            "@README.md",
            "!`id`",
            "",
            "hello",
        ] {
            assert!(prompt_text(text.to_owned()).is_err(), "{text:?}");
        }
        let delivery = "[flottille:brief]\n/init and @README.md and !`id`".to_owned();
        assert_eq!(prompt_text(delivery.clone()), Ok(delivery));
    }

    #[test]
    fn a_message_chunk_keeps_the_id_of_its_message_when_it_has_one() {
        let chunk = |extra: Value| {
            let mut update = json!({"sessionUpdate": "agent_message_chunk",
                "content": {"type": "text", "text": "hi"}});
            update
                .as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            event_of(&update).unwrap().1
        };
        assert_eq!(chunk(json!({"messageId": "m1"}))["message_id"], "m1");
        assert!(!chunk(json!({})).contains_key("message_id"));
    }

    #[test]
    fn an_image_in_the_output_of_a_tool_never_reaches_an_event() {
        let bytes = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAAB";
        // Codex gives MCP content as it came, Claude a tool result's own blocks, ACP its content.
        for output in [
            json!([{"type": "text", "text": "shot"},
                {"type": "image", "mimeType": "image/png", "data": bytes}]),
            json!([{"type": "image", "source": {"type": "base64", "media_type": "image/png",
                "data": bytes}}]),
        ] {
            let update = json!({"sessionUpdate": "tool_call_update", "toolCallId": "c",
                "status": "completed", "rawOutput": output,
                "content": [{"type": "content",
                    "content": {"type": "image", "mimeType": "image/png", "data": bytes}}]});
            let (_, data) = event_of(&update).unwrap();
            let event = Value::Object(data).to_string();
            assert!(!event.contains("iVBOR"), "{event}");
        }
        let text = json!({"sessionUpdate": "tool_call_update", "toolCallId": "c",
            "rawOutput": [{"type": "text", "text": "kept"}]});
        assert!(
            Value::Object(event_of(&text).unwrap().1)
                .to_string()
                .contains("kept")
        );
    }

    #[test]
    fn a_launch_is_kept_under_the_kinds_a_window_of_before_reads() {
        for (said, kept) in [("helper", "child"), ("session", "led"), ("led", "led")] {
            let update = json!({"sessionUpdate": "tool_call_update", "toolCallId": "c",
                "rawInput": {"kind": said, "title": "Login", "brief": "Fix it."}});
            let (_, data) = event_of(&update).unwrap();
            assert_eq!(data["raw_input"]["kind"], kept);
        }
    }

    #[test]
    fn updates_become_events_and_a_compaction_is_its_own() {
        let message = json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "hi"}});
        assert_eq!(event_of(&message).unwrap().0, "agent.message");
        let image = json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "image"}});
        assert!(event_of(&image).is_none());
        let compaction = json!({"sessionUpdate": "tool_call", "toolCallId": "c", "status": "completed",
            "_meta": {"jetbrains": {"air": {"contextCompaction": {"version": 1}}}}});
        assert_eq!(event_of(&compaction).unwrap().0, "agent.compacted");
        let wait = json!({"sessionUpdate": "session_info_update",
            "_meta": {"jetbrains": {"air": {"sessionFailure": {"severity": "warning", "message": "overloaded"}}}}});
        assert_eq!(event_of(&wait).unwrap().0, "agent.provider_wait");
        let limit = json!({"sessionUpdate": "session_info_update",
            "_meta": {"jetbrains": {"air": {"sessionFailure": {"severity": "error", "category": "limit"}}}}});
        assert_eq!(event_of(&limit).unwrap().0, "agent.provider_limit");
        let error = json!({"sessionUpdate": "session_info_update",
            "_meta": {"jetbrains": {"air": {"sessionFailure": {"severity": "error", "category": "service"}}}}});
        assert_eq!(event_of(&error).unwrap().0, "agent.provider_error");
        let commands =
            json!({"sessionUpdate": "available_commands_update", "availableCommands": []});
        assert!(event_of(&commands).is_none());
    }

    #[test]
    fn a_long_text_is_cut_and_says_how_much() {
        let text = "é".repeat(TEXT_LIMIT);
        let secrets = Secrets::new(&Default::default(), &[]);
        let kept = cut(&text, &secrets);
        assert!(kept.ends_with(&format!("‹+{} chars›", TEXT_LIMIT / 2)));
        assert_eq!(cut("short", &secrets), "short");
    }
}

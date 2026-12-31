//! What OpenCode says of its model's provider, on its own HTTP server (`docs/reference/acp.md`,
//! "OpenCode"): its ACP agent says nothing while OpenCode tries a refused request again, however long
//! it waits. `opencode acp` always runs that server, and its ACP agent reads the same stream of
//! events: Flottille gives it a port, and listens there with the password it set.
//!
//! 2.x takes no port, and says the same in a notification of its ACP agent (`retried`).
//!
//! What is not understood, or not heard, changes nothing: the turn goes on as ACP says it.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use bytes::Bytes;
use flottille_core::store::now_ms;
use http_body_util::{BodyExt, Empty};
use hyper::body::Incoming;
use hyper::{Request, header};
use hyper_util::rt::TokioIo;
use serde_json::Value;
use tokio::net::TcpStream;
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};

use crate::providers::Env;
use crate::sweep::STUCK_MS;

/// How long the server may take to open the stream, and how long before it is asked again.
const OPENS: Duration = Duration::from_secs(2);
const AGAIN: Duration = Duration::from_secs(2);
/// A line longer than this is no news of the provider's: a piece of the conversation, let go.
const LINE_BYTES: usize = 256 * 1024;
/// OpenCode's own delays between two tries stay under this (`session/retry.ts`): a longer one is
/// what the provider asked for.
const OWN_DELAY_MS: u64 = 60_000;

/// The server of one process of OpenCode's.
pub struct Server {
    port: u16,
    password: String,
}

/// What the provider of the session's model did.
#[derive(Debug, PartialEq)]
pub enum Said {
    /// It refused a request, which OpenCode sends again by itself soon.
    Retrying(String),
    /// Its usage limit is reached: OpenCode would wait for it in silence.
    Limit {
        message: String,
        reset_at: Option<u64>,
    },
    /// It refused for good the request of the turn that ends, for a limit.
    Refused,
}

/// A tool of OpenCode's own that a turn ran, by its name.
#[derive(Debug, PartialEq)]
pub struct Foreign {
    pub tool: String,
    /// It ended `failed`, in words the start check did not see: a turn that is cut ends so the calls
    /// it had begun.
    pub failed: bool,
}

/// How long a call of a tool that is not Flottille's may run: one of a name OpenCode does not have is
/// refused at once.
const REFUSED_WITHIN: Duration = Duration::from_secs(5);

/// The tools a session's agent runs, watched for one that is not Flottille's (`docs/agents.md`, "The
/// watch of OpenCode"): the start check does not see one that comes later, or with a sign-in. A model
/// may well call a name it was not offered: OpenCode reports that call too, then fails it in the
/// words the check saw (`refusals`), or before it begins. Any other end of it, or none, is a tool that
/// ran.
pub struct Watch {
    tools: Vec<String>,
    refusals: Vec<String>,
    /// The calls of Flottille's tools, by their ids.
    ours: HashSet<String>,
    /// The others that did not end, by their ids: the tool, and since when it runs.
    others: HashMap<String, (String, Option<Instant>)>,
}

impl Watch {
    /// Of an agent whose `tools` are named as OpenCode names them.
    pub fn of(tools: &[String], refusals: Vec<String>) -> Watch {
        Watch {
            tools: tools.to_vec(),
            refusals,
            ours: HashSet::new(),
            others: HashMap::new(),
        }
    }

    /// What `update` says of a tool that is not Flottille's.
    pub fn heard(&mut self, update: &Value) -> Option<Foreign> {
        let kind = update["sessionUpdate"].as_str()?;
        if !matches!(kind, "tool_call" | "tool_call_update") {
            return None;
        }
        let id = update["toolCallId"].as_str().unwrap_or("?");
        // Its title is the tool's name when it begins, and what it does later. The name is judged before
        // the id, which a model provider may give again.
        if kind == "tool_call" {
            let name = update["name"].as_str().or(update["title"].as_str());
            let name = name.unwrap_or("?");
            // As the model wrote it: 1.x runs `flottille_run` for `Flottille_run`.
            if self
                .tools
                .iter()
                .any(|tool| tool.eq_ignore_ascii_case(name))
            {
                self.others.remove(id);
                self.ours.insert(id.to_owned());
                return None;
            }
            self.ours.remove(id);
            self.others.insert(id.to_owned(), (name.to_owned(), None));
        }
        if self.ours.contains(id) {
            return None;
        }
        let title = update["title"].as_str().unwrap_or(id);
        let (tool, since) = self
            .others
            .entry(id.to_owned())
            .or_insert_with(|| (title.to_owned(), None));
        let failed = match update["status"].as_str() {
            Some("completed") => false,
            Some("failed") => true,
            Some("in_progress") => {
                since.get_or_insert_with(Instant::now);
                return None;
            }
            _ => return None,
        };
        let (tool, ran) = (tool.clone(), since.is_some());
        self.others.remove(id);
        // It never began: 2.x fails so a call whose input it could not read.
        if failed && !ran {
            return None;
        }
        let refused = || {
            let said = said_of_call(update);
            self.refusals.iter().any(|begins| said.starts_with(begins))
        };
        (!failed || !refused()).then_some(Foreign { tool, failed })
    }

    /// When the first of the calls that run is a tool that ran.
    pub fn due(&self) -> Option<Instant> {
        let since = self.others.values().filter_map(|(_, since)| *since);
        since.min().map(|since| since + REFUSED_WITHIN)
    }

    /// The tool whose call has run that long.
    pub fn overdue(&self) -> Option<Foreign> {
        let mut others = self.others.values();
        let (tool, _) = others
            .find(|(_, since)| since.is_some_and(|since| since.elapsed() >= REFUSED_WITHIN))?;
        Some(Foreign {
            tool: tool.clone(),
            failed: false,
        })
    }

    /// The turn is over: what it did not end of its calls runs no more.
    pub fn turn_ended(&mut self) {
        self.ours.clear();
        self.others.clear();
    }
}

/// What a call that ended says, its first text.
pub fn said_of_call(update: &Value) -> &str {
    update["content"][0]["content"]["text"]
        .as_str()
        .unwrap_or_default()
}

impl Server {
    /// A server on a port free now, for a process given `env`; `None` when there is none, and the
    /// process then picks its own, unheard.
    pub fn of(env: &Env) -> Option<Server> {
        let (_, password) = env
            .iter()
            .find(|(name, _)| name == "OPENCODE_SERVER_PASSWORD")?;
        let free = std::net::TcpListener::bind(("127.0.0.1", 0)).ok()?;
        Some(Server {
            port: free.local_addr().ok()?.port(),
            password: password.to_str()?.to_owned(),
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Listens to what is said of `session` until the receiver is dropped. The stream is open when
    /// it returns, if the server answers: nothing of the first turn is missed.
    pub async fn listen(self, session: String) -> UnboundedReceiver<Said> {
        let (say, said) = mpsc::unbounded_channel();
        let mut stream = self.open().await;
        tokio::spawn(async move {
            let listening = async {
                loop {
                    if let Some(stream) = stream.take() {
                        read(stream, &session, &say).await;
                    }
                    tokio::time::sleep(AGAIN).await;
                    stream = self.open().await;
                }
            };
            tokio::select! {
                () = listening => {}
                () = say.closed() => {}
            }
        });
        said
    }

    async fn open(&self) -> Option<Incoming> {
        tokio::time::timeout(OPENS, self.events()).await.ok()?
    }

    async fn events(&self) -> Option<Incoming> {
        let stream = TcpStream::connect(("127.0.0.1", self.port)).await.ok()?;
        let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
            .await
            .ok()?;
        tokio::spawn(connection);
        let sign_in = STANDARD.encode(format!("opencode:{}", self.password));
        let request = Request::get("/global/event")
            .header(header::HOST, format!("127.0.0.1:{}", self.port))
            .header(header::AUTHORIZATION, format!("Basic {sign_in}"))
            .header(header::ACCEPT, "text/event-stream")
            .body(Empty::<Bytes>::new())
            .ok()?;
        let response = sender.send_request(request).await.ok()?;
        response.status().is_success().then(|| response.into_body())
    }
}

/// Says what `stream` tells of `session`, until it ends.
async fn read(mut stream: Incoming, session: &str, say: &UnboundedSender<Said>) {
    let mut line = Vec::new();
    while let Some(Ok(frame)) = stream.frame().await {
        let Ok(data) = frame.into_data() else {
            continue;
        };
        for piece in data.split_inclusive(|byte| *byte == b'\n') {
            if line.len() <= LINE_BYTES {
                line.extend_from_slice(piece);
            }
            if piece.ends_with(b"\n") {
                if line.len() <= LINE_BYTES
                    && let Some(said) = said(&line, session, now_ms())
                {
                    let _ = say.send(said);
                }
                line.clear();
            }
        }
    }
}

/// What one line of the stream says of `session`'s provider.
fn said(line: &[u8], session: &str, now: u64) -> Option<Said> {
    let data = std::str::from_utf8(line).ok()?.strip_prefix("data:")?;
    // The stream holds the whole conversation, piece by piece: only these are read.
    if !["\"session.status\"", "\"session.error\""]
        .iter()
        .any(|name| data.contains(name))
    {
        return None;
    }
    let event: Value = serde_json::from_str(data).ok()?;
    let (name, of) = (&event["payload"]["type"], &event["payload"]["properties"]);
    if of["sessionID"] != session {
        return None;
    }
    match name.as_str()? {
        "session.status" if of["status"]["type"] == "retry" => Some(retry(&of["status"], now)),
        // 402 and 429: the provider's limits, as `billing_error` and `rate_limit` are Claude's.
        "session.error" => (of["error"]["name"] == "APIError"
            && matches!(of["error"]["data"]["statusCode"].as_u64(), Some(402 | 429)))
        .then_some(Said::Refused),
        _ => None,
    }
}

/// What an ACP `update` of OpenCode 2.x says of its session's provider: a request refused, which it sends
/// again by itself.
pub fn retried(update: &Value, now: u64) -> Option<Said> {
    let retry = update.get("_meta")?.get("opencode/retry")?;
    let error = &retry["error"];
    let message = error["message"]
        .as_str()
        .unwrap_or("the request was refused");
    let asked = error["retryAfterMs"].as_u64();
    let next = retry["nextRetryAt"]
        .as_str()
        .and_then(|at| at.parse::<jiff::Timestamp>().ok())
        .and_then(|at| u64::try_from(at.as_millisecond()).ok())
        .map(|at| at.saturating_sub(now));
    // As for 1.x: the turn has nothing to wait for.
    if asked.max(next).is_some_and(|wait| wait >= STUCK_MS) {
        return Some(Said::Limit {
            message: message.to_owned(),
            reset_at: asked
                .filter(|wait| *wait > OWN_DELAY_MS)
                .map(|wait| now + wait),
        });
    }
    Some(Said::Retrying(format!(
        "the provider is retrying (attempt {}): {message}",
        retry["attempt"]
    )))
}

/// A request refused, which OpenCode sends again at `next`. A usage limit it names (OpenCode's own
/// models), or a wait longer than an agent may be quiet: the turn has nothing to wait for.
fn retry(status: &Value, now: u64) -> Said {
    let action = &status["action"];
    let reason = action["reason"].as_str();
    // The paid plan's words, without the link to the user's workspace that ends the others.
    let words = match reason {
        Some("account_rate_limit") => &action["message"],
        _ => &status["message"],
    };
    let message = words.as_str().unwrap_or("the request was refused");
    let next = status["next"].as_u64();
    let wait = next.map_or(0, |next| next.saturating_sub(now));
    if matches!(reason, Some("free_tier_limit" | "account_rate_limit")) || wait >= STUCK_MS {
        return Said::Limit {
            message: message.to_owned(),
            reset_at: next.filter(|_| wait > OWN_DELAY_MS),
        };
    }
    Said::Retrying(format!(
        "the provider is retrying (attempt {}): {message}",
        status["attempt"]
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const NOW: u64 = 1_800_000_000_000;

    fn heard(kind: &str, properties: Value) -> Option<Said> {
        let mut event = json!({"directory": "/app", "payload": {"id": "evt_1", "type": kind,
            "properties": properties}});
        event["payload"]["properties"]["sessionID"] = "ses_1".into();
        said(format!("data: {event}\n").as_bytes(), "ses_1", NOW)
    }

    fn retry_heard(status: Value) -> Option<Said> {
        let mut status = status;
        status["type"] = "retry".into();
        status["attempt"] = 1.into();
        heard("session.status", json!({"status": status}))
    }

    #[test]
    fn a_limit_of_opencode_s_own_models_is_a_limit_its_reset_known_or_not() {
        let free = json!({"message": "Free usage exceeded, subscribe to Go", "next": NOW + 2_300,
            "action": {"reason": "free_tier_limit", "provider": "opencode",
                "title": "Free limit reached", "message": "Subscribe to OpenCode Go",
                "label": "subscribe", "link": "https://opencode.ai/go"}});
        let message = "Free usage exceeded, subscribe to Go".to_owned();
        assert_eq!(
            retry_heard(free.clone()),
            Some(Said::Limit {
                message: message.clone(),
                reset_at: None
            }),
            "OpenCode's own delay is no reset"
        );
        let mut later = free;
        later["next"] = (NOW + 7_200_000).into();
        assert_eq!(
            retry_heard(later),
            Some(Said::Limit {
                message,
                reset_at: Some(NOW + 7_200_000)
            })
        );
    }

    #[test]
    fn the_words_of_the_paid_plan_s_limit_leave_the_workspace_s_link_out() {
        let said = retry_heard(json!({
            "message": "5 hour usage limit reached. It will reset in 2 hours - \
                https://opencode.ai/workspace/wrk_invented/go",
            "next": NOW + 7_200_000,
            "action": {"reason": "account_rate_limit",
                "message": "5 hour usage limit reached. It will reset in 2 hours"}}));
        assert_eq!(
            said,
            Some(Said::Limit {
                message: "5 hour usage limit reached. It will reset in 2 hours".into(),
                reset_at: Some(NOW + 7_200_000)
            })
        );
    }

    #[test]
    fn another_provider_s_refusal_is_a_retry_unless_it_waits_too_long() {
        let short = json!({"message": "Too Many Requests", "next": NOW + 90_000});
        assert_eq!(
            retry_heard(short),
            Some(Said::Retrying(
                "the provider is retrying (attempt 1): Too Many Requests".into()
            ))
        );
        let long = json!({"message": "Rate limit reached", "next": NOW + 3_600_000});
        assert_eq!(
            retry_heard(long),
            Some(Said::Limit {
                message: "Rate limit reached".into(),
                reset_at: Some(NOW + 3_600_000)
            })
        );
    }

    fn call(id: &str, title: &str, status: &str, said: &str) -> Value {
        let kind = match status {
            "pending" => "tool_call",
            _ => "tool_call_update",
        };
        json!({"sessionUpdate": kind, "toolCallId": id, "title": title, "status": status,
            "content": [{"type": "content", "content": {"type": "text", "text": said}}]})
    }

    fn watch() -> Watch {
        let refusals = vec!["No tool named ".to_owned()];
        Watch::of(&["flottille_run".to_owned()], refusals)
    }

    fn play(updates: &[Value]) -> Option<Foreign> {
        let mut watch = watch();
        updates.iter().find_map(|update| watch.heard(update))
    }

    fn begun(title: &str) -> Vec<Value> {
        let running = call("1", "ls", "in_progress", "");
        vec![call("1", title, "pending", ""), running]
    }

    fn ended(title: &str, status: &str, said: &str) -> Vec<Value> {
        let mut updates = begun(title);
        updates.push(call("1", "ls", status, said));
        updates
    }

    fn ran(failed: bool) -> Option<Foreign> {
        Some(Foreign {
            tool: "bash".into(),
            failed,
        })
    }

    #[test]
    fn a_tool_that_is_not_flottille_s_is_a_breach_once_it_ran_and_a_name_refused_is_not() {
        for status in ["completed", "failed"] {
            assert_eq!(play(&ended("flottille_run", status, "x")), None);
        }
        let refused = ended("bash", "failed", "No tool named \"bash\" is");
        assert_eq!(play(&refused), None);
        assert_eq!(play(&ended("bash", "completed", "a.txt")), ran(false));
        assert_eq!(play(&ended("bash", "failed", "exit code 1")), ran(true));
        // One whose beginning was not heard is not taken for Flottille's.
        let alone = play(&[call("2", "flottille_run", "completed", "")]);
        assert!(alone.is_some());

        let mut watch = watch();
        for update in begun("bash") {
            assert_eq!(watch.heard(&update), None);
        }
        assert!(watch.due().is_some());
        assert_eq!(watch.overdue(), None, "it has just begun");
        watch.turn_ended();
        assert_eq!(watch.due(), None);
    }

    /// 1.x puts a name in lower case once the call is whole, after it said it.
    #[test]
    fn a_tool_of_flottille_s_whose_name_the_model_wrote_with_a_capital_is_flottille_s() {
        for status in ["completed", "failed"] {
            assert_eq!(play(&ended("Flottille_run", status, "x")), None);
        }
    }

    #[test]
    fn a_tool_whose_call_has_the_id_of_one_of_flottille_s_is_a_breach() {
        let mut again = ended("flottille_run", "completed", "x");
        again.extend(ended("bash", "completed", "a.txt"));
        assert_eq!(play(&again), ran(false));
    }

    /// As 2.x says one whose input it could not read.
    #[test]
    fn a_call_that_failed_before_it_began_is_no_breach() {
        let unread = call("1", "bash", "failed", "The tool input could not be parsed");
        assert_eq!(play(&[call("1", "bash", "pending", ""), unread]), None);
    }

    #[test]
    fn a_retry_that_opencode_2_says_by_acp_is_heard_as_one_of_its_server() {
        // As 2.7.0 says it.
        let retry = |after: Value| {
            json!({"sessionUpdate": "session_info_update", "_meta": {"opencode/retry": {
                "attempt": 2, "nextRetryAt": "2027-01-15T08:00:04.000Z", "error": {
                    "type": "provider.rate-limit", "message": "Too many requests", "status": 429,
                    "retryAfterMs": after}}}})
        };
        assert_eq!(
            retried(&retry(Value::Null), NOW),
            Some(Said::Retrying(
                "the provider is retrying (attempt 2): Too many requests".into()
            ))
        );
        assert_eq!(
            retried(&retry(json!(7_200_000)), NOW),
            Some(Said::Limit {
                message: "Too many requests".into(),
                reset_at: Some(NOW + 7_200_000)
            })
        );
        let other = json!({"sessionUpdate": "session_info_update", "title": "A title"});
        assert_eq!(retried(&other, NOW), None);
    }

    #[test]
    fn a_request_given_up_on_is_a_limit_by_its_status_alone() {
        let failed = |name: &str, status: u64| {
            heard(
                "session.error",
                json!({"error": {"name": name, "data": {"message": "no", "statusCode": status}}}),
            )
        };
        assert_eq!(failed("APIError", 429), Some(Said::Refused));
        assert_eq!(failed("APIError", 402), Some(Said::Refused));
        assert_eq!(failed("APIError", 500), None);
        assert_eq!(failed("UnknownError", 429), None);
    }

    #[test]
    fn what_is_not_understood_or_of_another_session_says_nothing() {
        assert_eq!(
            heard("session.status", json!({"status": {"type": "busy"}})),
            None
        );
        assert_eq!(heard("session.status", json!({"status": "retry"})), None);
        assert_eq!(heard("message.part.delta", json!({"delta": "hi"})), None);
        let other = json!({"payload": {"type": "session.status", "properties":
            {"sessionID": "ses_2", "status": {"type": "retry", "message": "no", "next": 0}}}});
        assert_eq!(
            said(format!("data: {other}\n").as_bytes(), "ses_1", NOW),
            None
        );
        for line in [
            "event: message\n",
            "\n",
            "data: \"session.status\"\n",
            "data: {\n",
        ] {
            assert_eq!(said(line.as_bytes(), "ses_1", NOW), None, "{line:?}");
        }
        assert_eq!(said(b"data: \xff\n", "ses_1", NOW), None);
    }
}

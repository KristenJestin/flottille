//! What OpenCode says of its model's provider, on its own HTTP server (`docs/reference/acp.md`,
//! "OpenCode"): its ACP agent says nothing while OpenCode tries a refused request again, however long
//! it waits. `opencode acp` always runs that server, and its ACP agent reads the same stream of
//! events: Flottille gives it a port, and listens there with the password it set.
//!
//! 2.x takes no port, and says the same in a notification of its ACP agent (`retried`).
//!
//! What is not understood, or not heard, changes nothing: the turn goes on as ACP says it.

use std::time::Duration;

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

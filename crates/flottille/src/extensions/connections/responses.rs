//! Flottille's own read of a browser's network (#1911): for each request the page made, its
//! method, its URL, its status, its content type and its response's body, and nothing else. The
//! server's own `network_request(s)` stay locked, since a request's details hold its headers and
//! body (the `Authorization` a page builds, the `Cookie` it sends, the `Set-Cookie` it gets): the
//! daemon calls them itself and keeps only those five. No header reaches the agent, no request
//! body (a form's password), and no body of a sign-in or token endpoint; a query value whose name
//! says it is a secret is masked, and the whole answer is masked and cut as every result is. Off
//! until the user turns it on, per connection, as a server's action.

use std::future::Future;

use serde_json::{Map, Value, json};

use super::adapters::Kind;
use crate::place::Place;

/// Its name, an action of Flottille's own in both browsers' adapters.
pub const RESPONSES: &str = "responses";

pub const DESCRIPTION: &str = "Reads the requests the page made: for each, its method, URL, \
    status, content type and response body. It never gives headers, cookies or request bodies, \
    nor the body of a sign-in or token endpoint. filter keeps the URLs that hold it.";

pub fn schema() -> Value {
    json!({"type": "object", "properties": {
        "filter": {"type": "string", "description": "A part of the URLs to keep."},
        "session": {"type": "string", "description": "As the other actions' session."},
    }, "additionalProperties": false})
}

/// The server's actions it reads through, which the server must serve.
pub fn reads_through(kind: Kind) -> [&'static str; 2] {
    match kind {
        Kind::Playwright => ["browser_network_requests", "browser_network_request"],
        Kind::AgentBrowser => [
            "agent_browser_network_requests",
            "agent_browser_network_request",
        ],
    }
}

/// The requests read at most, the latest.
const REQUESTS: usize = 20;
/// What the bodies take of the result's limit together; what is left goes to the lines.
const BODIES: usize = crate::mcp::RESULT_LIMIT - 4_000;

/// The page's requests, read through `call` (the daemon's own call of the server's action with
/// those arguments): the text the agent is given, or why they could not be read.
pub async fn read<F, Fut>(
    kind: Kind,
    arguments: &Map<String, Value>,
    place: &Place,
    call: F,
) -> Result<String, String>
where
    F: Fn(&'static str, Value) -> Fut,
    Fut: Future<Output = Option<Value>>,
{
    let filter = arguments.get("filter").and_then(Value::as_str);
    let [list, detail] = reads_through(kind);
    let mut asked = json!({});
    // agent-browser's own session; Playwright's is the server the call went to.
    if let Some(session) = arguments
        .get("session")
        .filter(|_| kind == Kind::AgentBrowser)
    {
        asked["session"] = session.clone();
    }
    let requests = match kind {
        Kind::Playwright => {
            let mut listed = json!({"static": false});
            if let Some(filter) = filter {
                listed["filter"] = json!(escaped(filter));
            }
            playwright_list(&answered(call(list, listed).await)?)
        }
        Kind::AgentBrowser => {
            let mut listed = asked.clone();
            if let Some(filter) = filter {
                listed["filter"] = json!(filter);
            }
            agent_browser_list(&answered(call(list, listed).await)?)
        }
    };
    let requests: Vec<Request> = requests
        .into_iter()
        .filter(|request| filter.is_none_or(|filter| request.url.contains(filter)))
        .collect();
    let left = requests.len().saturating_sub(REQUESTS);
    let requests = &requests[left..];
    let each = (BODIES / requests.len().max(1)).max(1_000);
    let mut lines = vec![
        "The page's requests, oldest first: Flottille gives no header, no cookie and no request \
         body."
            .to_owned(),
    ];
    if left > 0 {
        lines.push(format!("({left} earlier requests left out.)"));
    }
    for (number, request) in requests.iter().enumerate() {
        let mut request = request.clone();
        let mut body = None;
        let signs_in = signs_in(&request.url);
        if !signs_in && request.answered {
            match kind {
                Kind::Playwright => {
                    let index = request.id.parse::<u64>().unwrap_or_default();
                    let headers =
                        call(detail, json!({"index": index, "part": "response-headers"})).await;
                    request.kind = headers
                        .as_ref()
                        .and_then(|result| answered(Some(result.clone())).ok())
                        .and_then(|result| content_type(&result_text(&result)));
                    if request.kind.as_deref().is_some_and(textual) {
                        let said =
                            call(detail, json!({"index": index, "part": "response-body"})).await;
                        body = answered(said).ok().map(|result| result_text(&result));
                    }
                }
                Kind::AgentBrowser => {
                    let mut one = asked.clone();
                    one["requestId"] = json!(request.id);
                    let data = answered(call(detail, one).await)
                        .ok()
                        .map(|result| data_of(&result));
                    if let Some(data) = data {
                        request.kind = data["mimeType"].as_str().map(mime);
                        if let Some(status) = data["status"].as_i64() {
                            request.status = Some(status.to_string());
                        }
                        if request.kind.as_deref().is_some_and(textual) {
                            body = data["responseBody"].as_str().map(str::to_owned);
                        }
                    }
                }
            }
        }
        lines.push(format!(
            "{}. {} {} -> {}{}",
            number + 1,
            request.method,
            url_masked(&request.url),
            request.status.as_deref().unwrap_or("no answer"),
            request
                .kind
                .as_deref()
                .map(|kind| format!(" {kind}"))
                .unwrap_or_default()
        ));
        if signs_in {
            lines.push("[body left out: a sign-in or token endpoint]".to_owned());
        } else if let Some(body) = body.filter(|body| !body.is_empty()) {
            lines.push(crate::mcp::masked_cut(&body, place, each));
        }
    }
    if requests.is_empty() {
        lines.push("None since the page loaded.".to_owned());
    }
    Ok(lines.join("\n"))
}

/// A request, as a server lists it.
#[derive(Clone, Debug, PartialEq)]
struct Request {
    /// Its number (Playwright's) or id (agent-browser's).
    id: String,
    method: String,
    url: String,
    status: Option<String>,
    /// Whether a response came: only then is there a body to read.
    answered: bool,
    kind: Option<String>,
}

/// A result that is no error.
fn answered(result: Option<Value>) -> Result<Value, String> {
    match result {
        Some(result) if result["isError"] != true => Ok(result),
        _ => Err("the browser's server did not list the page's requests".to_owned()),
    }
}

/// The text of a result: Playwright's `### Result` section alone, without the page's that
/// follow it.
fn result_text(result: &Value) -> String {
    let text: Vec<&str> = result["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|block| block["text"].as_str())
        .collect();
    let text = text.join("\n");
    let Some(start) = text
        .find("### Result\n")
        .map(|at| at + "### Result\n".len())
    else {
        return text;
    };
    let mut kept = Vec::new();
    for line in text[start..].lines() {
        if FOLLOWING.iter().any(|title| line == format!("### {title}")) {
            break;
        }
        kept.push(line);
    }
    kept.join("\n")
}

/// The sections Playwright 0.0.86 writes after its result.
const FOLLOWING: [&str; 8] = [
    "Ran Playwright code",
    "Open tabs",
    "Page",
    "Modal state",
    "WebMCP tools",
    "Snapshot",
    "Events",
    "Paused",
];

/// Playwright's list: `<index>. [<METHOD>] <url> => [<status>] <text>`, `=> [FAILED] <why>`, or
/// no answer yet.
fn playwright_list(result: &Value) -> Vec<Request> {
    result_text(result)
        .lines()
        .filter_map(|line| {
            let (index, rest) = line.split_once(". [")?;
            index.parse::<u64>().ok()?;
            let (method, rest) = rest.split_once("] ")?;
            let (url, status) = match rest.rfind(" => [") {
                Some(at) => {
                    let said = &rest[at + " => [".len()..];
                    (&rest[..at], said.split_once(']').map(|(status, _)| status))
                }
                None => (rest, None),
            };
            let answered = status.is_some_and(|status| status.parse::<u16>().is_ok());
            Some(Request {
                id: index.to_owned(),
                method: method.to_owned(),
                url: url.to_owned(),
                status: status.map(str::to_owned),
                answered,
                kind: None,
            })
        })
        .collect()
}

/// agent-browser's JSON, as its MCP server gives it: `structuredContent.response.data`.
fn data_of(result: &Value) -> Value {
    result["structuredContent"]["response"]["data"].clone()
}

fn agent_browser_list(result: &Value) -> Vec<Request> {
    data_of(result)["requests"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|request| {
            let status = match (request["status"].as_i64(), request["error"].as_str()) {
                (Some(status), _) => Some(status.to_string()),
                (None, Some(_)) => Some("FAILED".to_owned()),
                _ => None,
            };
            Some(Request {
                id: request["requestId"].as_str()?.to_owned(),
                method: request["method"].as_str().unwrap_or("GET").to_owned(),
                url: request["url"].as_str()?.to_owned(),
                answered: request["status"].is_i64(),
                status,
                kind: request["mimeType"].as_str().map(mime),
            })
        })
        .collect()
}

/// The content type a header block says, without its parameters.
fn content_type(headers: &str) -> Option<String> {
    headers.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.trim()
            .eq_ignore_ascii_case("content-type")
            .then(|| mime(value))
    })
}

fn mime(value: &str) -> String {
    value
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
}

/// Whether a body of that type is text, as Playwright reads it: any other is a file it writes.
fn textual(mime: &str) -> bool {
    let Some((kind, sub)) = mime.split_once('/') else {
        return false;
    };
    kind == "text"
        || (kind == "application"
            && (matches!(
                sub,
                "json"
                    | "javascript"
                    | "x-javascript"
                    | "ecmascript"
                    | "graphql"
                    | "x-www-form-urlencoded"
            ) || sub.starts_with("xml")
                || sub.ends_with("+json")
                || sub.ends_with("+xml")))
        || (kind == "image" && matches!(sub, "svg" | "svg+xml"))
}

/// `filter` as a regular expression matching it as it is written.
fn escaped(filter: &str) -> String {
    filter
        .chars()
        .flat_map(|c| match "\\.+*?()|[]{}^$/".contains(c) {
            true => vec!['\\', c],
            false => vec![c],
        })
        .collect()
}

/// Parts of a name that say its value is a secret, compared in lower case without `_` nor `-`.
const SECRET_WORDS: [&str; 12] = [
    "token",
    "secret",
    "pass",
    "key",
    "auth",
    "credential",
    "session",
    "sig",
    "code",
    "jwt",
    "otp",
    "sid",
];

/// Parts of an address that say it signs in or hands out a token.
const SIGN_IN_WORDS: [&str; 11] = [
    "login",
    "logon",
    "signin",
    "auth",
    "token",
    "session",
    "password",
    "passwd",
    "credential",
    "sso",
    "saml",
];

fn compared(text: &str) -> String {
    text.chars()
        .filter(|c| !matches!(c, '_' | '-'))
        .flat_map(char::to_lowercase)
        .collect()
}

/// Whether `url` is a sign-in or token endpoint, by its host's and its path's words.
fn signs_in(url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(url) else {
        return true;
    };
    let words = format!(
        "{} {}",
        parsed.host_str().unwrap_or_default(),
        parsed.path()
    );
    let words = compared(&words);
    SIGN_IN_WORDS.iter().any(|word| words.contains(word))
}

/// `url` with each query value (and each of its fragment's, an OAuth answer's) whose name says it
/// is a secret masked.
fn url_masked(url: &str) -> String {
    let (rest, fragment) = match url.split_once('#') {
        Some((rest, fragment)) => (rest, Some(fragment)),
        None => (url, None),
    };
    let (path, query) = match rest.split_once('?') {
        Some((path, query)) => (path, Some(query)),
        None => (rest, None),
    };
    let mut said = path.to_owned();
    if let Some(query) = query {
        said.push('?');
        said.push_str(&pairs_masked(query));
    }
    if let Some(fragment) = fragment {
        said.push('#');
        said.push_str(&pairs_masked(fragment));
    }
    said
}

fn pairs_masked(pairs: &str) -> String {
    pairs
        .split('&')
        .map(|pair| match pair.split_once('=') {
            Some((name, _)) if secret_name(name) => format!("{name}=[masked]"),
            _ => pair.to_owned(),
        })
        .collect::<Vec<_>>()
        .join("&")
}

fn secret_name(name: &str) -> bool {
    let decoded: String = url::form_urlencoded::parse(name.as_bytes())
        .map(|(name, _)| name.into_owned())
        .collect();
    let name = compared(&decoded);
    SECRET_WORDS.iter().any(|word| name.contains(word))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_query_value_is_masked_and_the_others_kept() {
        assert_eq!(
            url_masked("https://a.example.com/x?page=2&api_key=k1&Access-Token=t#id_token=j"),
            "https://a.example.com/x?page=2&api_key=[masked]&Access-Token=[masked]#id_token=[masked]"
        );
        assert_eq!(
            url_masked("https://a.example.com/x"),
            "https://a.example.com/x"
        );
    }

    #[test]
    fn a_sign_in_or_token_endpoint_is_known_by_its_words() {
        for url in [
            "https://app.example.com/api/login",
            "https://app.example.com/oauth/token",
            "https://auth.example.com/x",
            "https://app.example.com/api/sign-in",
            "https://app.example.com/api/session",
        ] {
            assert!(signs_in(url), "{url}");
        }
        assert!(!signs_in("https://app.example.com/api/items?token=1"));
    }

    #[test]
    fn playwright_s_list_is_read_line_by_line() {
        let result = json!({"content": [{"type": "text", "text": "### Result\n\
            1. [GET] https://a.example.com/x => [200] OK\n\
            2. [POST] https://a.example.com/y => [FAILED] net::ERR_ABORTED\n\
            3. [GET] https://a.example.com/z\n\nNote: 2 static requests not shown\n\
            ### Page\n- Page URL: https://a.example.com/"}]});
        let listed = playwright_list(&result);
        assert_eq!(listed.len(), 3, "{listed:?}");
        assert_eq!(listed[0].status.as_deref(), Some("200"));
        assert!(listed[0].answered);
        assert_eq!(listed[1].status.as_deref(), Some("FAILED"));
        assert!(!listed[1].answered);
        assert_eq!(listed[2].status, None);
    }

    #[test]
    fn a_body_is_read_only_when_it_is_text() {
        assert!(textual("application/json"));
        assert!(textual("application/problem+json"));
        assert!(textual("text/html"));
        assert!(!textual("image/png"));
        assert!(!textual("application/octet-stream"));
    }
}

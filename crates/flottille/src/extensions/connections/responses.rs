//! Flottille's own read of a browser's network (#1911): for each request the page made, its
//! method, its URL, its status, its content type and its response's body, and nothing else. The
//! server's own `network_request(s)` stay locked, since a request's details hold its headers and
//! body (the `Authorization` a page builds, the `Cookie` it sends, the `Set-Cookie` it gets): the
//! daemon calls them itself and keeps only those five, and only from a server whose pinned schema
//! says it answers them apart (`unserved`). No header reaches the agent, no request body (a form's
//! password), and no body of a sign-in or token endpoint; a query value, a path's token or a
//! body's value whose name says it is a secret is masked, and the whole answer is masked and cut
//! as every result is. Off until the user turns it on, per connection, as a server's action.

use std::future::Future;

use serde_json::{Map, Value, json};

use super::Listing;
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

/// Why the server of `listing` cannot serve the read: it does not serve, with the arguments the
/// read relies on, the actions it reads through. A Playwright whose `browser_network_request` takes
/// no `part` answers a request's whole detail, its headers and its request body among them.
pub fn unserved(listing: &Listing, kind: Kind) -> Option<String> {
    let [list, detail] = reads_through(kind);
    let takes = |action: &str, argument: &str| {
        listing
            .action(action)
            .is_some_and(|action| action.schema["properties"].get(argument).is_some())
    };
    let served = match kind {
        Kind::Playwright => {
            let parts = listing
                .action(detail)
                .map(|action| action.schema["properties"]["part"]["enum"].clone())
                .unwrap_or_default();
            let part = |name: &str| {
                parts
                    .as_array()
                    .is_some_and(|all| all.contains(&json!(name)))
            };
            listing.action(list).is_some()
                && takes(detail, "index")
                && part("response-headers")
                && part("response-body")
        }
        Kind::AgentBrowser => listing.action(list).is_some() && takes(detail, "requestId"),
    };
    if served {
        return None;
    }
    Some(match kind {
        Kind::Playwright => format!(
            "not served: Flottille reads the page's requests through {list}, and through {detail} \
             one part at a time (index, and part response-headers or response-body), which this \
             version of the server does not serve"
        ),
        Kind::AgentBrowser => format!(
            "not served: Flottille reads the page's requests through {list} and {detail} (with \
             requestId), which agent-browser serves only with --tools core,network on its command"
        ),
    })
}

/// The argument of Playwright's list that leaves the static resources out, as the pinned schema
/// names it (`static`, an older `includeStatic`), if any.
pub fn static_argument(listing: &Listing) -> Option<&'static str> {
    let [list, _] = reads_through(Kind::Playwright);
    let properties = &listing.action(list)?.schema["properties"];
    ["static", "includeStatic"]
        .into_iter()
        .find(|name| properties.get(name).is_some())
}

/// The requests read at most, the latest.
const REQUESTS: usize = 20;
/// What the bodies take of the result's limit together; what is left goes to the lines.
const BODIES: usize = crate::mcp::RESULT_LIMIT - 4_000;

/// What the agent is told of a list it cannot read: never that there is none.
const UNREAD: &str = "the page's requests could not be read: the browser's server answered in a \
    form Flottille does not read";

/// The page's requests, read through `call` (the daemon's own call of the server's action with
/// those arguments), `statics` the list's argument that leaves the static resources out: the text
/// the agent is given, or why they could not be read.
pub async fn read<F, Fut>(
    kind: Kind,
    arguments: &Map<String, Value>,
    place: &Place,
    statics: Option<&str>,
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
            let mut listed = json!({});
            if let Some(statics) = statics {
                listed[statics] = json!(false);
            }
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
    }
    .ok_or_else(|| UNREAD.to_owned())?;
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
                // Playwright counts from 1: an index that is not one is never asked for.
                Kind::Playwright => 'asked: {
                    let Some(index) = request.id.parse::<u64>().ok().filter(|index| *index > 0)
                    else {
                        break 'asked;
                    };
                    let headers =
                        call(detail, json!({"index": index, "part": "response-headers"})).await;
                    request.kind = answered(headers)
                        .ok()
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
            // A server that answered more than the body (a request's whole detail) gives nothing.
            match detail_shaped(&body) {
                true => lines.push(
                    "[body left out: the server answered more than the body, its headers among \
                     them]"
                        .to_owned(),
                ),
                false => lines.push(crate::mcp::masked_cut(&keys_masked(&body), place, each)),
            }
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

/// Whether `body` reads as a request's whole detail rather than a body: a section of headers, or
/// a header line that carries a credential.
fn detail_shaped(body: &str) -> bool {
    let lines = body.lines().any(|line| {
        let lower = line.trim().to_ascii_lowercase();
        let title = lower.trim_end_matches(':').trim_end();
        if matches!(
            title,
            "general" | "request headers" | "response headers" | "headers"
        ) {
            return true;
        }
        let Some((name, _)) = lower.split_once(':') else {
            return false;
        };
        CREDENTIAL_HEADERS.contains(&name.trim())
    });
    lines
        || serde_json::from_str::<Value>(body).is_ok_and(|value| {
            holds_any_key(&value, &["requestHeaders", "responseHeaders", "headers"])
        })
}

/// The headers whose line in a body says it is a request's detail.
const CREDENTIAL_HEADERS: [&str; 8] = [
    "cookie",
    "set-cookie",
    "authorization",
    "proxy-authorization",
    "x-api-key",
    "x-auth-token",
    "x-csrf-token",
    "x-xsrf-token",
];

/// Whether `value` holds one of `keys` as a key, at any depth.
fn holds_any_key(value: &Value, keys: &[&str]) -> bool {
    match value {
        Value::Object(map) => map
            .iter()
            .any(|(key, value)| keys.contains(&key.as_str()) || holds_any_key(value, keys)),
        Value::Array(items) => items.iter().any(|item| holds_any_key(item, keys)),
        _ => false,
    }
}

/// `body`, when it is JSON, with the whole value of every key that says a secret (as a query's
/// names do, `secret_name`) masked: `{"session": …}`, `{"sessionId": …}`, `{"csrfTokens": […]}`.
/// Masking then knows the usual tokens; it does not know a site's own.
fn keys_masked(body: &str) -> String {
    fn walk(value: &mut Value) {
        match value {
            Value::Object(map) => {
                for (key, value) in map.iter_mut() {
                    // Under a secret's name, the whole value: `{"session": {"id": …}}`,
                    // `{"tokens": […]}`, `{"auth": {"access": …, "refresh": …}}`.
                    match secret_name(key) && !value.is_null() {
                        true => *value = json!("[masked]"),
                        false => walk(value),
                    }
                }
            }
            Value::Array(items) => items.iter_mut().for_each(walk),
            _ => {}
        }
    }
    match serde_json::from_str::<Value>(body) {
        Ok(mut value) if value.is_object() || value.is_array() => {
            walk(&mut value);
            value.to_string()
        }
        _ => body.to_owned(),
    }
}

/// The text of a result: Playwright's `### Result` section alone, ended by any section after it
/// (a later version's too): a body cut short gives less, never what follows.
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
    text[start..]
        .lines()
        .take_while(|line| !line.starts_with("### "))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Playwright's list: `<index>. [<METHOD>] <url> => [<status>] <text>`, `=> [FAILED] <why>`, or
/// no answer yet; `None` when a line is none of them (and not its note on the static requests).
fn playwright_list(result: &Value) -> Option<Vec<Request>> {
    let text = result_text(result);
    let said = text
        .lines()
        .filter(|line| !line.trim().is_empty() && !line.starts_with("Note: "))
        .count();
    let listed: Vec<Request> = text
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
        .collect();
    (listed.len() == said).then_some(listed)
}

/// agent-browser's JSON, as its MCP server gives it: `structuredContent.response.data`.
fn data_of(result: &Value) -> Value {
    result["structuredContent"]["response"]["data"].clone()
}

/// agent-browser's list; `None` when it holds no list, or a request it does not read.
fn agent_browser_list(result: &Value) -> Option<Vec<Request>> {
    let all = data_of(result)["requests"].as_array()?.clone();
    let listed: Vec<Request> = all
        .iter()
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
        .collect();
    (listed.len() == all.len()).then_some(listed)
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
const SECRET_WORDS: [&str; 13] = [
    "token",
    "secret",
    "pass",
    "key",
    "authorization",
    "credential",
    "session",
    "signature",
    "code",
    "jwt",
    "csrf",
    "xsrf",
    "cookie",
];

/// Short names of secrets, compared whole: inside a longer name they say nothing (`signIn`,
/// `inside`, `authors`).
const SECRET_NAMES: [&str; 5] = ["sig", "sid", "otp", "auth", "oauth"];

/// A segment of a path, or a label of a host, that says it signs in, hands out a token or says
/// who is signed in: compared whole, so that `/api/authors` and `/tokenizer` are not.
const SIGN_IN_WORDS: [&str; 33] = [
    "login",
    "logon",
    "signin",
    "signup",
    "register",
    "auth",
    "oauth",
    "oauth2",
    "authorize",
    "authenticate",
    "token",
    "tokens",
    "refresh",
    "session",
    "sessions",
    "password",
    "passwd",
    "credentials",
    "sso",
    "saml",
    "verify",
    "2fa",
    "mfa",
    "otp",
    "callback",
    "magiclink",
    "me",
    "whoami",
    "userinfo",
    "accounts",
    "invite",
    "reset",
    "jwt",
];

/// How a segment that holds more than one of them ends when it still names one (`refresh_token`,
/// `api-login`, `user_session`).
const SIGN_IN_ENDS: [&str; 6] = ["token", "tokens", "login", "signin", "session", "auth"];

/// A segment after which the next is an opaque token (`/invite/<token>`, `/reset/<token>`).
/// Every segment after it is masked (Laravel's `/email/verify/{id}/{hash}`); a segment holding one
/// of them counts (`reset-password`, `verify-email`, `invitations`, `accept-invite`).
const TOKEN_BEFORE: [&str; 8] = [
    "invit",
    "reset",
    "verify",
    "confirm",
    "activate",
    "magiclink",
    "token",
    "unlock",
];

fn compared(text: &str) -> String {
    text.chars()
        .filter(|c| !matches!(c, '_' | '-'))
        .flat_map(char::to_lowercase)
        .collect()
}

/// Whether `url` is a sign-in or token endpoint, by its host's labels and its path's segments,
/// each compared whole.
fn signs_in(url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(url) else {
        return true;
    };
    let host = parsed.host_str().unwrap_or_default();
    let labels = host.split('.').map(compared);
    // A segment's extension says nothing of what it is (`sign_in.json`, `login.php`).
    let segments = parsed
        .path()
        .split('/')
        .map(|segment| compared(segment.split('.').next().unwrap_or_default()));
    labels.chain(segments).any(|word| {
        SIGN_IN_WORDS.contains(&word.as_str())
            || (word.len() > 4 && SIGN_IN_ENDS.iter().any(|end| word.ends_with(end)))
    })
}

/// `url` with the token of a path that hands one out, and each query value (and each of its
/// fragment's, an OAuth answer's) whose name says it is a secret, masked.
fn url_masked(url: &str) -> String {
    let (rest, fragment) = match url.split_once('#') {
        Some((rest, fragment)) => (rest, Some(fragment)),
        None => (url, None),
    };
    let (path, query) = match rest.split_once('?') {
        Some((path, query)) => (path, Some(query)),
        None => (rest, None),
    };
    let mut said = path_masked(path);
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

/// `address` (up to its query) with every segment after one of `TOKEN_BEFORE` masked.
fn path_masked(address: &str) -> String {
    let (origin, path) = match address.find("://") {
        Some(at) => {
            let end = address[at + 3..]
                .find('/')
                .map_or(address.len(), |end| at + 3 + end);
            address.split_at(end)
        }
        None => ("", address),
    };
    let mut after_token = false;
    let segments: Vec<String> = path
        .split('/')
        .map(|segment| {
            let masked = after_token && !segment.is_empty();
            let word = compared(segment);
            after_token |= TOKEN_BEFORE.iter().any(|before| word.contains(before));
            match masked {
                true => "[masked]".to_owned(),
                false => segment.to_owned(),
            }
        })
        .collect();
    format!("{origin}{}", segments.join("/"))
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
    SECRET_NAMES.contains(&name.as_str()) || SECRET_WORDS.iter().any(|word| name.contains(word))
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
    fn an_opaque_token_after_invite_or_reset_is_masked() {
        assert_eq!(
            url_masked("https://a.example.com/invite/q8Zr2Kx9?team=3"),
            "https://a.example.com/invite/[masked]?team=3"
        );
        assert_eq!(
            url_masked("https://a.example.com/api/reset/f00d-cafe/confirm"),
            "https://a.example.com/api/reset/[masked]/[masked]"
        );
        assert_eq!(
            url_masked("https://a.example.com/api/items/7"),
            "https://a.example.com/api/items/7"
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
            "https://app.example.com/api/refresh",
            "https://app.example.com/api/register",
            "https://app.example.com/api/me",
            "https://app.example.com/whoami",
            "https://app.example.com/verify",
            "https://app.example.com/2fa",
            "https://app.example.com/auth/callback",
            "https://app.example.com/magic-link",
            "https://app.example.com/api/refresh_token",
        ] {
            assert!(signs_in(url), "{url}");
        }
        for url in [
            "https://app.example.com/api/items?token=1",
            "https://app.example.com/api/authors",
            "https://app.example.com/tokenizer",
            "https://app.example.com/api/memes",
        ] {
            assert!(!signs_in(url), "{url}");
        }
    }

    #[test]
    fn a_body_s_values_named_as_secrets_are_masked() {
        let masked = keys_masked(
            r#"{"data":{"signIn":{"session":"7f3a9","user":{"name":"Ada"}}},"sessionId":"s-1","sid":4,"csrf":"c-2","key":"k-3","items":[{"name":"lamp"}]}"#,
        );
        for secret in ["7f3a9", "s-1", "c-2", "k-3", "\"sid\":4"] {
            assert!(!masked.contains(secret), "{secret}: {masked}");
        }
        assert!(masked.contains("Ada"), "{masked}");
        assert!(masked.contains("lamp"), "{masked}");
        assert_eq!(keys_masked("not json"), "not json");
    }

    #[test]
    fn a_body_shaped_as_a_whole_detail_is_known() {
        assert!(detail_shaped(
            "#1 [GET] https://a.example.com/x\n\n  General\n    status:    [200] OK\n\n  \
             Request headers\n    cookie: sid=1"
        ));
        assert!(detail_shaped("set-cookie: sid=2"));
        assert!(!detail_shaped("{\"items\":[]}"));
    }

    #[test]
    fn a_secret_key_masks_its_whole_value() {
        let masked = keys_masked(
            r#"{"session":{"id":"SESSION-OBJ"},"csrfTokens":["CSRF-T1"],"tokens":["TOKEN-1"],"auth":{"access":"AUTH-A","refresh":"AUTH-R"},"cookies":{"sid":"COOKIE-V"},"signIn":{"user":{"name":"Ada"}},"title":"Invented"}"#,
        );
        for secret in [
            "SESSION-OBJ",
            "CSRF-T1",
            "TOKEN-1",
            "AUTH-A",
            "AUTH-R",
            "COOKIE-V",
        ] {
            assert!(!masked.contains(secret), "{secret}: {masked}");
        }
        assert!(masked.contains("Ada"), "{masked}");
        assert!(masked.contains("Invented"), "{masked}");
    }

    #[test]
    fn a_detail_in_other_words_is_known_too() {
        for detail in [
            "Request headers:\n  accept: */*",
            "  Response Headers :",
            "Cookie : sid=1",
            "x-api-key: k-1",
            "X-Auth-Token: t-1",
            r#"{"url":"https://a.example.com/","requestHeaders":{"accept":"*/*"}}"#,
            r#"{"data":{"responseHeaders":{}}}"#,
            r#"[{"headers":{"cookie":"sid=1"}}]"#,
        ] {
            assert!(detail_shaped(detail), "{detail}");
        }
        assert!(!detail_shaped(r#"{"items":[{"header":"Title"}]}"#));
        assert!(!detail_shaped("Our cookie policy: none"));
    }

    #[test]
    fn a_sign_in_segment_with_an_extension_is_known() {
        for url in [
            "https://app.example.com/users/sign_in.json",
            "https://app.example.com/api/login.php",
            "https://app.example.com/auth.json",
        ] {
            assert!(signs_in(url), "{url}");
        }
        assert!(!signs_in("https://app.example.com/api/items.json"));
    }

    #[test]
    fn every_segment_after_a_token_s_word_is_masked() {
        for (url, said) in [
            (
                "https://a.example.com/reset-password/T0K3N",
                "https://a.example.com/reset-password/[masked]",
            ),
            (
                "https://a.example.com/password-reset/T0K3N",
                "https://a.example.com/password-reset/[masked]",
            ),
            (
                "https://a.example.com/verify-email/T0K3N",
                "https://a.example.com/verify-email/[masked]",
            ),
            (
                "https://a.example.com/invitations/T0K3N",
                "https://a.example.com/invitations/[masked]",
            ),
            (
                "https://a.example.com/accept-invite/T0K3N",
                "https://a.example.com/accept-invite/[masked]",
            ),
            (
                "https://a.example.com/email/verify/42/H4SH",
                "https://a.example.com/email/verify/[masked]/[masked]",
            ),
        ] {
            assert_eq!(url_masked(url), said);
        }
    }

    #[test]
    fn a_request_whose_index_does_not_parse_is_never_asked_for() {
        let asked = std::sync::Mutex::new(Vec::new());
        let list = json!({"content": [{"type": "text",
            "text": "### Result\n0. [GET] https://a.example.com/api/x => [200] OK"}]});
        let read = block_on(read(
            Kind::Playwright,
            &Map::new(),
            &place(),
            None,
            |action, arguments| {
                asked.lock().unwrap().push((action, arguments));
                let list = list.clone();
                async move { Some(list) }
            },
        ));
        assert!(read.is_ok(), "{read:?}");
        let asked = asked.lock().unwrap();
        assert!(
            asked
                .iter()
                .all(|(action, _)| *action != "browser_network_request"),
            "{asked:?}"
        );
    }

    /// A place with no file of secrets: an empty folder of its own.
    fn place() -> Place {
        let root = std::env::temp_dir().join(format!("flottille-responses-{}", std::process::id()));
        Place {
            project: "app".into(),
            workspace: None,
            root,
            repositories: Vec::new(),
            branch: String::new(),
            variables: Default::default(),
            home: None,
        }
    }

    fn block_on<T>(future: impl Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(future)
    }

    #[test]
    fn playwright_s_list_is_read_line_by_line() {
        let result = json!({"content": [{"type": "text", "text": "### Result\n\
            1. [GET] https://a.example.com/x => [200] OK\n\
            2. [POST] https://a.example.com/y => [FAILED] net::ERR_ABORTED\n\
            3. [GET] https://a.example.com/z\n\nNote: 2 static requests not shown\n\
            ### Page\n- Page URL: https://a.example.com/"}]});
        let listed = playwright_list(&result).unwrap();
        assert_eq!(listed.len(), 3, "{listed:?}");
        assert_eq!(listed[0].status.as_deref(), Some("200"));
        assert!(listed[0].answered);
        assert_eq!(listed[1].status.as_deref(), Some("FAILED"));
        assert!(!listed[1].answered);
        assert_eq!(listed[2].status, None);
    }

    #[test]
    fn a_list_in_another_form_is_not_read_as_none() {
        let other = json!({"content": [{"type": "text",
            "text": "### Result\n- GET https://a.example.com/x (200)"}]});
        assert_eq!(playwright_list(&other), None);
        let empty = json!({"content": [{"type": "text", "text": "### Result\n"}]});
        assert_eq!(playwright_list(&empty), Some(Vec::new()));
        let ab = json!({"structuredContent": {"response": {"data": {"entries": []}}}});
        assert_eq!(agent_browser_list(&ab), None);
    }

    #[test]
    fn the_result_ends_at_any_section() {
        let result = json!({"content": [{"type": "text",
            "text": "### Result\n{\"a\":1}\n### A later section\ncookie: sid=1"}]});
        assert_eq!(result_text(&result), "{\"a\":1}");
    }

    #[test]
    fn a_body_is_read_only_when_it_is_text() {
        assert!(textual("application/json"));
        assert!(textual("application/problem+json"));
        assert!(textual("text/html"));
        assert!(!textual("image/png"));
        assert!(!textual("application/octet-stream"));
    }

    fn listing(tools: Value) -> Listing {
        Listing::of(
            json!({"name": "Playwright", "version": "1"}),
            None,
            tools.as_array().unwrap(),
        )
    }

    #[test]
    fn a_playwright_without_part_does_not_serve_the_read() {
        let without = listing(json!([
            {"name": "browser_network_requests", "inputSchema": {"type": "object", "properties": {}}},
            {"name": "browser_network_request", "inputSchema": {"type": "object",
                "properties": {"index": {"type": "integer"}}}}
        ]));
        assert!(unserved(&without, Kind::Playwright).is_some_and(|why| why.contains("not served")));
        let with = listing(json!([
            {"name": "browser_network_requests", "inputSchema": {"type": "object",
                "properties": {"includeStatic": {"type": "boolean"}}}},
            {"name": "browser_network_request", "inputSchema": {"type": "object",
                "properties": {"index": {"type": "integer"}, "part": {"enum":
                    ["request-headers", "request-body", "response-headers", "response-body"]}}}}
        ]));
        assert_eq!(unserved(&with, Kind::Playwright), None);
        assert_eq!(static_argument(&with), Some("includeStatic"));
        assert_eq!(static_argument(&without), None);
    }
}

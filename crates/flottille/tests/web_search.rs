//! The web search across providers and pages read as a browser reads them (#1807, `docs/tools.md`,
//! "The web"): with the web search's key set (`web:brave`, a feature key, `docs/vault.md`), Brave
//! Search is asked first and DuckDuckGo after it; a provider that refuses is skipped for the next,
//! and the answer says which gave the results. Brave and DuckDuckGo are one local server bound for
//! the test, opened to the daemon (`FLOTTILLE_TEST_WEB_OPEN`) and named as both providers
//! (`FLOTTILLE_TEST_WEB_BRAVE`, `FLOTTILLE_TEST_WEB_SEARCH`); the keyring is the in-memory one, the
//! agent a fake ACP agent, in temporary XDG folders.

use crate::common;

use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use common::User;
use common::mcp::{Answer, Mcp, server_of};
use serde_json::{Value, json};

const KEY: &str = "brave-key-never-shown-0001";

/// A request the test's web was sent: its path and its headers, names lowercased.
#[derive(Clone, Debug)]
struct Asked {
    path: String,
    headers: Vec<(String, String)>,
}

impl Asked {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }
}

/// What the test's Brave answers: results, a refusal of the search, or a challenge.
#[derive(Clone, Copy, PartialEq)]
enum Braving {
    Answers,
    RateLimited,
    Challenges,
}

/// The test's web: Brave's API on `/brave`, DuckDuckGo's page on `/html/`, and pages.
struct Web {
    addr: SocketAddr,
    asked: Arc<Mutex<Vec<Asked>>>,
}

impl Web {
    fn start(braving: Braving) -> Web {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let kept = asked.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                if reader.read_line(&mut line).is_err() {
                    continue;
                }
                let path = line.split_whitespace().nth(1).unwrap_or("/").to_owned();
                let mut headers = Vec::new();
                loop {
                    let mut header = String::new();
                    if reader.read_line(&mut header).unwrap_or(0) == 0 || header == "\r\n" {
                        break;
                    }
                    if let Some((name, value)) = header.trim_end().split_once(':') {
                        headers.push((name.to_ascii_lowercase(), value.trim().to_owned()));
                    }
                }
                let request = Asked {
                    path: path.clone(),
                    headers,
                };
                kept.lock().unwrap().push(request.clone());
                let _ = stream.write_all(&answer(addr, &request, braving));
            }
        });
        Web { addr, asked }
    }

    fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.addr)
    }

    fn asked(&self) -> Vec<Asked> {
        self.asked.lock().unwrap().clone()
    }
}

const CHALLENGE: &str = "<html><body><div class=\"anomaly-modal\">Unfortunately, bots use \
    DuckDuckGo too.</div></body></html>";

fn answer(addr: SocketAddr, asked: &Asked, braving: Braving) -> Vec<u8> {
    let path = asked.path.as_str();
    // Brave's API moved to another origin, on the port `to` names.
    if path.starts_with("/brave-moved") {
        let port = path
            .split(['?', '&'])
            .find_map(|pair| pair.strip_prefix("to="))
            .unwrap();
        return format!(
            "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:{port}/brave\r\n\
             Content-Length: 0\r\nConnection: close\r\n\r\n"
        )
        .into_bytes();
    }
    let (status, kind, body) = match path.split('?').next().unwrap() {
        "/brave" => match braving {
            // A key it does not know is refused; the token is echoed back, as a careless API
            // might, to see it masked.
            _ if asked.header("x-subscription-token") != Some(KEY) => (
                "422 Unprocessable Entity",
                "application/json",
                json!({"type": "ErrorResponse", "error": {"status": 422,
                    "code": "SUBSCRIPTION_TOKEN_INVALID",
                    "detail": format!("unknown token {:?}",
                    asked.header("x-subscription-token"))}})
                .to_string(),
            ),
            // A query it does not take (too long): the same status, another code.
            _ if path.contains("q=rejected") => (
                "422 Unprocessable Entity",
                "application/json",
                json!({"type": "ErrorResponse", "error": {"status": 422,
                    "code": "VALIDATION", "detail": "Unable to validate request parameter(s)"}})
                .to_string(),
            ),
            Braving::Answers => (
                "200 OK",
                "application/json",
                json!({"web": {"results": [{"title": "Join <strong>explained</strong>",
                    "url": format!("http://{addr}/join.html"),
                    "description": format!("Waits for every branch (key {KEY}).")}]}})
                .to_string(),
            ),
            Braving::RateLimited => (
                "429 Too Many Requests",
                "application/json",
                json!({"error": {"detail": "rate limit"}}).to_string(),
            ),
            Braving::Challenges => ("403 Forbidden", "text/html", CHALLENGE.into()),
        },
        "/html/" if path.contains("q=blocked") => ("202 Accepted", "text/html", CHALLENGE.into()),
        "/html/" => (
            "200 OK",
            "text/html",
            format!(
                "<div class=\"result results_links web-result\"><h2 class=\"result__title\">\
                 <a rel=\"nofollow\" class=\"result__a\" \
                 href=\"//duckduckgo.com/l/?uddg=http%3A%2F%2F{}%2Fjoin.html&amp;rut=x\">Join \
                 on DuckDuckGo</a></h2><a class=\"result__snippet\" \
                 href=\"//duckduckgo.com/l/?uddg=x\">Waits for <b>every</b> branch.</a></div>",
                addr.to_string().replace(':', "%3A")
            ),
        ),
        "/join.html" => (
            "200 OK",
            "text/plain",
            "The join macro waits for every branch.\n".into(),
        ),
        _ => ("404 Not Found", "text/plain", String::new()),
    };
    format!(
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .into_bytes()
}

fn user_of(web: &Web) -> User {
    User::with_fake_agent()
        .with_env("FLOTTILLE_TEST_WEB_OPEN", &web.addr.to_string())
        .with_env("FLOTTILLE_TEST_WEB_SEARCH", &web.url("/html/"))
        .with_env("FLOTTILLE_TEST_WEB_BRAVE", &web.url("/brave"))
}

#[test]
fn a_query_brave_rejects_falls_back_to_duckduckgo_and_leaves_the_key_set() {
    let web = Web::start(Braving::Answers);
    let user = user_of(&web);
    brave_key(&user);
    let mcp = session(&user);

    let text = done(search(&mcp, "rejected"));

    assert!(
        text.contains(
            "Brave Search refused the search (it answered 422 Unprocessable Entity): \
             DuckDuckGo answered instead."
        ),
        "{text}"
    );
    assert!(text.contains("1 results of DuckDuckGo"), "{text}");
    assert_eq!(paths(&web), ["/brave", "/html/"]);
    // Brave took the key: only the query was refused.
    assert_eq!(key_state(&user)["state"], "set");
}

#[test]
fn brave_redirecting_to_another_host_falls_back_to_duckduckgo() {
    let web = Web::start(Braving::Answers);
    let elsewhere = Web::start(Braving::Answers);
    let user = User::with_fake_agent()
        .with_env(
            "FLOTTILLE_TEST_WEB_OPEN",
            &format!("{},{}", web.addr, elsewhere.addr),
        )
        .with_env("FLOTTILLE_TEST_WEB_SEARCH", &web.url("/html/"))
        .with_env(
            "FLOTTILLE_TEST_WEB_BRAVE",
            &web.url(&format!("/brave-moved?to={}", elsewhere.addr.port())),
        );
    brave_key(&user);
    let mcp = session(&user);

    let text = done(search(&mcp, "tokio join"));

    assert!(
        text.contains(&format!(
            "and the Brave Search key goes only to http://{}: web did not follow it: \
             DuckDuckGo answered instead.",
            web.addr
        )),
        "{text}"
    );
    assert!(!text.contains("vault entry"), "{text}");
    assert!(text.contains("1 results of DuckDuckGo"), "{text}");
    assert!(
        elsewhere.asked().is_empty(),
        "the key never left its origin"
    );
    assert_eq!(key_state(&user)["state"], "set");
}

/// The web search's key, set as Settings, Features, Web sets it.
fn brave_key(user: &User) {
    user.call("key.set", json!({"feature": "web:brave", "secret": KEY}))
        .unwrap();
}

/// A root agent's session in project `app`: its MCP server.
fn session(user: &User) -> Mcp {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "README.md"]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    let opened = user.received_requests("session/new").len();
    user.call("agent.run", json!({"project": "app", "message": "search"}))
        .unwrap();
    let (url, authorization) = server_of(user, opened);
    Mcp::initialize(&url, &authorization)
}

fn search(mcp: &Mcp, query: &str) -> Answer {
    mcp.call("web", json!({"action": "search", "query": query}))
}

fn done(answer: Answer) -> String {
    assert!(!answer.error, "an error: {}", answer.text);
    answer.text
}

fn paths(web: &Web) -> Vec<String> {
    web.asked()
        .into_iter()
        .map(|asked| asked.path.split('?').next().unwrap().to_owned())
        .collect()
}

fn key_state(user: &User) -> Value {
    user.call("key.list", json!({})).unwrap()["keys"]
        .as_array()
        .unwrap()
        .iter()
        .find(|key| key["feature"] == "web:brave")
        .cloned()
        .unwrap()
}

#[test]
fn with_a_brave_key_a_search_is_answered_by_brave() {
    let web = Web::start(Braving::Answers);
    let user = user_of(&web);
    brave_key(&user);
    let mcp = session(&user);

    let text = done(search(&mcp, "tokio join"));

    assert!(
        text.contains("1 results of Brave Search for \"tokio join\""),
        "{text}"
    );
    assert!(
        text.contains(&format!(
            "1. Join explained\n   {}\n   Waits for every branch",
            web.url("/join.html")
        )),
        "{text}"
    );
    assert_eq!(paths(&web), ["/brave"], "DuckDuckGo is not asked");
    let sent = &web.asked()[0];
    assert!(sent.path.contains("q=tokio+join"), "{}", sent.path);
    assert_eq!(sent.header("x-subscription-token"), Some(KEY));
    assert_eq!(sent.header("accept"), Some("application/json"));
    // A result's URL passes as a search result's does.
    done(mcp.call(
        "web",
        json!({"action": "read", "url": web.url("/join.html")}),
    ));
    assert_eq!(key_state(&user)["state"], "set");
}

#[test]
fn brave_refusing_the_search_falls_back_to_duckduckgo_and_says_so() {
    let web = Web::start(Braving::RateLimited);
    let user = user_of(&web);
    brave_key(&user);
    let mcp = session(&user);

    let text = done(search(&mcp, "tokio join"));

    assert!(
        text.contains(
            "Brave Search refused the search (it answered 429 Too Many Requests, its rate limit \
             is reached): DuckDuckGo answered instead."
        ),
        "{text}"
    );
    assert!(text.contains("1 results of DuckDuckGo"), "{text}");
    assert!(text.contains("1. Join on DuckDuckGo"), "{text}");
    assert_eq!(paths(&web), ["/brave", "/html/"]);
    // A rate limit says nothing of the key.
    assert_eq!(key_state(&user)["state"], "set");
}

#[test]
fn a_key_brave_refuses_is_marked_refused_and_duckduckgo_answers() {
    let web = Web::start(Braving::Answers);
    let user = user_of(&web);
    user.call(
        "key.set",
        json!({"feature": "web:brave", "secret": "another-key-brave-refuses"}),
    )
    .unwrap();
    let mcp = session(&user);

    let text = done(search(&mcp, "tokio join"));

    assert!(text.contains("Brave Search refused its key"), "{text}");
    assert!(text.contains("1 results of DuckDuckGo"), "{text}");
    assert_eq!(key_state(&user)["state"], "refused");
    // Set again, the key is not refused any more, and Brave answers.
    brave_key(&user);
    assert_eq!(key_state(&user)["state"], "set");
    let text = done(search(&mcp, "tokio join"));
    assert!(text.contains("results of Brave Search"), "{text}");
}

#[test]
fn without_a_key_duckduckgo_alone_as_today() {
    let web = Web::start(Braving::Answers);
    let user = user_of(&web);
    let mcp = session(&user);

    let text = done(search(&mcp, "tokio join"));

    assert!(
        text.contains("1 results of DuckDuckGo for \"tokio join\""),
        "{text}"
    );
    assert!(!text.contains("Brave"), "{text}");
    assert_eq!(paths(&web), ["/html/"], "Brave is never asked");
    assert_eq!(key_state(&user)["state"], "missing");
}

#[test]
fn a_challenge_page_from_every_provider_fails_saying_so() {
    let web = Web::start(Braving::Challenges);
    let user = user_of(&web);
    brave_key(&user);
    let mcp = session(&user);

    let answer = search(&mcp, "blocked");

    assert!(answer.error, "{}", answer.text);
    assert!(
        answer
            .text
            .contains("no search provider gave results: Brave Search refused"),
        "{}",
        answer.text
    );
    assert!(
        answer.text.contains("DuckDuckGo refused the search"),
        "{}",
        answer.text
    );
    assert_eq!(paths(&web), ["/brave", "/html/"]);
    // A refusal of the search says nothing of the key.
    assert_eq!(key_state(&user)["state"], "set");
}

#[test]
fn a_page_is_fetched_with_a_browser_s_user_agent_and_headers() {
    let web = Web::start(Braving::Answers);
    let user = user_of(&web);
    let mcp = session(&user);
    let url = web.url("/join.html");

    // Shown by a search result, it passes without the judge.
    mcp.call("web", json!({"action": "search", "query": "join"}));
    done(mcp.call("web", json!({"action": "read", "url": url})));

    let asked = web
        .asked()
        .into_iter()
        .find(|asked| asked.path == "/join.html")
        .unwrap();
    let agent = asked.header("user-agent").unwrap();
    assert!(
        agent.starts_with("Mozilla/5.0 (") && agent.contains(" Chrome/"),
        "{agent}"
    );
    assert!(!agent.contains("Flottille"), "{agent}");
    assert!(!agent.contains(env!("CARGO_PKG_VERSION")), "{agent}");
    assert!(asked.header("accept").unwrap().starts_with("text/html,"));
    assert_eq!(asked.header("accept-language"), Some("en-US,en;q=0.9"));
    assert_eq!(asked.header("accept-encoding"), Some("gzip, deflate, br"));
    for none in ["cookie", "authorization"] {
        assert!(asked.header(none).is_none(), "{none}");
    }
}

/// The files under `dir` whose bytes hold `needle`.
fn files_holding(dir: &Path, needle: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut folders = vec![dir.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for item in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = item.path();
            if path.is_dir() {
                folders.push(path);
            } else if std::fs::read(&path)
                .is_ok_and(|bytes| bytes.windows(needle.len()).any(|w| w == needle.as_bytes()))
            {
                found.push(path);
            }
        }
    }
    found
}

#[test]
fn the_key_never_appears_in_an_answer_a_log_or_an_event() {
    let web = Web::start(Braving::Answers);
    let user = user_of(&web);
    brave_key(&user);
    let events = user
        .watch(&["--after", "0"])
        .until(|event| event["name"] == "key.changed");
    assert!(!json!(events).to_string().contains(KEY), "{events:?}");
    let mcp = session(&user);

    // Brave echoes the key in a result, and in its refusal of another.
    let found = done(search(&mcp, "tokio join"));
    user.call(
        "key.set",
        json!({"feature": "web:brave", "secret": "another-key-brave-refuses"}),
    )
    .unwrap();
    let refused = done(search(&mcp, "tokio join"));

    let seen = [
        found,
        refused,
        user.call("key.list", json!({})).unwrap().to_string(),
        user.call("vault.list", json!({})).unwrap().to_string(),
        mcp.call("vault", json!({"action": "list"})).text,
    ];
    for text in &seen {
        for forbidden in [KEY, "another-key-brave-refuses"] {
            assert!(!text.contains(forbidden), "{forbidden} in {text}");
        }
    }
    for folder in ["state", "data", "config"] {
        for forbidden in [KEY, "another-key-brave-refuses"] {
            assert_eq!(
                files_holding(&user.path(folder), forbidden),
                Vec::<PathBuf>::new(),
                "{forbidden} is in {folder}"
            );
        }
    }
}

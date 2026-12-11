//! An outside service's incident, said when a call to it fails (`docs/tools.md`, "An outside
//! service's incident"): a call that reaches a service of the table below and fails as that
//! service failing (a time limit, a 5xx, a connection refused or reset) has the service's public
//! status page read, and what it says goes with the failed tool's result. An incident the page
//! lists is said to the user as well (`incident.opened`, a notification of kind `incident`), and
//! the page is read again every 5 minutes while one is open, until it says it is over
//! (`incident.resolved`).
//!
//! Nothing is checked while calls succeed. A read is kept 5 minutes: failures in a row make one
//! request. Every page is Statuspage's, so one reader serves them all; it sends the request alone,
//! no sign-in, no cookie, nothing of the user's. A page that does not answer is said as such,
//! never as an incident.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bytes::Bytes;
use http::{Request, header};
use http_body_util::{BodyExt, Empty};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use tokio::net::TcpStream;
use url::{Host, Url};

use crate::daemon::Daemon;

/// An outside service whose failures Flottille's tools meet, and its status page.
#[derive(Debug, PartialEq, Eq)]
pub struct Service {
    /// What the daemon names it by: the events, and a test's own page (`TEST_BASE`).
    pub key: &'static str,
    /// Whose service it is, as the agent and the user are told.
    pub name: &'static str,
    /// The status page, a Statuspage.
    pub page: &'static str,
}

/// The services, each with its page. Jira (and Confluence, which `acli` reaches too) and
/// Bitbucket are Atlassian's, each with a page of its own.
pub const SERVICES: &[Service] = &[
    Service {
        key: "jira",
        name: "Atlassian",
        page: "https://jira-software.status.atlassian.com",
    },
    Service {
        key: "bitbucket",
        name: "Atlassian",
        page: "https://bitbucket.status.atlassian.com",
    },
    Service {
        key: "github",
        name: "GitHub",
        page: "https://www.githubstatus.com",
    },
    Service {
        key: "anthropic",
        name: "Anthropic",
        page: "https://status.claude.com",
    },
    Service {
        key: "openai",
        name: "OpenAI",
        page: "https://status.openai.com",
    },
];

/// How long a read is kept, and how often the page of an open incident is read again.
const KEEP: Duration = Duration::from_secs(5 * 60);
/// How long a read of a page may take, from the connection to the last byte.
const WAIT: Duration = Duration::from_secs(10);
/// How much of a page's answer is read: a list of a few incidents and their updates.
const ANSWER_BYTES: usize = 512 * 1024;
/// Only a test reads its pages elsewhere, on a server of this machine: `<base>/<key>`.
const TEST_BASE: &str = "FLOTTILLE_TEST_STATUS_BASE";

fn keep() -> Duration {
    crate::test_time::tuned("FLOTTILLE_TEST_STATUS_KEEP_MS", KEEP)
}

fn service(key: &str) -> Option<&'static Service> {
    SERVICES.iter().find(|service| service.key == key)
}

/// The service a program of Flottille's tools reaches: the tracker and wiki CLI, Bitbucket's,
/// GitHub's.
pub fn of_program(program: &str) -> Option<&'static Service> {
    service(match program {
        "acli" => "jira",
        "bkt" => "bitbucket",
        "gh" => "github",
        _ => return None,
    })
}

/// The vendor of an agent provider's API.
pub fn of_provider(provider: &str) -> Option<&'static Service> {
    service(match provider {
        "claude" => "anthropic",
        "codex" => "openai",
        _ => return None,
    })
}

/// Whether what a failed call said is its service failing rather than answering: a 5xx, a
/// connection refused or reset, a time limit. A refusal, a missing item or a sign-in gone are the
/// service's answer, and read no page.
pub fn outside(said: &str) -> bool {
    const WORDS: [&str; 8] = [
        "connection refused",
        "connection reset",
        "timed out",
        "timeout",
        "service unavailable",
        "bad gateway",
        "gateway time-out",
        "internal server error",
    ];
    /// The words a status is said after: `HTTP 503`, `status 502`, `status code 500`, `(504)`,
    /// git's `returned error: 503`.
    const BEFORE: [&str; 5] = ["http", "status", "code", "error", "("];
    let said = said.to_lowercase();
    if WORDS.iter().any(|words| said.contains(words)) {
        return true;
    }
    let spaced = said.replace('(', " ( ").replace([')', ':', ','], " ");
    let words: Vec<&str> = spaced.split_whitespace().collect();
    words.windows(2).any(|pair| {
        let status = pair[1];
        BEFORE.contains(&pair[0])
            && status.len() == 3
            && status.starts_with('5')
            && status.bytes().all(|b| b.is_ascii_digit())
    })
}

/// The service a run of `git push` met failing, from what its run said: a push to GitHub that
/// ended in failure as GitHub failing.
pub fn push_failed(line: &str, said: &str) -> Option<&'static Service> {
    let words: Vec<&str> = line.split_whitespace().collect();
    let pushes = words.first() == Some(&"git") && words.contains(&"push");
    let failed = said.contains("exited with code") && !said.contains("exited with code 0");
    (pushes && failed && said.contains("github.com") && outside(said))
        .then(|| service("github"))
        .flatten()
}

tokio::task_local! {
    /// The services the call in progress met failing.
    static FAILED: Mutex<Vec<&'static Service>>;
}

/// Runs `call`, a tool's call, and gives with its result the services it met failing.
pub async fn watching<T>(call: impl Future<Output = T>) -> (T, Vec<&'static Service>) {
    FAILED
        .scope(Mutex::default(), async {
            let result = call.await;
            let failed = FAILED.with(|failed| failed.lock().unwrap().clone());
            (result, failed)
        })
        .await
}

/// `program` failed: cut at its time limit (`said` none), or saying `said`. Counted for the call in
/// progress when it is its service failing.
pub fn failed(program: &str, said: Option<&str>) {
    let Some(service) = of_program(program) else {
        return;
    };
    if said.is_some_and(|said| !outside(said)) {
        return;
    }
    let _ = FAILED.try_with(|failed| {
        let mut failed = failed.lock().unwrap();
        if !failed.contains(&service) {
            failed.push(service);
        }
    });
}

/// An incident a status page lists as unresolved.
#[derive(Clone, Debug, PartialEq)]
pub struct Incident {
    pub id: String,
    pub name: String,
    /// Statuspage's word: `investigating`, `identified`, `monitoring`.
    pub status: String,
    /// When it started, in ms.
    pub started: Option<u64>,
}

impl Incident {
    /// The incident's page, which the user's handler opens.
    fn link(&self, service: &Service) -> String {
        format!("{}/incidents/{}", service.page, self.id)
    }

    /// `Degraded performance in EU region · investigating since 09:57`.
    fn excerpt(&self) -> String {
        format!("{} · {}", self.name, self.since())
    }

    fn since(&self) -> String {
        match self.started {
            Some(at) => {
                let minute = flottille_core::notification_settings::local_time(at).minute;
                format!(
                    "{} since {:02}:{:02}",
                    self.status,
                    minute / 60,
                    minute % 60
                )
            }
            None => self.status.clone(),
        }
    }
}

/// What a status page says.
#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    /// The incidents it lists as unresolved.
    Open(Vec<Incident>),
    /// None declared.
    Clear,
    /// It did not answer, or not as a status page: nothing is known.
    Unanswered,
}

/// The last read of one page, and when: one read of it at a time.
type Slot = tokio::sync::Mutex<Option<(Instant, Status)>>;

/// What the daemon knows of the status pages.
#[derive(Default)]
pub struct Incidents {
    /// The last read of each page, and when: one read at a time of each.
    reads: Mutex<HashMap<&'static str, Arc<Slot>>>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// The incidents open, by service, as the last read that answered listed them: what
    /// `incident.opened` and `incident.resolved` move between.
    open: HashMap<&'static str, Vec<Incident>>,
    /// The services whose page is read again while an incident is open.
    following: HashSet<&'static str>,
}

impl Incidents {
    fn slot(&self, key: &'static str) -> Arc<Slot> {
        self.reads.lock().unwrap().entry(key).or_default().clone()
    }

    /// The incidents open now, by service: what a later wake reads (#1786).
    #[allow(dead_code)]
    pub fn open(&self) -> HashMap<&'static str, Vec<Incident>> {
        self.state.lock().unwrap().open.clone()
    }
}

/// What `service`'s status page says, read at most once in 5 minutes. A read that answered opens
/// and resolves incidents.
pub async fn status(daemon: &Arc<Daemon>, service: &'static Service) -> Status {
    let slot = daemon.incidents.slot(service.key);
    let mut kept = slot.lock().await;
    if let Some((at, status)) = &*kept
        && at.elapsed() < keep()
    {
        return status.clone();
    }
    let status = read(service).await;
    *kept = Some((Instant::now(), status.clone()));
    drop(kept);
    track(daemon, service, &status);
    status
}

/// What the failed tool's result carries of each service it met failing.
pub async fn said(daemon: &Arc<Daemon>, services: &[&'static Service]) -> Vec<String> {
    let mut said = Vec::new();
    for &service in services {
        said.push(line(service, &status(daemon, service).await));
    }
    said
}

/// The agent's line of what `service`'s page says.
fn line(service: &Service, status: &Status) -> String {
    let name = service.name;
    match status {
        Status::Open(incidents) => {
            let listed: Vec<String> = incidents
                .iter()
                .map(|incident| format!("{}, {}", incident.name, incident.since()))
                .collect();
            format!(
                "[flottille:status] {name} reports an incident: {}; not this machine nor its \
                 connection. Do not call this again until it is resolved; the user is told. Its \
                 page: {}",
                listed.join("; "),
                incidents[0].link(service)
            )
        }
        Status::Clear => format!(
            "[flottille:status] {name} declares no incident: the cause may be here, or there \
             without an announcement."
        ),
        Status::Unanswered => format!(
            "[flottille:status] {name}'s status page did not answer: whether it has an incident \
             is not known."
        ),
    }
}

/// An agent provider's API failed the turn: its vendor's page is read, so that the user is told
/// of an incident there.
pub fn provider_failed(daemon: &Arc<Daemon>, provider: &str) {
    let Some(service) = of_provider(provider) else {
        return;
    };
    let daemon = daemon.clone();
    if let Ok(runtime) = tokio::runtime::Handle::try_current() {
        runtime.spawn(async move {
            status(&daemon, service).await;
        });
    }
}

/// The incidents a read opened and resolved, said as events; a page with one open is followed.
fn track(daemon: &Arc<Daemon>, service: &'static Service, status: &Status) {
    let now: &[Incident] = match status {
        Status::Open(incidents) => incidents,
        Status::Clear => &[],
        Status::Unanswered => return,
    };
    let (opened, resolved, follow) = {
        let mut state = daemon.incidents.state.lock().unwrap();
        let was = state.open.remove(service.key).unwrap_or_default();
        let opened: Vec<Incident> = now
            .iter()
            .filter(|incident| !was.iter().any(|w| w.id == incident.id))
            .cloned()
            .collect();
        let resolved: Vec<Incident> = was
            .into_iter()
            .filter(|w| !now.iter().any(|incident| incident.id == w.id))
            .collect();
        let follow = !now.is_empty() && state.following.insert(service.key);
        if !now.is_empty() {
            state.open.insert(service.key, now.to_vec());
        }
        (opened, resolved, follow)
    };
    for incident in &opened {
        let _ = daemon.emit("incident.opened", data(service, incident));
    }
    for incident in &resolved {
        let _ = daemon.emit("incident.resolved", data(service, incident));
    }
    if follow {
        tokio::spawn(following(daemon.clone(), service));
    }
}

/// What `incident.opened` and `incident.resolved` say.
fn data(service: &Service, incident: &Incident) -> Value {
    json!({
        "service": service.key,
        "name": service.name,
        "incident": {
            "id": incident.id,
            "name": incident.name,
            "status": incident.status,
            "started_at": incident.started,
            "excerpt": incident.excerpt(),
            "link": incident.link(service),
        },
    })
}

/// Reads `service`'s page again every 5 minutes while an incident of it is open, and never
/// otherwise.
async fn following(daemon: Arc<Daemon>, service: &'static Service) {
    let mut stopping = daemon.stopping();
    loop {
        tokio::select! {
            _ = tokio::time::sleep(keep()) => {}
            _ = stopping.wait_for(|stopping| *stopping) => return,
        }
        status(&daemon, service).await;
        let mut state = daemon.incidents.state.lock().unwrap();
        if !state.open.contains_key(service.key) {
            state.following.remove(service.key);
            return;
        }
    }
}

/// The incidents the centre still shows open, from before the daemon started: their pages are
/// followed again, so that they are resolved when they end.
pub fn resume(daemon: &Arc<Daemon>) {
    let Ok(sources) = daemon.read(|store| store.unresolved_notifications("incident")) else {
        return;
    };
    let mut services = Vec::new();
    {
        let mut state = daemon.incidents.state.lock().unwrap();
        for source in &sources {
            let Some(link) = source.strip_prefix(SOURCE) else {
                continue;
            };
            let Some((service, id)) = SERVICES.iter().find_map(|service| {
                let id = link
                    .strip_prefix(service.page)?
                    .strip_prefix("/incidents/")?;
                Some((service, id))
            }) else {
                continue;
            };
            state.open.entry(service.key).or_default().push(Incident {
                id: id.to_owned(),
                name: String::new(),
                status: String::new(),
                started: None,
            });
            if state.following.insert(service.key) {
                services.push(service);
            }
        }
    }
    for service in services {
        tokio::spawn(following(daemon.clone(), service));
    }
}

/// The prefix of an incident's notification `source`, its link after it.
pub const SOURCE: &str = flottille_core::notification::INCIDENT;

/// The page's address of `service`'s unresolved incidents, or a test's own server in its place.
fn address(service: &Service) -> Result<Url, String> {
    let base = std::env::var(TEST_BASE)
        .ok()
        .filter(|_| cfg!(debug_assertions))
        .map(|base| format!("{}/{}", base.trim_end_matches('/'), service.key))
        .unwrap_or_else(|| service.page.to_owned());
    Url::parse(&format!("{base}/api/v2/incidents/unresolved.json")).map_err(|e| e.to_string())
}

/// Reads `service`'s unresolved incidents: anything but a page's JSON within the time is
/// `Unanswered`.
async fn read(service: &Service) -> Status {
    let Ok(url) = address(service) else {
        return Status::Unanswered;
    };
    match tokio::time::timeout(
        crate::test_time::tuned("FLOTTILLE_TEST_STATUS_WAIT_MS", WAIT),
        get(&url),
    )
    .await
    {
        Ok(Ok(text)) => parsed(&text),
        Ok(Err(why)) => {
            eprintln!(
                "flottille daemon: {}'s status page did not answer: {why}",
                service.key
            );
            Status::Unanswered
        }
        Err(_) => Status::Unanswered,
    }
}

/// Statuspage's `incidents/unresolved.json`.
fn parsed(text: &str) -> Status {
    let Ok(page) = serde_json::from_str::<Value>(text) else {
        return Status::Unanswered;
    };
    let Some(listed) = page["incidents"].as_array() else {
        return Status::Unanswered;
    };
    let incidents: Vec<Incident> = listed
        .iter()
        .filter_map(|incident| {
            let id = incident["id"].as_str()?;
            // An id goes into a link: Statuspage's are letters and digits.
            if id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric()) {
                return None;
            }
            let shown = |name: &str| {
                flottille_core::notification::first_line(incident[name].as_str().unwrap_or(""))
            };
            Some(Incident {
                id: id.to_owned(),
                name: shown("name"),
                status: shown("status"),
                started: incident["started_at"]
                    .as_str()
                    .or(incident["created_at"].as_str())
                    .and_then(crate::session_read::form),
            })
        })
        .collect();
    match incidents.is_empty() {
        true => Status::Clear,
        false => Status::Open(incidents),
    }
}

/// One GET of `url`, nothing sent but the request itself: the first `ANSWER_BYTES` of a 200's
/// answer.
async fn get(url: &Url) -> Result<String, String> {
    let host = url.host_str().unwrap_or_default().to_owned();
    let port = url.port_or_known_default().unwrap_or(443);
    let stream = TcpStream::connect((host.as_str(), port))
        .await
        .map_err(|e| e.to_string())?;
    let io: Box<dyn crate::web::Io> = if url.scheme() == "https" {
        let name = match url.host() {
            Some(Host::Domain(name)) => {
                tokio_rustls::rustls::pki_types::ServerName::try_from(name.to_owned())
                    .map_err(|e| e.to_string())?
            }
            _ => return Err(format!("no name for TLS for {host}")),
        };
        let config = crate::web::tls()?;
        Box::new(
            tokio_rustls::TlsConnector::from(config)
                .connect(name, stream)
                .await
                .map_err(|e| e.to_string())?,
        )
    } else {
        Box::new(stream)
    };
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(io))
        .await
        .map_err(|e| e.to_string())?;
    tokio::spawn(async move {
        let _ = tokio::time::timeout(WAIT, connection).await;
    });
    let host_header = match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.clone(),
    };
    let request = Request::get(&url[url::Position::BeforePath..url::Position::AfterQuery])
        .header(header::HOST, host_header)
        .header(header::USER_AGENT, "flottille")
        .header(header::ACCEPT, "application/json")
        .header(header::CONNECTION, "close")
        .body(Empty::<Bytes>::new())
        .map_err(|e| e.to_string())?;
    let response = sender
        .send_request(request)
        .await
        .map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(format!("it answered {}", response.status()));
    }
    let mut incoming = response.into_body();
    let mut bytes = Vec::new();
    while let Some(frame) = incoming.frame().await {
        let frame = frame.map_err(|e| e.to_string())?;
        if let Ok(data) = frame.into_data() {
            if bytes.len() + data.len() > ANSWER_BYTES {
                return Err("its answer is too long".into());
            }
            bytes.extend_from_slice(&data);
        }
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_tool_s_program_and_provider_has_its_vendor_s_page() {
        let page = |service: Option<&Service>| service.map(|s| s.page);
        assert_eq!(
            page(of_program("acli")),
            Some("https://jira-software.status.atlassian.com")
        );
        assert_eq!(
            page(of_program("bkt")),
            Some("https://bitbucket.status.atlassian.com")
        );
        assert_eq!(page(of_program("gh")), Some("https://www.githubstatus.com"));
        assert_eq!(
            page(of_provider("claude")),
            Some("https://status.claude.com")
        );
        assert_eq!(
            page(of_provider("codex")),
            Some("https://status.openai.com")
        );
        assert_eq!(of_program("git"), None);
    }

    #[test]
    fn a_service_failing_is_told_from_its_answer() {
        for said in [
            "✗ Error: request failed: 503 Service Unavailable",
            "HTTP 502: Bad Gateway (https://api.github.com/graphql)",
            "error connecting to api.github.com: connection refused",
            "read: connection reset by peer",
            "request failed with status code 500",
            "Something went wrong (504)",
        ] {
            assert!(outside(said), "{said}");
        }
        for said in [
            "✗ Error: the work item ABC-404 does not exist",
            "HTTP 404: Not Found",
            "HTTP 401: Bad credentials",
            "no pull requests found for branch \"login\"",
            "line 503 of the file",
        ] {
            assert!(!outside(said), "{said}");
        }
    }

    #[test]
    fn a_push_to_github_that_failed_as_github_failing_is_github_s() {
        let failed = "exited with code 128\nfatal: unable to access \
                      'https://github.com/acme/app.git/': The requested URL returned error: 503";
        assert_eq!(
            push_failed("git push origin HEAD", failed).map(|s| s.key),
            Some("github")
        );
        let failed = "exited with code 128\nremote: Internal Server Error\nfatal: unable to \
                      access 'https://github.com/acme/app.git/'";
        assert_eq!(
            push_failed("git push origin HEAD", failed).map(|s| s.key),
            Some("github")
        );
        assert_eq!(push_failed("git fetch origin", failed), None);
        let refused = "exited with code 1\n ! [rejected] main -> main (fetch first)\n\
                       error: failed to push some refs to 'github.com:acme/app.git'";
        assert_eq!(push_failed("git push origin main", refused), None);
    }

    #[test]
    fn a_page_is_read_as_statuspage_lists_its_unresolved_incidents() {
        let open = parsed(
            r#"{"page": {"id": "p"}, "incidents": [{"id": "abc1", "name": "API errors",
                "status": "identified", "started_at": "2026-12-11T09:57:00.000Z"},
                {"id": "../x", "name": "not a link", "status": "investigating"}]}"#,
        );
        let Status::Open(incidents) = open else {
            panic!("{open:?}");
        };
        assert_eq!(incidents.len(), 1);
        assert_eq!(incidents[0].name, "API errors");
        assert_eq!(incidents[0].status, "identified");
        assert!(incidents[0].started.is_some());
        assert_eq!(parsed(r#"{"page": {}, "incidents": []}"#), Status::Clear);
        assert_eq!(parsed("<html>maintenance</html>"), Status::Unanswered);
        assert_eq!(parsed(r#"{"page": {}}"#), Status::Unanswered);
    }
}

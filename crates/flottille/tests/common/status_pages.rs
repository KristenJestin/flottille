//! A server of this machine standing for the outside services' status pages (#1785): it serves
//! Statuspage's `incidents.json` for each service's page (`/<service>/api/v2/incidents.json`:
//! `jira`, `bitbucket`, `github`, `anthropic`, `openai`) with invented incidents, and counts the
//! reads of each. A page no test set lists no incident. The daemon is pointed at it by
//! `FLOTTILLE_TEST_STATUS_BASE`; no test reads a real page.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::User;

/// Where the daemon reads the status pages in a debug build: `<base>/<service>/api/v2/…`.
pub const BASE: &str = "FLOTTILLE_TEST_STATUS_BASE";
/// How long a read is kept, and how often an open incident's page is read again.
pub const KEEP: &str = "FLOTTILLE_TEST_STATUS_KEEP_MS";
/// The site of the tracker of `jira_project`.
pub const SITE: &str = "example.atlassian.net";

/// What a fake status page answers: its incidents, or nothing at all.
#[derive(Clone)]
pub enum Page {
    Incidents(Value),
    Silent,
}

/// A status server of this machine: what each page says now, and how many times each was read.
pub struct StatusPages {
    pub base: String,
    pages: Arc<Mutex<HashMap<String, Page>>>,
    reads: Arc<Mutex<HashMap<String, usize>>>,
}

impl StatusPages {
    /// The server, Jira's page saying `page`.
    pub fn start(page: Page) -> StatusPages {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let pages = Arc::new(Mutex::new(HashMap::from([("jira".to_owned(), page)])));
        let reads: Arc<Mutex<HashMap<String, usize>>> = Arc::default();
        let (serving, counting) = (pages.clone(), reads.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let mut chunk = [0u8; 4096];
                let read = stream.read(&mut chunk).unwrap_or(0);
                let asked = String::from_utf8_lossy(&chunk[..read]).into_owned();
                let path = asked.split_whitespace().nth(1).unwrap_or_default();
                let Some(key) = path
                    .strip_prefix('/')
                    .and_then(|path| path.strip_suffix("/api/v2/incidents.json"))
                else {
                    let _ = stream.write_all(
                        b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    );
                    continue;
                };
                *counting.lock().unwrap().entry(key.to_owned()).or_default() += 1;
                let page = serving.lock().unwrap().get(key).cloned();
                let said = match page.unwrap_or(Page::Incidents(json!([]))) {
                    Page::Incidents(incidents) => json!({
                        "page": {"id": "pg1", "name": "Invented page",
                            "url": "https://status.example.com", "updated_at": "2026-12-11T10:00:00Z"},
                        "incidents": incidents,
                    })
                    .to_string(),
                    // Closed without a word: a page that does not answer.
                    Page::Silent => continue,
                };
                let _ = stream.write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
                         Connection: close\r\n\r\n{said}",
                        said.len()
                    )
                    .as_bytes(),
                );
            }
        });
        StatusPages { base, pages, reads }
    }

    /// What Jira's page says from now on.
    pub fn set(&self, page: Page) {
        self.set_of("jira", page);
    }

    /// What `service`'s page says from now on.
    pub fn set_of(&self, service: &str, page: Page) {
        self.pages.lock().unwrap().insert(service.to_owned(), page);
    }

    /// How many times Jira's page was read.
    pub fn reads(&self) -> usize {
        self.reads_of("jira")
    }

    /// How many times `service`'s page was read.
    pub fn reads_of(&self, service: &str) -> usize {
        self.reads
            .lock()
            .unwrap()
            .get(service)
            .copied()
            .unwrap_or(0)
    }
}

/// An invented incident not over, on Jira, as Statuspage lists it.
pub fn incident(id: &str, name: &str) -> Value {
    incident_on(id, name, "Jira Software")
}

/// An invented incident not over, on the page's `component`.
pub fn incident_on(id: &str, name: &str, component: &str) -> Value {
    json!({"id": id, "name": name, "status": "investigating", "impact": "minor",
        "created_at": "2026-12-11T09:57:00.000Z", "started_at": "2026-12-11T09:57:00.000Z",
        "updated_at": "2026-12-11T09:58:00.000Z", "shortlink": "https://stspg.example/x",
        "components": [{"id": "c1", "name": component, "status": "degraded_performance"}],
        "incident_updates": []})
}

/// An invented incident that is over, as `incidents.json` still lists it.
pub fn resolved(id: &str, name: &str) -> Value {
    let mut incident = incident(id, name);
    incident["status"] = json!("resolved");
    incident
}

/// A project `app` of one repository, its tracker Jira; the tracker
/// knows ABC-1, and a read of ABC-9 fails as `acli` says when Atlassian's service fails.
pub fn jira_project(user: &User) -> PathBuf {
    let folder = user.path("work/app");
    user.git_init(&folder);
    std::fs::write(folder.join("README.md"), "app\n").unwrap();
    user.git(&folder, &["add", "."]);
    user.git(&folder, &["commit", "--quiet", "-m", "start"]);
    user.call("project.add", json!({"folder": folder, "name": "app"}))
        .unwrap();
    jira_tracker(user);
    folder
}

/// The project `app`'s tracker is Jira, through the fake `acli`: it knows ABC-1, and a read of
/// ABC-9 fails as `acli` says when Atlassian's service fails.
pub fn jira_tracker(user: &User) {
    user.call(
        "project.set_settings",
        json!({"name": "app",
            "tracker": {"kind": "jira", "site": SITE, "projects": ["ABC"]}}),
    )
    .unwrap();
    user.acli_script(json!({
        "items": {"ABC-1": {"key": "ABC-1", "self": format!("https://{SITE}/rest/api/3/issue/1"),
            "fields": {"summary": "The login fails", "status": {"name": "To Do"}}}},
        "fail": {
            "ABC-9": "✗ Error: request failed: 503 Service Unavailable",
            "ABC-404": "✗ Error: the work item ABC-404 does not exist",
        },
    }));
}

/// A user whose agents are the fake agent, whose tracker is the fake `acli`, and whose daemon
/// reads its status pages on `pages`.
pub fn user(pages: &StatusPages) -> User {
    User::with_fake_agent()
        .with_fake_acli()
        .with_fake_escalation()
        .with_env(BASE, &pages.base)
}

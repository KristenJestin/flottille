//! The fake as Playwright MCP 0.0.86 runs for Flottille (`--user-data-dir` among its arguments):
//! its browser is a child process of the server (`--chrome`, its command line holding
//! `--user-data-dir=<profile>` as Chrome's does), started at the first call that needs it and
//! ended with the server; the server binds a Unix socket for it under
//! `$XDG_RUNTIME_DIR/playwright/browser/`, else under `$TMPDIR/pw-<hash>/browser/`, as
//! Playwright does; it reads the secrets of `PLAYWRIGHT_MCP_SECRETS_FILE` at its start (a FIFO,
//! read as a file); and after an action it writes the page's snapshot to a `.yml` in its output
//! folder (`--output-dir`) and only links it.
//!
//! What the browser holds is in `browser.json` beside its socket, which the log line `browser`
//! names (`state_file`): the page (`url`, `title`), this visit's session cookie (`visit`), and
//! `closed`, which a test writes to close its window as the user does: Chrome ends, the server
//! stays, and its next call starts a new browser, on `about:blank` (logged `relaunched`).
//!
//! Its tools, as the script's `tools` list them, behave as Playwright's when the script gives them
//! no answer of their own (`answers`, which still apply, `error` among them):
//! - `browser_navigate` opens `url` (`pages` of the script: `{url: {"title", "lands_on"}}`, a page
//!   that redirects to `lands_on`; with `until_signed_in`, only while the profile keeps no sign-in,
//!   as an application sends a browser to its sign-on page);
//! - `browser_tabs` lists the tabs, the current one marked, and takes `new` (selected), `select`
//!   and `close` by `index` (#1801); an answer's `opens_tab` (`{"url", "title"}`) opens a tab the
//!   action does not select, as a link with `target=_blank` does;
//! - `browser_take_screenshot` answers a picture of its own per address, written to the output
//!   folder and linked;
//! - `browser_run_code_unsafe` plays the daemon's three scripts: reading the session cookies
//!   (`cookies()`) and adding them (`addCookies(…)`), each logged `state`, and reading the
//!   page's address (`page.url()`, logged `address`); the daemon's marks (`__flottilleTab`),
//!   with the current page's before an action (`current:`), an answer's `fails_next_look` or
//!   `fails_next_before` failing the next of them once; and the daemon's picture of a tab in the
//!   background (`pages()[<index>]`, logged `tab_shot`), a picture of its address; and the
//!   daemon's close of the tabs of a session that ended (`const closing = [<ids>]`, logged
//!   `tabs_closed`, `close_tabs_fail` failing it), answering how many tabs are left;
//! - `browser_evaluate` of Flottille's look at a form answers the fields of the page's own
//!   `fields` in `pages` (its address with or without its query), else of `login.fields` (a
//!   standard sign-in form without either; `login.eval_fail` fails it); `login.two_step` draws the
//!   username and its submit alone until that submit is clicked, then the password and its submit
//!   (#2028); `login.moves_on_look` moves the page there as it is looked at;
//! - `browser_type` fills the field of its `target` in the form file `login.form`, a secret's name
//!   typed as the secret's value, as Playwright does (`login.type_fail` fails it; `login.moves_to`
//!   moves the page there once the username is typed, `login.moves_after_secret` once the secret
//!   is);
//! - `browser_click` sends the form (`sent`), and the profile keeps the sign-in; the page goes to
//!   `login.after`, else to the `redirect_uri` of its query, as a sign-on sends the browser back;
//! - `login.address_fail` fails the daemon's read of the page's address;
//! - `browser_close` closes the browser;
//! - an action whose answer says `chooser: true` opens a file chooser, Playwright's modal state:
//!   any other tool is refused (`does not handle the modal state`) until `browser_file_upload`
//!   sets its files (each in the output or working folder, logged `upload` with its text) or,
//!   with no `paths`, cancels it.
//!
//! An answer may also say `visit` (this visit's session cookie, which a browser that closes
//! loses), `page` (`{"url", "title"}`, the page the action leads to) and `snapshot: true` (the
//! snapshot's file written and linked).
//!
//! The script plays a version that changed what Flottille relies on: `socket_dir` binds the
//! browser's socket in that folder, `extra_socket` binds a second one at that path,
//! `output_elsewhere` writes its snapshots and screenshots in that folder, and
//! `snapshot_link: "plain"` says a snapshot's file on a line of text rather than as a link of its
//! own line.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};

use crate::{now_ms, write_log};

/// The modal state of a file chooser open, as Playwright says it.
const CHOOSER: &str = "- [File chooser]: can be handled by browser_file_upload";

/// The pictures a screenshot answers, one per page: a page that changes changes its picture; each
/// a colour with a dot, a painted page (one of a single colour is a page not painted yet, #1799).
const PAGE_PICTURES: [&str; 4] = [
    "iVBORw0KGgoAAAANSUhEUgAAAAQAAAAECAIAAAAmkwkpAAAAGElEQVR4nGM4IScHRwxA/OvXLwQHRQaOAPHNEisJLFqDAAAAAElFTkSuQmCC",
    "iVBORw0KGgoAAAANSUhEUgAAAAQAAAAECAIAAAAmkwkpAAAAGElEQVR4nGOQW2ADRwxA/OvXLwQHRQaOANcpEZUxquU7AAAAAElFTkSuQmCC",
    "iVBORw0KGgoAAAANSUhEUgAAAAQAAAAECAIAAAAmkwkpAAAAGElEQVR4nGPQsDkBRwxA/OvXLwQHRQaOABo2FIMs7zF9AAAAAElFTkSuQmCC",
    "iVBORw0KGgoAAAANSUhEUgAAAAQAAAAECAIAAAAmkwkpAAAAGUlEQVR4nGO4s0UEjhiA+NevXwgOigwcAQDiXhuL5ZZoSQAAAABJRU5ErkJggg==",
];

/// A page that has not painted yet: white, 4×4.
const BLANK_PICTURE: &str = "iVBORw0KGgoAAAANSUhEUgAAAAQAAAAECAIAAAAmkwkpAAAAD0lEQVR4nGP4jwQYiOMAANuQL9FuRbCyAAAAAElFTkSuQmCC";

/// The server's browser, while one runs.
struct Running {
    chrome: std::process::Child,
    socket: PathBuf,
    state: PathBuf,
}

pub struct Playwright {
    profile: PathBuf,
    output: Option<PathBuf>,
    headless: bool,
    secrets: Vec<(String, String)>,
    running: Option<Running>,
    log: Option<String>,
    /// The script's `snapshot_link` is `plain`.
    plain_snapshot: bool,
    /// The browser it was given (`--executable-path`), run as its Chrome instead of the fake
    /// itself (#1763).
    executable: Option<PathBuf>,
}

fn option(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|arg| arg == name)
        .and_then(|at| args.get(at + 1))
        .cloned()
}

impl Playwright {
    /// The fake as Playwright, when Flottille started it so: its profile given.
    pub fn of(args: &[String], log: &Option<String>) -> Option<Self> {
        let profile = PathBuf::from(option(args, "--user-data-dir")?);
        Some(Self {
            profile,
            output: option(args, "--output-dir").map(PathBuf::from),
            // As Playwright MCP 0.0.86 decides it: `--headless`, else the configuration's
            // `launchOptions.headless`, else headless on Linux when no `DISPLAY` is set (a
            // Wayland session's `WAYLAND_DISPLAY` alone counts for nothing).
            headless: args.iter().any(|arg| arg == "--headless")
                || crate::loaded_config(args)["browser"]["launchOptions"]["headless"]
                    .as_bool()
                    .unwrap_or_else(|| std::env::var_os("DISPLAY").is_none()),
            secrets: secrets(),
            running: None,
            log: log.clone(),
            plain_snapshot: false,
            executable: option(args, "--executable-path").map(PathBuf::from),
        })
    }

    /// The names of its secrets, never their values.
    pub fn secret_names(&self) -> Vec<String> {
        self.secrets.iter().map(|(name, _)| name.clone()).collect()
    }

    /// What `tool` answers with `arguments`, `answer` the script's own for it: `None` to let the
    /// script answer alone.
    pub fn call(
        &mut self,
        tool: &str,
        arguments: &Value,
        answer: &Value,
        script: &Value,
    ) -> Option<Value> {
        if tool == "browser_close" {
            let was = self.running.is_some();
            self.closed();
            write_log(&self.log, json!({"event": "close", "was": was}));
            return Some(text(answer["text"].as_str().unwrap_or("Browser closed")));
        }
        self.plain_snapshot = script["snapshot_link"] == "plain";
        if let Some(elsewhere) = script["output_elsewhere"].as_str() {
            self.output = Some(PathBuf::from(elsewhere));
        }
        self.launched(script);
        let mut held = self.held();
        if let Some(visit) = answer["visit"].as_str() {
            held["visit"] = json!(visit);
        }
        // A page an action opens in a tab of its own, which Playwright MCP does not select
        // (a link with `target=_blank`, #1801).
        // The daemon's next marks fail once: its look after this action (`fails_next_look`), or
        // its read before the next action (`fails_next_before`, #1846).
        for (key, flag) in [
            ("fails_next_look", "fail_look"),
            ("fails_next_before", "fail_before"),
        ] {
            if answer[key] == true {
                held[flag] = json!(true);
            }
        }
        if answer["opens_tab"].is_object() {
            let mut tabs = tabs_of(&held);
            let tab = opened(&tabs, &answer["opens_tab"]);
            tabs.push(tab);
            held["tabs"] = json!(tabs);
        }
        // A tab that closes itself as the action runs (a sign-in's popup), the action's own tab
        // staying the current one.
        if let Some(index) = answer["closes_tab"].as_u64().map(|at| at as usize) {
            let mut tabs = tabs_of(&held);
            let current = held["current"].as_u64().unwrap_or(0) as usize;
            if index < tabs.len() && index != current {
                tabs.remove(index);
                held["current"] = json!(if index < current {
                    current - 1
                } else {
                    current
                });
                held["tabs"] = json!(tabs);
            }
        }
        // The page an action leads to, as the script says it.
        if answer["page"].is_object() {
            held["page"] = answer["page"].clone();
            // A page an action leads to that paints its content late (#1799).
            if let Some(late) = held["page"]["paints_after_ms"].as_u64() {
                held["page"]["painted_at"] = json!(now_ms() + late);
            }
        }
        if answer["error"].is_string() || answer["sleep_ms"].is_u64() || answer["big"].is_object() {
            self.keep(&held);
            return None;
        }
        // A file chooser open is Playwright's modal state: only browser_file_upload handles it.
        if held["chooser"] == true && tool != "browser_file_upload" {
            self.keep(&held);
            return Some(error(&format!(
                "Error: Tool \"{tool}\" does not handle the modal state.\n### Modal state\n{CHOOSER}"
            )));
        }
        let login = &script["login"];
        let result = match tool {
            "browser_file_upload" => Some(self.uploaded(&mut held, arguments)),
            "browser_navigate" => {
                let url = arguments["url"]
                    .as_str()
                    .unwrap_or("about:blank")
                    .to_owned();
                let page = &script["pages"][&url];
                let redirects =
                    page["until_signed_in"] != true || !self.profile.join("signed_in").exists();
                let landed = page["lands_on"]
                    .as_str()
                    .filter(|_| redirects)
                    .unwrap_or(&url)
                    .to_owned();
                let title = page["title"].as_str().unwrap_or("Page").to_owned();
                held["page"] = json!({"url": landed, "title": title});
                if page["no_frames"] == true {
                    held["page"]["no_frames"] = json!(true);
                }
                if let Some(late) = page["paints_after_ms"].as_u64() {
                    held["page"]["painted_at"] = json!(now_ms() + late);
                }
                // A page loaded afresh empties the form.
                if let Some(form) = login["form"].as_str()
                    && let Some(mut filled) = read_json(form)
                {
                    filled["typed"] = json!({});
                    let _ = std::fs::write(form, filled.to_string());
                }
                Some(self.acted(&held, &format!("await page.goto('{url}');"), answer))
            }
            "browser_tabs" if arguments["action"] == "list" => Some(tabs_listed(&held)),
            // Several tabs (#1801), as Playwright MCP keeps them: a new one is selected, a
            // closed one leaves the list.
            "browser_tabs" => match arguments["action"].as_str().unwrap_or_default() {
                "new" => {
                    let url = arguments["url"].as_str().unwrap_or("about:blank");
                    let title = script["pages"][url]["title"].as_str().unwrap_or("");
                    let mut tabs = tabs_of(&held);
                    let tab = opened(&tabs, &json!({"url": url, "title": title}));
                    tabs.push(tab);
                    held["current"] = json!(tabs.len() - 1);
                    held["page"] = tabs[tabs.len() - 1].clone();
                    held["tabs"] = json!(tabs);
                    Some(tabs_listed(&held))
                }
                "select" => {
                    let tabs = tabs_of(&held);
                    let index = arguments["index"].as_u64().unwrap_or(0) as usize;
                    match tabs.get(index) {
                        Some(tab) => {
                            held["page"] = tab.clone();
                            held["current"] = json!(index);
                            Some(tabs_listed(&held))
                        }
                        None => Some(error("Error: Tab not found")),
                    }
                }
                "close" => {
                    let mut tabs = tabs_of(&held);
                    let current = held["current"].as_u64().unwrap_or(0) as usize;
                    let index = arguments["index"]
                        .as_u64()
                        .map_or(current, |at| at as usize);
                    if index >= tabs.len() || tabs.len() == 1 {
                        Some(error("Error: Tab not found"))
                    } else {
                        tabs.remove(index);
                        let current = match index.cmp(&current) {
                            std::cmp::Ordering::Less => current - 1,
                            std::cmp::Ordering::Equal => tabs.len() - 1,
                            std::cmp::Ordering::Greater => current,
                        };
                        held["page"] = tabs[current].clone();
                        held["current"] = json!(current);
                        held["tabs"] = json!(tabs);
                        Some(tabs_listed(&held))
                    }
                }
                _ => None,
            },
            "browser_take_screenshot" => Some(self.shot(&held)),
            // The page's dialog answered by the agent (#1734, the live view's helper shows it).
            "browser_handle_dialog" => {
                held["dialog"] = Value::Null;
                Some(text("### Result\nHandled the dialog."))
            }
            "browser_run_code_unsafe" => {
                let code = arguments["code"].as_str().unwrap_or_default();
                if let Some(at) = code.find("const closing = ") {
                    // The daemon closing the tabs of a session that ended, by their marks
                    // (#1846): logged `tabs_closed` with the ids asked; `close_tabs_fail` fails it.
                    let ids: Vec<u64> = code[at + "const closing = ".len()..]
                        .split(';')
                        .next()
                        .and_then(|ids| serde_json::from_str(ids).ok())
                        .unwrap_or_default();
                    write_log(&self.log, json!({"event": "tabs_closed", "ids": ids}));
                    if script["close_tabs_fail"] == true {
                        Some(error(
                            "Error: Target page, context or browser has been closed",
                        ))
                    } else {
                        let tabs = tabs_of(&held);
                        let current = held["current"].as_u64().unwrap_or(0) as usize;
                        let current_id = tabs.get(current).map(|tab| tab["id"].clone());
                        let left: Vec<Value> = tabs
                            .into_iter()
                            .filter(|tab| !tab["id"].as_u64().is_some_and(|id| ids.contains(&id)))
                            .collect();
                        // As Playwright MCP: the current tab stays, else the last one is.
                        let current = left
                            .iter()
                            .position(|tab| Some(&tab["id"]) == current_id.as_ref())
                            .unwrap_or(left.len().saturating_sub(1));
                        if let Some(tab) = left.get(current) {
                            held["page"] = json!({"url": tab["url"], "title": tab["title"]});
                        }
                        held["current"] = json!(current);
                        let count = left.len();
                        held["tabs"] = json!(left);
                        Some(text(&format!(
                            "### Result\n{}",
                            json!(json!({"left": count}).to_string())
                        )))
                    }
                } else if code.contains("__flottilleTab")
                    && let flag = match code.contains("current:") {
                        true => "fail_before",
                        false => "fail_look",
                    }
                    && held[flag] == true
                {
                    held[flag] = json!(false);
                    Some(error("Error: Execution context was destroyed"))
                } else if code.contains("__flottilleTab") {
                    // The daemon's marks on the pages, in the list's order (#1801), and before
                    // an action the current page's (`current:`, #1846).
                    let tabs = tabs_of(&held);
                    let ids: Vec<Value> = tabs.iter().map(|tab| tab["id"].clone()).collect();
                    let current = held["current"].as_u64().unwrap_or(0) as usize;
                    let said = match code.contains("current:") {
                        true => json!({"ids": ids,
                            "current": tabs.get(current).map(|tab| tab["id"].clone())}),
                        false => json!(ids),
                    };
                    Some(text(&format!("### Result\n{}", json!(said.to_string()))))
                } else if let Some(at) = code.find("pages()[") {
                    // The daemon's picture of a tab in the background (#1801), never selecting
                    // it: the tab at that index of the context's pages.
                    let index: usize = code[at + "pages()[".len()..]
                        .split(']')
                        .next()
                        .and_then(|index| index.trim().parse().ok())
                        .unwrap_or(usize::MAX);
                    let tabs = tabs_of(&held);
                    write_log(&self.log, json!({"event": "tab_shot", "index": index}));
                    match tabs.get(index).filter(|_| script["tab_shot_fail"] != true) {
                        Some(tab) => {
                            let url = tab["url"].as_str().unwrap_or("about:blank");
                            let picture = PAGE_PICTURES
                                [url.bytes().map(usize::from).sum::<usize>() % PAGE_PICTURES.len()];
                            Some(text(&format!("### Result\n{}", json!(picture))))
                        }
                        None => Some(error("Error: no such page")),
                    }
                } else if let Some(at) = code.find("addCookies(") {
                    let rest = &code[at + "addCookies(".len()..];
                    let cookies: Value = rest
                        .rfind(')')
                        .and_then(|end| serde_json::from_str(&rest[..end]).ok())
                        .unwrap_or(Value::Null);
                    if let Some(visit) = cookies
                        .as_array()
                        .and_then(|all| all.iter().find(|c| c["name"] == "visit"))
                    {
                        held["visit"] = visit["value"].clone();
                    }
                    write_log(&self.log, json!({"event": "state", "action": "load"}));
                    Some(text("### Result\n\"loaded\""))
                } else if code.contains("MutationObserver") {
                    // The daemon's wait for the page to settle (#1799): until it painted, two
                    // seconds at most.
                    let painted = held["page"]["painted_at"].as_u64().unwrap_or(0);
                    let wait = painted.saturating_sub(now_ms()).min(2000);
                    // A page that yields no frame (minimized, covered): a wait on the next
                    // frame never ends, and the call lasts until it is given up (#1805).
                    let wait = match held["page"]["no_frames"] == true
                        && code.contains("requestAnimationFrame")
                    {
                        true => 30_000,
                        false => wait,
                    };
                    std::thread::sleep(Duration::from_millis(wait));
                    write_log(&self.log, json!({"event": "settle", "at": now_ms()}));
                    Some(text("### Result\n\"settled\""))
                } else if code.contains("page.url()") && login["address_fail"] == true {
                    Some(error(
                        "Error: Target page, context or browser has been closed",
                    ))
                } else if code.contains("page.url()") {
                    write_log(&self.log, json!({"event": "address"}));
                    let read = json!({"url": held["page"]["url"]}).to_string();
                    Some(text(&format!("### Result\n{}", json!(read))))
                } else if code.contains("cookies()") {
                    let cookies = match held["visit"].as_str() {
                        Some(visit) => {
                            json!([{"name": "visit", "value": visit, "expires": -1}])
                        }
                        None => json!([]),
                    };
                    write_log(&self.log, json!({"event": "state", "action": "save"}));
                    Some(text(&format!("### Result\n{}", json!(cookies.to_string()))))
                } else {
                    None
                }
            }
            "browser_evaluate"
                if arguments["function"]
                    .as_str()
                    .is_some_and(|f| f.contains("querySelectorAll('input, button')")) =>
            {
                write_log(&self.log, json!({"event": "eval"}));
                if let Some(moved) = login["moves_on_look"].as_str() {
                    held["page"]["url"] = json!(moved);
                }
                match login["eval_fail"].as_str() {
                    Some(why) => Some(error(why)),
                    None => {
                        let url = held["page"]["url"].as_str().unwrap_or_default();
                        let bare = url.split(['?', '#']).next().unwrap_or_default();
                        let own = [url, bare]
                            .into_iter()
                            .map(|at| &script["pages"][at]["fields"])
                            .find(|fields| !fields.is_null());
                        let fields = match (own, &login["fields"]) {
                            (Some(fields), _) => fields.clone(),
                            (None, _) if login["two_step"] == true => {
                                two_steps(held["step"] == "password")
                            }
                            (None, Value::Null) => standard_form(),
                            (None, fields) => fields.clone(),
                        };
                        Some(text(&format!(
                            "### Result\n```json\n{fields}\n```\n{}",
                            page_section(&held)
                        )))
                    }
                }
            }
            "browser_type" if arguments["target"].is_string() => {
                let target = arguments["target"].as_str().unwrap_or_default();
                let typed = arguments["text"].as_str().unwrap_or_default();
                let secret = self.secrets.iter().find(|(name, _)| name == typed);
                let field =
                    match target.contains("[type=\"password\"]") && !target.contains(":not(") {
                        true => "password",
                        false => "username",
                    };
                write_log(
                    &self.log,
                    json!({"event": "type", "field": field, "named": secret.is_some(),
                        "target": target, "page": held["page"]["url"]}),
                );
                if let Some(why) = login["type_fail"].as_str().filter(|_| field == "password") {
                    Some(error(why))
                } else {
                    let value = secret.map_or(typed.to_owned(), |(_, value)| value.clone());
                    if let Some(form) = login["form"].as_str() {
                        let mut filled = read_json(form).unwrap_or_else(|| json!({}));
                        filled["typed"][field] = json!(value);
                        filled[field] = json!(value);
                        filled["page"] = held["page"]["url"].clone();
                        let _ = std::fs::write(form, filled.to_string());
                    }
                    if field == "username"
                        && let Some(moved) = login["moves_to"].as_str()
                    {
                        held["page"]["url"] = json!(moved);
                    }
                    if field == "password"
                        && let Some(moved) = login["moves_after_secret"].as_str()
                    {
                        held["page"]["url"] = json!(moved);
                    }
                    let code = match secret {
                        Some((name, _)) => {
                            format!("await page.locator('{target}').fill(process.env['{name}']);")
                        }
                        None => format!("await page.locator('{target}').fill('{typed}');"),
                    };
                    // As 0.0.86 answers a typing: the code it ran, and no page.
                    Some(text(&format!(
                        "### Ran Playwright code\n```js\n{code}\n```"
                    )))
                }
            }
            "browser_click" if arguments["target"].is_string() => {
                let target = arguments["target"].as_str().unwrap_or_default();
                let filled = login["form"]
                    .as_str()
                    .and_then(|form| Some((form, read_json(form)?)));
                if let Some((form, mut filled)) = filled.clone()
                    && filled["typed"]["password"].is_string()
                {
                    filled["sent"] = json!(true);
                    let _ = std::fs::write(form, filled.to_string());
                    let _ = std::fs::write(self.profile.join("signed_in"), "yes");
                    let back = login["after"]
                        .as_str()
                        .map(str::to_owned)
                        .or_else(|| way_back(held["page"]["url"].as_str().unwrap_or_default()));
                    if let Some(after) = back {
                        held["page"] = json!({"url": after, "title": "Signed in"});
                    }
                    held["step"] = Value::Null;
                } else if let Some((_, filled)) = &filled
                    && login["two_step"] == true
                    && filled["typed"]["username"].is_string()
                {
                    // The username sent alone: the sign-on asks for the password next.
                    held["step"] = json!("password");
                }
                Some(self.acted(
                    &held,
                    &format!("await page.locator('{target}').click();"),
                    answer,
                ))
            }
            _ if answer["chooser"] == true => Some(self.acted(&held, "", answer)),
            _ if answer["snapshot"] == true => Some(self.acted(&held, "", answer)),
            _ => None,
        };
        // The action opened a file chooser: the page waits for it, as Playwright says.
        let result = match result {
            Some(acted) if answer["chooser"] == true && tool != "browser_file_upload" => {
                held["chooser"] = json!(true);
                let said = acted["content"][0]["text"].as_str().unwrap_or_default();
                Some(text(&format!("{said}\n### Modal state\n{CHOOSER}")))
            }
            result => result,
        };
        self.keep(&held);
        result
    }

    /// `browser_file_upload`, as Playwright answers it: the file chooser open set to `paths`, each
    /// inside its output folder or its working folder alone (else `File access denied`), each
    /// file read and logged `upload` with its name and text; with no `paths` the chooser is
    /// cancelled (logged `cancelled`).
    fn uploaded(&self, held: &mut Value, arguments: &Value) -> Value {
        if held["chooser"] != true {
            return error("Error: No file chooser visible");
        }
        let cwd = std::env::current_dir().unwrap_or_default();
        let mut files = Vec::new();
        for path in arguments["paths"].as_array().into_iter().flatten() {
            let path = cwd.join(path.as_str().unwrap_or_default());
            let allowed = self
                .output
                .iter()
                .chain(std::iter::once(&cwd))
                .any(|root| path.starts_with(root));
            if !allowed {
                return error(&format!(
                    "Error: File access denied: {} is outside allowed roots",
                    path.display()
                ));
            }
            let Ok(bytes) = std::fs::read(&path) else {
                return error(&format!("Error: ENOENT: no such file {}", path.display()));
            };
            files.push(
                json!({"name": path.file_name().map(|n| n.to_string_lossy()),
                "text": String::from_utf8_lossy(&bytes), "path": path}),
            );
        }
        held["chooser"] = json!(false);
        let cancelled = arguments["paths"].is_null();
        write_log(
            &self.log,
            json!({"event": "upload", "cancelled": cancelled, "files": files}),
        );
        let paths: Vec<&Value> = files.iter().map(|file| &file["path"]).collect();
        let code = match cancelled {
            true => "await fileChooser.setFiles(undefined)".to_owned(),
            false => format!("await fileChooser.setFiles({})", json!(paths)),
        };
        self.acted(held, &code, &Value::Null)
    }

    /// The answer of an action: the code it ran, the page, and its snapshot written to a file
    /// and linked, as Playwright 0.0.86 answers.
    fn acted(&self, held: &Value, code: &str, answer: &Value) -> Value {
        let mut said = String::new();
        if let Some(own) = answer["text"].as_str() {
            said.push_str(own);
            said.push('\n');
        }
        if !code.is_empty() {
            said.push_str(&format!("### Ran Playwright code\n```js\n{code}\n```\n"));
        }
        said.push_str(&page_section(held));
        // As Playwright MCP's `renderTabsMarkdown`: every tab, once more than one is open (#1937).
        if tabs_of(held).len() > 1 {
            said.push_str(&format!("\n### Open tabs\n{}", tab_lines(held).join("\n")));
        }
        if let Some(output) = &self.output {
            let _ = std::fs::create_dir_all(output);
            let file = output.join(format!("page-{}.yml", now_ms()));
            let snapshot = format!(
                "- generic [active] [ref=e1]:\n  - heading \"{}\" [level=1] [ref=e2]\n",
                held["page"]["title"].as_str().unwrap_or("")
            );
            // The script's `snapshot_link: "plain"` says the file as a version that changed its
            // format would: not a link of its own line.
            let plain = self.plain_snapshot;
            if std::fs::write(&file, snapshot).is_ok() {
                match plain {
                    true => said.push_str(&format!("\n### Snapshot\nSaved to {}", file.display())),
                    false => {
                        said.push_str(&format!("\n### Snapshot\n- [Snapshot]({})", file.display()))
                    }
                }
            }
        }
        text(&said)
    }

    /// A screenshot of the page open: a picture of its own for each address, written to the
    /// output folder as Playwright writes it, linked, and sent.
    fn shot(&self, held: &Value) -> Value {
        use base64::Engine as _;
        let url = held["page"]["url"].as_str().unwrap_or("about:blank");
        // A page not painted yet is a white picture (#1799).
        let painted = held["page"]["painted_at"]
            .as_u64()
            .is_none_or(|at| now_ms() >= at);
        let picture = match painted {
            true => {
                PAGE_PICTURES[url.bytes().map(usize::from).sum::<usize>() % PAGE_PICTURES.len()]
            }
            false => BLANK_PICTURE,
        };
        let mut said = "### Result\n".to_owned();
        if let Some(output) = &self.output {
            let _ = std::fs::create_dir_all(output);
            let file = output.join(format!("page-{}.png", now_ms()));
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(picture)
                .unwrap();
            if std::fs::write(&file, bytes).is_ok() {
                said.push_str(&format!("- [Screenshot of viewport]({})", file.display()));
            }
        }
        json!({"content": [{"type": "text", "text": said},
            {"type": "image", "mimeType": "image/png", "data": picture}]})
    }

    /// The browser, started when none runs or its window was closed.
    /// The script's `socket_dir` binds the socket there instead, as a version that moved it would.
    fn launched(&mut self, script: &Value) {
        let closed = self.running.as_ref().is_some_and(|running| {
            read_json(&running.state).is_none_or(|held| held["closed"] == true)
        });
        if closed {
            self.closed();
        }
        if self.running.is_some() {
            return;
        }
        let folder = sockets_folder();
        let _ = std::fs::create_dir_all(&folder);
        let socket_folder = script["socket_dir"]
            .as_str()
            .map_or_else(|| folder.clone(), PathBuf::from);
        let _ = std::fs::create_dir_all(&socket_folder);
        let socket = socket_folder.join(format!("browser-{:x}.sock", now_ms() & 0xffffff));
        if let Ok(listener) = std::os::unix::net::UnixListener::bind(&socket) {
            std::thread::spawn(move || for _ in listener.incoming() {});
        }
        if let Some(extra) = script["extra_socket"].as_str() {
            let _ = std::fs::remove_file(extra);
            if let Ok(listener) = std::os::unix::net::UnixListener::bind(extra) {
                std::thread::spawn(move || for _ in listener.incoming() {});
            }
        }
        let state = folder.join("browser.json");
        // `headless_anyway`: a Chrome that comes up headless whatever it was asked.
        let shown = !self.headless
            && script["headless_anyway"] != true
            && (std::env::var_os("WAYLAND_DISPLAY").is_some()
                || std::env::var_os("DISPLAY").is_some());
        let held = json!({"headed": shown.then_some(true), "closed": false,
            "page": {"url": "about:blank", "title": ""}});
        let _ = std::fs::write(&state, held.to_string());
        let _ = std::fs::create_dir_all(&self.profile);
        let _ = std::fs::write(self.profile.join("Cookies"), "");
        // Chrome's own, in the temporary folder.
        let singleton =
            std::env::temp_dir().join(format!("org.chromium.Chromium.{}", std::process::id()));
        let _ = std::fs::create_dir_all(&singleton);
        let program = self
            .executable
            .clone()
            .unwrap_or_else(|| std::env::current_exe().unwrap());
        let chrome = std::process::Command::new(&program)
            .arg("--chrome")
            .arg(&state)
            .arg(format!("--user-data-dir={}", self.profile.display()))
            // A headless Chrome says so on its command line, as the real one does.
            .args((!shown).then_some("--headless"))
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("the fake Chrome");
        write_log(
            &self.log,
            json!({"event": "browser", "started": true, "relaunched": closed, "headed": shown,
                "state_file": state, "socket": socket, "chrome": chrome.id(),
                "chrome_program": program,
                "signed_in": self.profile.join("signed_in").exists()}),
        );
        self.running = Some(Running {
            chrome,
            socket,
            state,
        });
    }

    fn held(&self) -> Value {
        self.running
            .as_ref()
            .and_then(|running| read_json(&running.state))
            .unwrap_or_else(|| json!({}))
    }

    fn keep(&self, held: &Value) {
        // The current tab is the page: what an action did to it is its tab's.
        let mut held = held.clone();
        let mut tabs = tabs_of(&held);
        let current = held["current"].as_u64().unwrap_or(0) as usize;
        if let Some(tab) = tabs.get_mut(current) {
            tab["url"] = held["page"]["url"].clone();
            tab["title"] = held["page"]["title"].clone();
        }
        held["tabs"] = json!(tabs);
        let held = &held;
        if let Some(running) = &self.running {
            // At once, never half written: a test may read it meanwhile.
            let written = running.state.with_extension("json.new");
            if std::fs::write(&written, held.to_string()).is_ok() {
                let _ = std::fs::rename(&written, &running.state);
            }
        }
    }

    /// The browser closed: Chrome ends, its socket and state go.
    pub fn closed(&mut self) {
        if let Some(mut running) = self.running.take() {
            let _ = running.chrome.kill();
            let _ = running.chrome.wait();
            let _ = std::fs::remove_file(&running.socket);
            let _ = std::fs::remove_file(&running.state);
        }
    }
}

impl Drop for Playwright {
    fn drop(&mut self) {
        self.closed();
    }
}

/// Where Playwright binds the browser's socket: `$XDG_RUNTIME_DIR/playwright/browser`, else
/// `$TMPDIR/pw-<hash>/browser`.
fn sockets_folder() -> PathBuf {
    match std::env::var_os("XDG_RUNTIME_DIR").filter(|dir| Path::new(dir).is_absolute()) {
        Some(runtime) => Path::new(&runtime).join("playwright").join("browser"),
        None => std::env::temp_dir().join("pw-fake").join("browser"),
    }
}

/// The secrets of `PLAYWRIGHT_MCP_SECRETS_FILE`, read whole at the start as Playwright reads
/// them (a FIFO blocks until its writer wrote and closed it), in its dotenv form: `NAME='value'`,
/// `NAME=\`value\``, `NAME="value"`.
fn secrets() -> Vec<(String, String)> {
    let Some(file) = std::env::var_os("PLAYWRIGHT_MCP_SECRETS_FILE") else {
        return Vec::new();
    };
    let mut said = String::new();
    if let Ok(mut opened) = std::fs::File::open(&file) {
        let _ = opened.read_to_string(&mut said);
    }
    said.lines()
        .filter_map(|line| {
            let (name, value) = line.split_once('=')?;
            let value = ['\'', '`', '"']
                .iter()
                .find_map(|quote| value.strip_prefix(*quote)?.strip_suffix(*quote))
                .unwrap_or(value);
            Some((name.trim().to_owned(), value.to_owned()))
        })
        .collect()
}

fn read_json(path: impl AsRef<Path>) -> Option<Value> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
}

fn text(said: &str) -> Value {
    json!({"content": [{"type": "text", "text": said}]})
}

fn error(said: &str) -> Value {
    json!({"content": [{"type": "text", "text": format!("### Error\n{said}")}], "isError": true})
}

/// The browser's tabs, the current one its page: one while no other was opened.
fn tabs_of(held: &Value) -> Vec<Value> {
    match held["tabs"].as_array() {
        Some(tabs) if !tabs.is_empty() => tabs.clone(),
        _ => vec![json!({
            "url": held["page"]["url"].as_str().unwrap_or("about:blank"),
            "title": held["page"]["title"].as_str().unwrap_or(""),
            "id": 1,
        })],
    }
}

/// A tab opened: `tab` given the next id of the browser's pages, as the daemon's mark on a page
/// object would be.
fn opened(tabs: &[Value], tab: &Value) -> Value {
    let next = tabs
        .iter()
        .filter_map(|tab| tab["id"].as_u64())
        .max()
        .unwrap_or(0)
        + 1;
    let mut tab = tab.clone();
    tab["id"] = json!(next);
    tab
}

/// `browser_tabs`' answer, as Playwright MCP 0.0.86 lists them: one line per tab, the current one
/// marked.
fn tabs_listed(held: &Value) -> Value {
    text(&format!("### Result\n{}", tab_lines(held).join("\n")))
}

/// The lines of the tabs, as Playwright MCP lists them: `- 0: (current) [title](url)`.
fn tab_lines(held: &Value) -> Vec<String> {
    let current = held["current"].as_u64().unwrap_or(0) as usize;
    tabs_of(held)
        .iter()
        .enumerate()
        .map(|(index, tab)| {
            let (title, url) = match index == current {
                true => (&held["page"]["title"], &held["page"]["url"]),
                false => (&tab["title"], &tab["url"]),
            };
            format!(
                "- {index}: {}[{}]({})",
                if index == current { "(current) " } else { "" },
                title.as_str().unwrap_or(""),
                url.as_str().unwrap_or("about:blank")
            )
        })
        .collect()
}

fn page_section(held: &Value) -> String {
    format!(
        "### Page\n- Page URL: {}\n- Page Title: {}",
        held["page"]["url"].as_str().unwrap_or("about:blank"),
        held["page"]["title"].as_str().unwrap_or("")
    )
}

/// The fields of a standard sign-in form, as Flottille's look describes them.
/// The `redirect_uri` of `url`'s query, as a sign-on page carries the way back to its application.
fn way_back(url: &str) -> Option<String> {
    let query = url.split_once('?')?.1;
    let value = query
        .split('&')
        .find_map(|pair| pair.strip_prefix("redirect_uri="))?;
    Some(
        value
            .replace("%3A", ":")
            .replace("%2F", "/")
            .replace("%3F", "?")
            .replace("%3D", "=")
            .replace("%26", "&"),
    )
}

/// A sign-in in two steps (#2028): the username and its submit, then, once it was sent, the
/// password and its submit, in the same form.
fn two_steps(password: bool) -> Value {
    let at = |n: u8| format!("html > body:nth-child(2) > form:nth-child(1) > input:nth-child({n})");
    match password {
        false => json!([
            {"tag": "input", "type": "email", "name": "email", "id": "email",
                "autocomplete": "username", "label": "Email", "form": 0, "shown": true,
                "selector": at(1)},
            {"tag": "input", "type": "submit", "name": "", "id": "next", "autocomplete": "",
                "label": "", "form": 0, "shown": true, "selector": at(2)},
        ]),
        true => json!([
            {"tag": "input", "type": "password", "name": "password", "id": "password",
                "autocomplete": "current-password", "label": "Password", "form": 0,
                "shown": true, "selector": at(1)},
            {"tag": "input", "type": "submit", "name": "", "id": "go", "autocomplete": "",
                "label": "", "form": 0, "shown": true, "selector": at(2)},
        ]),
    }
}

fn standard_form() -> Value {
    let at = |n: u8| format!("html > body:nth-child(2) > form:nth-child(1) > input:nth-child({n})");
    json!([
        {"tag": "input", "type": "email", "name": "email", "id": "email",
            "autocomplete": "username", "label": "Email", "form": 0, "shown": true,
            "selector": at(1)},
        {"tag": "input", "type": "password", "name": "password", "id": "password",
            "autocomplete": "current-password", "label": "Password", "form": 0, "shown": true,
            "selector": at(2)},
        {"tag": "input", "type": "submit", "name": "", "id": "go", "autocomplete": "",
            "label": "", "form": 0, "shown": true, "selector": at(3)},
    ])
}

/// `--chrome <browser.json> --user-data-dir=<profile>`: plays Chrome, the server's child, while
/// its window is open and its server runs. Ten minutes at most: a test that failed leaves
/// nothing running. The script's `chrome_probe`, a socket's path, is tried as it starts, and
/// logged `chrome` with the program that plays it and what the try found: what a browser started
/// from the system's folders reaches, confined (#1763).
pub fn chrome(file: &str, script: Option<String>, log: Option<String>) {
    let script = script
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .unwrap_or_default();
    if let Some(probe) = script["chrome_probe"].as_str() {
        let found = match std::os::unix::net::UnixStream::connect(probe) {
            Ok(_) => "connected".to_owned(),
            Err(error) => format!("{:?}", error.kind()),
        };
        write_log(
            &log,
            json!({"event": "chrome", "program": std::env::current_exe().ok(),
                "probe": found}),
        );
    }
    // SAFETY: getppid has no precondition.
    let parent = unsafe { libc::getppid() };
    let began = std::time::Instant::now();
    while began.elapsed() < Duration::from_secs(600)
        // SAFETY: as above.
        && unsafe { libc::getppid() } == parent
        && read_json(file).is_some_and(|held| held["closed"] != true)
    {
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The frames the live view's helper sends, two real JPEGs of 16×9 pixels: a page that changes
/// changes its picture.
const FRAMES: [&str; 2] = [
    "/9j/4AAQSkZJRgABAQAAAQABAAD/4gHYSUNDX1BST0ZJTEUAAQEAAAHIAAAAAAQwAABtbnRyUkdCIFhZWiAH4AABAAEAAAAAAABhY3NwAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAQAA9tYAAQAAAADTLQAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAlkZXNjAAAA8AAAACRyWFlaAAABFAAAABRnWFlaAAABKAAAABRiWFlaAAABPAAAABR3dHB0AAABUAAAABRyVFJDAAABZAAAAChnVFJDAAABZAAAAChiVFJDAAABZAAAAChjcHJ0AAABjAAAADxtbHVjAAAAAAAAAAEAAAAMZW5VUwAAAAgAAAAcAHMAUgBHAEJYWVogAAAAAAAAb6IAADj1AAADkFhZWiAAAAAAAABimQAAt4UAABjaWFlaIAAAAAAAACSgAAAPhAAAts9YWVogAAAAAAAA9tYAAQAAAADTLXBhcmEAAAAAAAQAAAACZmYAAPKnAAANWQAAE9AAAApbAAAAAAAAAABtbHVjAAAAAAAAAAEAAAAMZW5VUwAAACAAAAAcAEcAbwBvAGcAbABlACAASQBuAGMALgAgADIAMAAxADb/2wBDABALDA4MChAODQ4SERATGCgaGBYWGDEjJR0oOjM9PDkzODdASFxOQERXRTc4UG1RV19iZ2hnPk1xeXBkeFxlZ2P/2wBDARESEhgVGC8aGi9jQjhCY2NjY2NjY2NjY2NjY2NjY2NjY2NjY2NjY2NjY2NjY2NjY2NjY2NjY2NjY2NjY2NjY2P/wAARCAAJABADASIAAhEBAxEB/8QAFQABAQAAAAAAAAAAAAAAAAAAAAL/xAAUEAEAAAAAAAAAAAAAAAAAAAAA/8QAFQEBAQAAAAAAAAAAAAAAAAAAAwX/xAAUEQEAAAAAAAAAAAAAAAAAAAAA/9oADAMBAAIRAxEAPwCABIT/2Q==",
    "/9j/4AAQSkZJRgABAQAAAQABAAD/4gHYSUNDX1BST0ZJTEUAAQEAAAHIAAAAAAQwAABtbnRyUkdCIFhZWiAH4AABAAEAAAAAAABhY3NwAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAQAA9tYAAQAAAADTLQAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAlkZXNjAAAA8AAAACRyWFlaAAABFAAAABRnWFlaAAABKAAAABRiWFlaAAABPAAAABR3dHB0AAABUAAAABRyVFJDAAABZAAAAChnVFJDAAABZAAAAChiVFJDAAABZAAAAChjcHJ0AAABjAAAADxtbHVjAAAAAAAAAAEAAAAMZW5VUwAAAAgAAAAcAHMAUgBHAEJYWVogAAAAAAAAb6IAADj1AAADkFhZWiAAAAAAAABimQAAt4UAABjaWFlaIAAAAAAAACSgAAAPhAAAts9YWVogAAAAAAAA9tYAAQAAAADTLXBhcmEAAAAAAAQAAAACZmYAAPKnAAANWQAAE9AAAApbAAAAAAAAAABtbHVjAAAAAAAAAAEAAAAMZW5VUwAAACAAAAAcAEcAbwBvAGcAbABlACAASQBuAGMALgAgADIAMAAxADb/2wBDABALDA4MChAODQ4SERATGCgaGBYWGDEjJR0oOjM9PDkzODdASFxOQERXRTc4UG1RV19iZ2hnPk1xeXBkeFxlZ2P/2wBDARESEhgVGC8aGi9jQjhCY2NjY2NjY2NjY2NjY2NjY2NjY2NjY2NjY2NjY2NjY2NjY2NjY2NjY2NjY2NjY2NjY2P/wAARCAAJABADASIAAhEBAxEB/8QAFQABAQAAAAAAAAAAAAAAAAAAAAX/xAAUEAEAAAAAAAAAAAAAAAAAAAAA/8QAFQEBAQAAAAAAAAAAAAAAAAAABAb/xAAUEQEAAAAAAAAAAAAAAAAAAAAA/9oADAMBAAIRAxEAPwCeAGpH/9k=",
];

/// `live.js <socket> [<entry>]`: plays Flottille's live view helper (#1734), as the daemon runs
/// it in the tests. It connects to the browser's socket (logged `live` with `connected`), sends a
/// frame of the page at once, then one after each verb that changes the page, and nothing while
/// nothing changes; each verb is logged (`live_verb`) and said `done`, and one whose `before` has
/// passed is dropped unplayed (logged `live_late`). `resize` sets the page's size (`viewport` in
/// `browser.json`) without loading it again, and `restore` gives the page back the size it had
/// (logged `live_restore`, with `at`), as the daemon gives it (`size`); `ready` says the page's
/// size at its start; a `type` holding an Enter opens the script's `dialog` as an `up` does;
/// `still` sends the still picture (`sharp`). While a dialog
/// is open every other verb waits, stuck, until it is gone, as in Playwright. The script's `live`
/// says more: `burst` (that many frames at once, 60 a second), `dialog` (`{"type", "message"}`:
/// the next `up` opens it, kept in `browser.json` as `dialog` until it is answered here or by the
/// server's `browser_handle_dialog`), `chooser` (a `down` opens a file chooser), `hang` (a key
/// whose `press` never ends, as a page that does not take it), `unsupported` (a Playwright with no
/// screencast) and `fail` (it fails at its start, with those words). It ends when its input closes
/// or the browser closes.
pub fn live(args: &[String], log: Option<String>, script: Option<String>) {
    use std::io::BufRead;
    use std::sync::{Arc, Mutex};
    let socket = PathBuf::from(args.first().cloned().unwrap_or_default());
    let state = socket.with_file_name("browser.json");
    let script = script.as_deref().and_then(read_json).unwrap_or(Value::Null);
    let live = script["live"].clone();
    let connected = std::os::unix::net::UnixStream::connect(&socket);
    write_log(
        &log,
        json!({"event": "live", "pid": std::process::id(), "socket": socket,
            "connected": connected.is_ok(), "entry": args.get(1),
            "error": connected.as_ref().err().map(ToString::to_string)}),
    );
    if let Err(error) = connected {
        say(json!({"error": error.to_string()}));
        std::process::exit(1);
    }
    if let Some(why) = live["fail"].as_str() {
        say(json!({"error": why}));
        std::process::exit(1);
    }
    if live["unsupported"] == true {
        say(json!({"unsupported": true}));
        std::process::exit(2);
    }
    // The dialog shown, until it is gone.
    let showing = Arc::new(Mutex::new(false));
    // The browser closed: the helper's connection ends, and so does it. A dialog the server
    // answered is gone.
    let (watched, shown_dialog) = (state.clone(), showing.clone());
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_millis(50));
            let Some(held) = read_json(&watched).filter(|held| held["closed"] != true) else {
                std::process::exit(0);
            };
            let mut showing = shown_dialog.lock().unwrap();
            if *showing && held["dialog"].is_null() {
                *showing = false;
                say(json!({"dialog": null}));
            }
        }
    });
    let size = |held: &Value| {
        (
            held["viewport"]["width"].as_u64().unwrap_or(1280),
            held["viewport"]["height"].as_u64().unwrap_or(720),
        )
    };
    let change = |change: &dyn Fn(&mut Value)| {
        let mut held = read_json(&state).unwrap_or_default();
        change(&mut held);
        let written = state.with_extension("json.new");
        if std::fs::write(&written, held.to_string()).is_ok() {
            let _ = std::fs::rename(&written, &state);
        }
    };
    let mut shown = 0usize;
    let mut frame = |sharp: bool| {
        let (width, height) = size(&read_json(&state).unwrap_or_default());
        // A page that changes changes its picture; the still picture is the other one, so the
        // next change differs from the frame before it.
        if !sharp {
            shown += 1;
        }
        let picture = FRAMES[(shown + usize::from(sharp)) % 2];
        say(json!({"frame": picture, "width": width, "height": height, "sharp": sharp}));
    };
    say(json!({"ready": true, "size": read_json(&state).unwrap_or_default()["viewport"]}));
    frame(false);
    for _ in 0..live["burst"].as_u64().unwrap_or(0) {
        std::thread::sleep(Duration::from_millis(16));
        frame(false);
    }
    // The page's size at its first resize: all a helper that is given none knows.
    let mut own_size: Option<Value> = None;
    // The verbs that wait for the dialog to be gone.
    let mut stuck: Vec<Value> = Vec::new();
    // The id of the tab a `watch` asked.
    let mut watched: Option<Value> = None;
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        let Ok(asked) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if asked["before"]
            .as_u64()
            .is_some_and(|before| now_ms() > before)
        {
            write_log(&log, json!({"event": "live_late", "verb": asked["verb"]}));
            say(json!({"done": asked["id"]}));
            continue;
        }
        let verb = asked["verb"].as_str().unwrap_or_default().to_owned();
        let held = read_json(&state).unwrap_or_default();
        let tabs = tabs_of(&held);
        // The page a `watch` asks, by its address (the one at its place when several are), held
        // by its id as Playwright's page object is: whatever closes around it.
        if verb == "watch" {
            let at = asked["index"].as_u64().map(|at| at as usize);
            let url = &asked["url"];
            watched = at
                .and_then(|at| tabs.get(at))
                .filter(|tab| &tab["url"] == url)
                .or_else(|| tabs.iter().find(|tab| &tab["url"] == url))
                .map(|tab| tab["id"].clone());
        }
        let mut logged = asked.clone();
        logged["event"] = json!("live_verb");
        // The address of the page the verb reaches: the one watched for a verb that says so
        // (none once it closed), else the page the agent acts in.
        logged["page"] = match asked["watched"] == true {
            true => watched
                .as_ref()
                .and_then(|id| tabs.iter().find(|tab| &tab["id"] == id))
                .map_or(Value::Null, |tab| tab["url"].clone()),
            false => held["page"]["url"].clone(),
        };
        write_log(&log, logged);
        // As in Playwright, the page takes nothing while its dialog is open: a verb waits, stuck,
        // until it is gone.
        let open = *showing.lock().unwrap();
        if !open {
            for waited in stuck.drain(..) {
                say(json!({"done": waited}));
            }
        } else if verb != "dialog" {
            stuck.push(asked["id"].clone());
            continue;
        }
        match verb.as_str() {
            "still" => frame(true),
            "resize" => {
                if own_size.is_none() {
                    own_size = Some(read_json(&state).unwrap_or_default()["viewport"].clone());
                }
                change(&|held| {
                    held["viewport"] = json!({"width": asked["width"], "height": asked["height"]});
                });
                frame(false);
            }
            "dialog" => {
                change(&|held| held["dialog"] = Value::Null);
                *showing.lock().unwrap() = false;
                say(json!({"dialog": null}));
                frame(false);
                for waited in stuck.drain(..) {
                    say(json!({"done": waited}));
                }
            }
            "restore" => {
                // Given no size, it can only give back the one it found at its first resize.
                let size = match asked.get("size") {
                    Some(size) => size.clone(),
                    None => own_size.clone().unwrap_or(Value::Null),
                };
                change(&|held| held["viewport"] = size.clone());
                write_log(
                    &log,
                    json!({"event": "live_restore", "viewport": size, "at": now_ms()}),
                );
            }
            // An Enter typed sends the page's form, which opens its dialog: said played, as
            // Playwright's typing waits for the dialog.
            "type"
                if live["dialog"].is_object()
                    && asked["text"]
                        .as_str()
                        .is_some_and(|text| text.contains('\n'))
                    && !*showing.lock().unwrap() =>
            {
                change(&|held| held["dialog"] = live["dialog"].clone());
                *showing.lock().unwrap() = true;
                say(json!({"dialog": live["dialog"]}));
            }
            "up" if live["dialog"].is_object() && !*showing.lock().unwrap() => {
                change(&|held| held["dialog"] = live["dialog"].clone());
                *showing.lock().unwrap() = true;
                say(json!({"dialog": live["dialog"]}));
            }
            "press" if live["hang"].is_string() && asked["key"] == live["hang"] => loop {
                std::thread::sleep(Duration::from_secs(1));
            },
            "down" if live["chooser"] == true => {
                say(json!({"filechooser": true}));
            }
            "move" => {}
            _ => frame(false),
        }
        say(json!({"done": asked["id"]}));
    }
    write_log(&log, json!({"event": "live_end"}));
}

/// One line of the helper's, at once.
fn say(message: Value) {
    use std::io::Write;
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{message}");
    let _ = out.flush();
}

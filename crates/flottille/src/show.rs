//! `web {action: "show_link"}`: an agent hands the user a link (`docs/tools.md`, "Showing a link").
//! The daemon opens nothing: it checks the link and says it in an event, `agent.link_shown`, and
//! the window offers the user an Open button (`docs/events.md`). A picture the agent writes in its
//! message is checked as a file shown is, and said in an event of its own.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use flottille_core::{secrets, shown};
use serde::Deserialize;
use serde_json::{Value, json};
use url::Url;

use crate::daemon::Daemon;
use crate::gate::Verdict;
use crate::mcp::{Grant, Outcome, arguments};
use crate::place::{Place, Resolved};

/// The event that says a link an agent handed the user (`docs/events.md`).
pub const LINK_SHOWN: &str = "agent.link_shown";

/// The event that keeps, on the machine that has it, what an agent of another machine showed or
/// wrote the path of (`docs/events.md`): its machine says it to the user.
pub const SHOWN_ELSEWHERE: &str = "agent.shown_elsewhere";

/// The action's name in `web`.
pub const ACTION: &str = "show_link";
/// A title is a short line: the toast and the card show it whole.
const TITLE_CHARS: usize = 120;
/// What a link may be long: it rides in an event.
const URL_CHARS: usize = 2_000;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Arguments {
    #[allow(dead_code)]
    action: String,
    url: Option<String>,
    path: Option<String>,
    /// A bot's: the project `path` is in, taken off a call that is placed there (`bots::placed`).
    project: Option<String>,
    title: Option<String>,
}

/// Whether a call of `web` is this action.
pub fn is(args: &Value) -> bool {
    args["action"] == ACTION
}

/// What is shown: an address, checked, or a path, which is checked where it leads only once the
/// gate let its read through ([`checked`]).
enum Link {
    Url { url: Url, host: String },
    Path(String),
}

fn refuse(why: impl std::fmt::Display) -> String {
    format!("refused: {why}; nothing was shown")
}

/// The link and its title, or the refusal saying why and what to give instead.
fn asked(args: &Value) -> Result<(Link, Option<String>), String> {
    let args: Arguments = match arguments("web", args.clone()) {
        Ok(args) => args,
        Err(Outcome::Invalid(why)) => return Err(why),
        Err(_) => unreachable!("arguments only refuse"),
    };
    let title = args
        .title
        .map(|title| title.trim().to_owned())
        .filter(|title| !title.is_empty());
    if title
        .as_ref()
        .is_some_and(|t| t.chars().count() > TITLE_CHARS)
    {
        return Err(refuse(format!(
            "the title is longer than {TITLE_CHARS} characters: give a short one"
        )));
    }
    if args.url.is_some() && args.project.is_some() {
        return Err(refuse("project says where a path is, and a url takes none"));
    }
    let link = match (args.url, args.path) {
        (Some(url), None) => address(&url)?,
        (None, Some(path)) if !path.trim().is_empty() => Link::Path(path),
        _ => {
            return Err(refuse(
                "web show_link takes a url (http or https) or a path, one of them",
            ));
        }
    };
    Ok((link, title))
}

fn address(text: &str) -> Result<Link, String> {
    if text.chars().count() > URL_CHARS {
        return Err(refuse(format!(
            "this URL is longer than {URL_CHARS} characters"
        )));
    }
    let url = Url::parse(text.trim())
        .map_err(|error| refuse(format!("{text:?} is not a URL ({error})")))?;
    let host = url.host_str().unwrap_or_default().to_owned();
    if !matches!(url.scheme(), "http" | "https") || host.is_empty() {
        return Err(refuse(format!(
            "show_link shows an http or https URL, and {text:?} is not one"
        )));
    }
    let env = std::env::vars_os().collect();
    if secrets::mask(url.as_str(), &env) != url.as_str() {
        return Err(refuse("this URL holds what looks like a secret"));
    }
    Ok(Link::Url { url, host })
}

/// Why a file of the place is not shown.
enum Unshown {
    /// Where it really leads is not inside the place.
    Outside(String),
    /// It is no document: what the system's handler would run.
    NoDocument(String),
}

/// A file of the place, or one Flottille gave the agent (`gate::given`), that may be shown, where
/// it really leads, as it is said, and the file opened on the checks (no link followed), or why
/// not: what a picture written in a message checks. What is recorded of it is read from that handle, never from the path again.
fn of_place(
    daemon: &Daemon,
    grant: &Grant,
    named: &str,
) -> Result<(PathBuf, String, std::fs::File), Unshown> {
    let place = &grant.place;
    let resolved = place.resolve(&place.root, named);
    let given = || {
        crate::gate::given(&own_folders(daemon), &resolved, |of| {
            crate::tree::of_its_tree(daemon, &grant.agent, of)
        })
    };
    if resolved.unfollowed.is_some() || !(resolved.inside || given()) {
        return Err(Unshown::Outside(format!(
            "{} is not inside your place ({})",
            resolved.shown,
            place.root.display()
        )));
    }
    let file = shown::open_document(&resolved.path)
        .map_err(|why| Unshown::NoDocument(format!("{}: {why}", resolved.shown)))?;
    Ok((resolved.path, resolved.shown, file))
}

/// What a path shown leads to.
#[derive(Clone, Copy, PartialEq)]
enum What {
    Document,
    /// A file a desktop would run: a click opens its folder with it selected, never runs it.
    Program,
    Folder,
}

/// A file or a folder a path names, checked: where it really leads, as it is said, as it was
/// written, what it is, and the device and inode read from the handle the checks were made on.
struct Found {
    real: PathBuf,
    shown: String,
    written: PathBuf,
    what: What,
    identity: (u64, u64),
    size: Option<u64>,
}

/// How a path that leads nowhere is refused, and one outside what may be shown with no word of the
/// user's: what a file of another machine is refused with here.
const NOT_A_FILE: &str = "it is not a file";
const OUTSIDE: &str = "is outside what this agent may show";

/// What `resolved` leads to, where it is now, or why it is none: a regular file (a document or a
/// program) or a folder, never a device, a fifo or a socket, which is looked at and never opened.
/// A macOS `.app`, a folder `open` launches, is a program.
fn found(resolved: Resolved) -> Result<Found, String> {
    use std::os::unix::fs::MetadataExt as _;
    let not_a_file = || format!("{}: {NOT_A_FILE}", resolved.shown);
    if resolved.unfollowed.is_some() {
        return Err(not_a_file());
    }
    let meta = std::fs::symlink_metadata(&resolved.path).map_err(|_| not_a_file())?;
    let (what, meta) = if meta.is_dir() {
        let what = match shown::runs_by_name(&resolved.path) {
            Some(_) => What::Program,
            None => What::Folder,
        };
        (what, meta)
    } else if !meta.file_type().is_file() {
        return Err(not_a_file());
    } else {
        let file = shown::open_regular(&resolved.path)
            .map_err(|why| format!("{}: {why}", resolved.shown))?;
        let meta = file.metadata().map_err(|_| not_a_file())?;
        let what = match shown::program(&meta, &resolved.path) {
            Some(_) => What::Program,
            None => What::Document,
        };
        (what, meta)
    };
    Ok(Found {
        size: meta.is_file().then_some(meta.len()),
        identity: (meta.dev(), meta.ino()),
        real: resolved.path,
        shown: resolved.shown,
        written: resolved.written,
        what,
    })
}

/// The file or the folder `named` leads to, decided as `fs_read` decides the path it opens
/// (`files::read_path`): where it leads now, refused in every mode where a read is (a login,
/// Flottille's keys), and, once the user or the judge let it through (`approved`), refused when it
/// changed since. Then what it is ([`found`]).
fn checked(
    daemon: &Daemon,
    grant: &Grant,
    approved: Option<crate::gate::Class>,
    named: &str,
) -> Result<Found, String> {
    let (placed, named) = read_as(daemon, grant, named);
    let cx = crate::files::Context {
        daemon,
        agent: &grant.agent,
        place: &placed.place,
        approved,
        call: None,
        epoch: grant.epoch,
    };
    let named = named.as_str();
    let resolved = cx.read_path(named).map_err(|outcome| match outcome {
        Outcome::Refused(why)
        | Outcome::Invalid(why)
        | Outcome::Failed(why)
        | Outcome::Unknown(why) => why,
        _ => format!("{named}: it cannot be shown"),
    })?;
    found(resolved)
}

/// The grant and the path a read of `named` by `grant` is made with, which showing it follows: a
/// bot's read of a full path in a project of its scope is that project's main checkout's
/// (`bots::placed`, #2150); any other is the agent's own.
fn read_as(daemon: &Daemon, grant: &Grant, named: &str) -> (Grant, String) {
    match crate::bots::placed(daemon, grant, "fs_read", &json!({"path": named})) {
        Some((placed, args)) => {
            let path = args["path"].as_str().unwrap_or(named).to_owned();
            (placed, path)
        }
        None => (grant.clone(), named.to_owned()),
    }
}

/// The gate's verdict: a link that fails its own checks is refused in every mode, an address
/// passes in every mode, and a path is judged exactly as the agent's read of it (`fs_read`, its
/// exceptions lifted): refused, passed or held as that read would be, wherever it lies.
pub fn verdict(daemon: &Daemon, grant: &Grant, args: &Value) -> Verdict {
    match asked(args) {
        Ok((Link::Path(named), _)) => {
            let (placed, named) = read_as(daemon, grant, &named);
            crate::mcp::read_verdict(daemon, &placed, &named)
        }
        Ok(_) => Verdict::Allow,
        Err(why) => Verdict::Deny(why),
    }
}

/// Says the link in an event; the user opens it, or not. A path is checked where it leads now,
/// as the read the gate let through (`approved`).
pub async fn show(
    daemon: &Arc<Daemon>,
    grant: &Grant,
    args: Value,
    approved: Option<crate::gate::Class>,
) -> Outcome {
    let (link, title) = match asked(&args) {
        Ok(asked) => asked,
        Err(why) => return Outcome::Refused(why),
    };
    let title = title.map(|title| crate::mcp::masked(&title, &grant.place));
    let mut opened = "They open it with a click; nothing opened by itself.";
    let (named, data) = match link {
        Link::Url { url, host } => (
            title.clone().unwrap_or_else(|| host.clone()),
            json!({"agent": grant.agent, "kind": "url", "target": url.as_str(),
                "title": title, "host": host}),
        ),
        Link::Path(named) => {
            // The disk is looked at off the runtime's thread, as long as the gate looked at it.
            let read = json!({"path": named});
            let (of, by) = (daemon.clone(), grant.clone());
            let look = move || checked(&of, &by, approved, &named);
            let looked = crate::mcp::looked_at(&grant.place, "fs_read", &read, look).await;
            // Its session may have ended, or been replaced, meanwhile.
            if let Some(refused) = crate::mcp::stale(daemon, grant, "web") {
                return refused;
            }
            let found = match looked.and_then(|found| found) {
                Ok(found) => found,
                // The read's own refusal says it whole; what the path is not, ours.
                Err(why) if why.starts_with("refused: ") => return Outcome::Refused(why),
                Err(why) => return Outcome::Refused(refuse(why)),
            };
            // What a machine serving it later tells the file shown from another at the same path.
            let (dev, ino) = found.identity;
            let kind = match found.what {
                What::Folder => "folder",
                What::Document | What::Program => "file",
            };
            let mut data = json!({"agent": grant.agent, "kind": kind, "target": found.real,
                "title": title, "host": null, "shown": found.shown, "dev": dev, "ino": ino});
            if found.what == What::Program {
                data["program"] = true.into();
                opened = "It is a program: a click opens its folder with it selected, and never \
                    runs it; nothing opened by itself.";
            }
            (title.clone().unwrap_or(found.shown), data)
        }
    };
    // For an agent of another machine it is said there, in that agent's conversation (`across`);
    // here it is kept, for that machine to be served the file by.
    let elsewhere = crate::across::is_stand_in(&grant.agent);
    let name = match elsewhere {
        true => SHOWN_ELSEWHERE,
        false => LINK_SHOWN,
    };
    let said = daemon.write(|store| {
        let event = store.append_agent_event(&grant.agent, name, data, false)?;
        Ok((event.seq, event))
    });
    match said {
        Ok(shown) => {
            if elsewhere {
                crate::mcp::call_said("shown", shown.into());
            }
            Outcome::Done(format!("Shown to the user: {named}. {opened}"))
        }
        Err(error) => Outcome::Failed(error.to_string()),
    }
}

// ── A picture written in a message ──────────────────────────────────────────────────────────

/// The event that says a picture an agent wrote in its message (`docs/events.md`).
pub const PICTURE_SHOWN: &str = "agent.picture_shown";

/// What the kit's Markdown view parses a reply with: the pictures found are the ones it draws.
fn parse_options() -> markdown::ParseOptions {
    let mut options = markdown::ParseOptions::gfm();
    options.constructs.math_text = true;
    options.constructs.math_flow = true;
    options
}

/// The pictures `text` holds as `![alt](src)`, each source once, in their order.
fn written(text: &str) -> Vec<(String, String)> {
    fn walk(node: &markdown::mdast::Node, found: &mut Vec<(String, String)>) {
        if let markdown::mdast::Node::Image(image) = node
            && !found.iter().any(|(src, _)| *src == image.url)
        {
            found.push((image.url.clone(), image.alt.clone()));
        }
        for child in node.children().into_iter().flatten() {
            walk(child, found);
        }
    }
    let mut found = Vec::new();
    if let Ok(root) = markdown::to_mdast(text, &parse_options()) {
        walk(&root, &mut found);
    }
    found
}

/// The most pictures of one message that are checked: the others are said not shown, unread.
pub const MOST_PICTURES: usize = 20;
/// The most of a picture read to know what it is and its size in pixels: its header.
const HEADER_BYTES: u64 = 256 * 1024;

/// The data of the events that say the pictures of a message `agent` ended with `text`, said as
/// it was recorded (`docs/tools.md`, "A picture in the message"): each file of its place that is a
/// picture `agent.file` serves is named once, with every source that leads to it, and never its
/// bytes; the others say why they are not shown, and past [`MOST_PICTURES`] the rest are said in
/// one event, unchecked. An address is never fetched. It reads files: run it off the async
/// workers.
pub fn pictures(daemon: &Daemon, agent: &str, text: &str) -> Vec<Value> {
    let written = written(text);
    if written.is_empty() {
        return Vec::new();
    }
    let grant = daemon
        .read(|store| store.agent(agent))
        .ok()
        .flatten()
        .ok_or_else(|| "the session is gone".to_owned())
        .and_then(|agent| crate::mcp::grant_of(daemon, &agent));
    let file_of = |data: &Value| data["dev"].as_u64().zip(data["ino"].as_u64());
    let mut said: Vec<Value> = Vec::new();
    let mut beyond = Vec::new();
    for (n, (src, alt)) in written.into_iter().enumerate() {
        if n >= MOST_PICTURES {
            beyond.push(src);
            continue;
        }
        let mut data = match &grant {
            Ok(grant) => picture(daemon, grant, &src),
            Err(why) => json!({"refused": why}),
        };
        // The same file written another way (`a.png`, `./a.png`) is one picture.
        if let Some(id) = file_of(&data)
            && let Some(same) = said.iter_mut().find(|other| file_of(other) == Some(id))
        {
            if let Some(sources) = same["sources"].as_array_mut() {
                sources.push(src.into());
            }
            continue;
        }
        data["src"] = src.clone().into();
        data["alt"] = alt.into();
        data["sources"] = json!([src]);
        said.push(data);
    }
    if let Some(first) = beyond.first() {
        said.push(json!({"src": first, "alt": "", "sources": beyond,
            "refused": format!("only the first {MOST_PICTURES} pictures of a message are shown")}));
    }
    said
}

/// A picture of the place, or given to the agent, named `src`: where it is, its size and its pixels,
/// or why it is not shown.
fn picture(daemon: &Daemon, grant: &Grant, src: &str) -> Value {
    match picture_of(daemon, grant, src) {
        Ok(found) => found,
        Err(why) => json!({"refused": why}),
    }
}

fn picture_of(daemon: &Daemon, grant: &Grant, src: &str) -> Result<Value, String> {
    use std::io::Read as _;
    if Url::parse(src).is_ok() || src.starts_with("//") {
        return Err(format!(
            "{src} is an address, and an address is never fetched: a picture of the message is a \
             file of your place"
        ));
    }
    let (real, shown, file) = of_place(daemon, grant, src).map_err(|why| match why {
        Unshown::Outside(why) | Unshown::NoDocument(why) => why,
    })?;
    let mime = media_type(&shown)
        .filter(|mime| mime.starts_with("image/"))
        .ok_or_else(|| format!("{shown} is no picture: a png, jpeg, gif or webp is shown"))?;
    let meta = file
        .metadata()
        .map_err(|_| format!("{shown}: it cannot be read"))?;
    let size = meta.len();
    if size > shown::PICTURE_BYTES {
        return Err(format!("{shown} is larger than 20 MiB"));
    }
    // Its header says what it is and how large: the rest is read by the window that draws it.
    let mut header = Vec::new();
    file.take(HEADER_BYTES)
        .read_to_end(&mut header)
        .map_err(|_| format!("{shown}: it cannot be read"))?;
    let (width, height) = flottille_core::images::dimensions(mime, &header)
        .filter(|_| flottille_core::images::is_picture(mime, &header))
        .ok_or_else(|| format!("{shown} is no picture its name says"))?;
    if width.max(height) > flottille_core::images::MAX_SIDE {
        return Err(format!(
            "{shown} is {width} by {height} px, larger than {} px on a side",
            flottille_core::images::MAX_SIDE
        ));
    }
    let (dev, ino) = {
        use std::os::unix::fs::MetadataExt as _;
        (meta.dev(), meta.ino())
    };
    Ok(
        json!({"kind": "file", "target": real, "shown": shown, "dev": dev, "ino": ino,
        "size": size, "width": width, "height": height}),
    )
}

// ── A path written in a message ─────────────────────────────────────────────────────────────

/// The event that says a path of a file an agent wrote in its message (`docs/events.md`).
pub const PATH_SHOWN: &str = "agent.path_shown";

/// The most paths of one message that are checked: the rest stay text, unread.
pub const MOST_PATHS: usize = 50;

/// The data of the events that say the paths of files a message `agent` ended with `text` writes
/// (`docs/tools.md`, "A path in the message"): each path that leads to a file or a folder the
/// agent may show without a word (`path_of`) is said once with every way it was written; a program is said to open its
/// folder. A path written alone that leads nowhere, or where the agent may not show it, is not
/// said: it stays text. A Markdown link to a path is always said, with why it does not open when
/// it does not. It reads the disk: run it off the async workers.
///
/// A path a bot read in a project of another machine is that machine's, whatever this one has at
/// the same place (#2180): it is checked there, and served by it.
pub fn paths(daemon: &Arc<Daemon>, agent: &str, text: &str) -> Vec<Value> {
    let written = flottille_core::written_paths::written(text);
    if written.is_empty() {
        return Vec::new();
    }
    let Some(grant) = daemon
        .read(|store| store.agent(agent))
        .ok()
        .flatten()
        .and_then(|agent| crate::mcp::grant_of(daemon, &agent).ok())
    else {
        return Vec::new();
    };
    let full = crate::judge::mode(daemon, agent) == flottille_core::agent::GateMode::Full;
    let roots = message_roots(daemon, &grant);
    let file_of = |data: &Value| {
        let machine = data["there"]["key"].as_str().map(str::to_owned);
        Some((machine, data["dev"].as_u64()?, data["ino"].as_u64()?))
    };
    let mut said: Vec<Value> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let written: Vec<_> = written
        .into_iter()
        .filter(|path| seen.insert(path.source.clone()))
        .take(MOST_PATHS)
        .collect();
    let named = written.iter().map(|path| path.path.as_str());
    let there = elsewhere(daemon, agent, named, false);
    for path in written {
        let found = match there.get(&path.path) {
            Some(found) => found.clone(),
            None => path_of(daemon, &grant, &roots, full, &path.path),
        };
        let mut data = match found {
            Ok(data) => data,
            Err(why) if path.label.is_some() => json!({"refused": why}),
            Err(_) => continue,
        };
        // The same file written another way (`/w/a.html`, `file:///w/a.html`) is one path.
        let id = file_of(&data);
        if id.is_some()
            && let Some(same) = said.iter_mut().find(|other| file_of(other) == id)
        {
            if let Some(sources) = same["sources"].as_array_mut() {
                sources.push(path.source.into());
            }
            continue;
        }
        data["src"] = path.source.clone().into();
        data["sources"] = json!([path.source]);
        data["line"] = path.line.into();
        if let Some(fragment) = path.fragment {
            data["fragment"] = fragment.into();
        }
        said.push(data);
    }
    said
}

/// What the path `named` a bot gives as a proof leads to, as the same path of its message is
/// checked and found (`paths`), on this machine or the one it read it on, which masks what it sends
/// of it. It reads the disk: run it off the async workers.
pub fn path_given(daemon: &Arc<Daemon>, grant: &Grant, named: &str) -> Result<Value, String> {
    match elsewhere(daemon, &grant.agent, std::iter::once(named), true).remove(named) {
        Some(found) => found,
        None => {
            let full =
                crate::judge::mode(daemon, &grant.agent) == flottille_core::agent::GateMode::Full;
            path_of(daemon, grant, &message_roots(daemon, grant), full, named).map_err(|why| {
                // Only what a file of another machine is refused with, whether it is one or not.
                let unknown = why.ends_with(NOT_A_FILE) || why.ends_with(OUTSIDE);
                match unknown
                    && crate::link::remote_of(daemon)
                        .is_ok_and(|remote| !remote.runners().is_empty())
                {
                    true => format!(
                        "{why}; if it is on another machine, read it there first (fs_read with its \
                         project and machine), then give this path again"
                    ),
                    false => why,
                }
            })
        }
    }
}

/// The whole file `found` leads to (`path_given`), of this machine or of another, at most `most`
/// bytes.
pub async fn whole(
    daemon: &Arc<Daemon>,
    agent: &str,
    found: &Value,
    most: u64,
) -> Result<Vec<u8>, String> {
    use base64::Engine as _;
    let shown = found["shown"].as_str().unwrap_or("it");
    if found["kind"] != "file" {
        return Err(format!("{shown} is a folder: name a file of it"));
    }
    if found["program"] == true {
        return Err(format!("{shown} is a program, which nothing opens"));
    }
    let mut bytes: Vec<u8> = Vec::new();
    let mut tries = 0;
    let mut again = 0;
    loop {
        let offset = bytes.len() as u64;
        let (size, chunk) = if found["there"].is_object() {
            let asked = flottille_core::protocol::AgentFile {
                agent: agent.to_owned(),
                shown: None,
                name: None,
                offset,
                length: Some(CHUNK),
            };
            let answer =
                match crate::across::file_there(daemon, agent, &found["there"], &asked).await {
                    Ok(answer) => answer,
                    // It serves as much as it takes: asked again shortly, as the window does.
                    Err(why) if why.message.contains("busy:") && tries < BUSY_TRIES => {
                        tries += 1;
                        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                        continue;
                    }
                    // The rest of another masking of it could be of another version.
                    Err(why) if why.message.contains(GONE) && again < GONE_TRIES => {
                        again += 1;
                        bytes.clear();
                        continue;
                    }
                    Err(why) => return Err(why.message),
                };
            let chunk = base64::engine::general_purpose::STANDARD
                .decode(answer["data"].as_str().unwrap_or_default())
                .map_err(|_| format!("{shown}: its machine sent what is no file"))?;
            (answer["size"].as_u64().unwrap_or(0), chunk)
        } else {
            let target = found["target"].as_str().unwrap_or_default().to_owned();
            crate::timings::spawn_blocking(move || read_chunk(&target, offset, CHUNK))
                .await
                .map_err(|error| error.to_string())??
        };
        if size > most {
            return Err(format!("{shown} is over {} MiB", most >> 20));
        }
        let ended = chunk.is_empty();
        bytes.extend(chunk);
        if ended || bytes.len() as u64 >= size {
            return Ok(bytes);
        }
    }
}

/// How many times a chunk is asked again of a machine that is busy.
const BUSY_TRIES: u32 = 20;
/// How many times a copy is started again whose masked text its machine no longer holds.
const GONE_TRIES: u32 = 2;

/// What the other machines say of those of the paths `written` in a message of `agent` that it
/// read there last (`bots::read_of`), by path: the data of its event, or why it opens nothing. What
/// such a machine refuses is never looked for here: the file of the same path here is another.
/// `masked` asks for files served as they are kept, their secrets masked there.
fn elsewhere<'a>(
    daemon: &Arc<Daemon>,
    agent: &str,
    written: impl Iterator<Item = &'a str>,
    masked: bool,
) -> HashMap<String, Result<Value, String>> {
    let mut found = HashMap::new();
    // A session acts on its own machine: only a bot reads a project of another.
    if !crate::bots::is_bot(daemon, agent) {
        return found;
    }
    // A message checked while the daemon stops has no link to ask through.
    let Ok(runtime) = tokio::runtime::Handle::try_current() else {
        return found;
    };
    let reads = crate::bots::last_reads(daemon, agent);
    let mut asked: BTreeMap<_, Vec<&str>> = BTreeMap::new();
    for path in written {
        if let Some(read) = crate::bots::read_of(&reads, path)
            && let Some(there) = &read.there
        {
            let paths = asked.entry(there).or_default();
            if !paths.contains(&path) {
                paths.push(path);
            }
        }
    }
    for (there, paths) in asked {
        let answered = runtime.block_on(crate::across::paths_there(
            daemon, agent, there, &paths, masked,
        ));
        for (at, path) in paths.into_iter().enumerate() {
            let said = match &answered {
                Ok(said) => said
                    .get(at)
                    .cloned()
                    .unwrap_or_else(|| Err(format!("{path}: its machine said nothing of it"))),
                Err(why) => Err(format!("{path}: {why}")),
            };
            found.insert(path.to_owned(), said);
        }
    }
    found
}

/// What the paths `named` of a message of `stand_in`, a bot of another machine whose place here is
/// the grant's project, lead to: each checked as one of a message of this machine's bot is, and
/// kept (`SHOWN_ELSEWHERE`) for its file to be served by, `seq` naming it; or `refused`. With
/// `masked`, what is served of it is masked as a read of the grant's project is.
pub fn paths_for(
    daemon: &Arc<Daemon>,
    grant: &Grant,
    named: &[String],
    masked: bool,
) -> Vec<Value> {
    let full = crate::judge::mode(daemon, &grant.agent) == flottille_core::agent::GateMode::Full;
    let roots = message_roots(daemon, grant);
    named
        .iter()
        .take(MOST_PATHS)
        .map(|named| {
            let kept = path_of(daemon, grant, &roots, full, named).and_then(|mut data| {
                data["agent"] = grant.agent.as_str().into();
                if masked {
                    data["masked"] = grant.place.project.as_str().into();
                }
                let seq = daemon
                    .write(|store| {
                        let event = store.append_agent_event(
                            &grant.agent,
                            SHOWN_ELSEWHERE,
                            data.clone(),
                            false,
                        )?;
                        Ok((event.seq, event))
                    })
                    .map_err(|error| error.to_string())?;
                data["seq"] = seq.into();
                Ok(data)
            });
            kept.unwrap_or_else(|why| json!({"refused": why}))
        })
        .collect()
}

/// The main checkout and every workspace of the agent's project, or of each project of a bot's
/// scope.
fn project_places(daemon: &Daemon, grant: &Grant) -> Vec<Place> {
    let mut projects = crate::bots::projects_covered(daemon, &grant.agent);
    if !projects.iter().any(|p| p.name == grant.place.project)
        && let Ok(own) = crate::projects::load_project(daemon, &grant.place.project)
    {
        projects.push(own);
    }
    let mut places = Vec::new();
    for project in projects {
        let workspaces = daemon
            .read(|store| store.workspaces(Some(&project.name)))
            .unwrap_or_default();
        places.push(Place::main(&project, project.folder.clone()));
        places.extend(
            workspaces
                .iter()
                .map(|workspace| Place::of_workspace(workspace, workspace.folder.clone())),
        );
    }
    places
}

/// The values of the files of secrets of the places of `grant` the file at `target` is in: what a
/// copy kept of it is masked of.
pub fn secrets_around(daemon: &Daemon, grant: &Grant, target: &Path) -> Vec<String> {
    project_places(daemon, grant)
        .iter()
        .filter(|place| {
            target.starts_with(&place.root)
                || std::fs::canonicalize(&place.root).is_ok_and(|root| target.starts_with(root))
        })
        .flat_map(Place::secret_values)
        .collect()
}

/// The folders a path written in a message may lead into with no word of the gate, as #1932 set
/// them: the session's own folder, its project's, and every workspace of the project, each as
/// written and where it really leads, read once for the whole message. A bot has those of each
/// project of its scope, as a session of that project has them (#2224).
fn message_roots(daemon: &Daemon, grant: &Grant) -> Vec<PathBuf> {
    let mut roots = vec![grant.place.root.clone()];
    roots.extend(
        project_places(daemon, grant)
            .into_iter()
            .map(|place| place.root),
    );
    let real: Vec<PathBuf> = roots
        .iter()
        .filter_map(|root| std::fs::canonicalize(root).ok())
        .collect();
    roots.extend(real);
    roots.sort();
    roots.dedup();
    roots
}

/// The file or the folder `named` leads to, or why not. What a read refuses in every mode (a
/// login, Flottille's keys) is refused; inside [`message_roots`] it is said; anywhere else it is
/// judged as its read (`show_link`'s rule), and what the gate would ask passes only in Full, since
/// a message asks nobody. Where it leads is looked at only once that is settled.
fn path_of(
    daemon: &Daemon,
    grant: &Grant,
    roots: &[PathBuf],
    full: bool,
    named: &str,
) -> Result<Value, String> {
    let (grant, named) = read_as(daemon, grant, named);
    let (grant, named) = (&grant, named.as_str());
    let resolved = grant.place.resolve(&grant.place.root, named);
    if let Some(why) = crate::gate::forbidden(
        &own_folders(daemon),
        grant.place.home.as_deref(),
        &resolved,
        false,
    ) {
        return Err(why);
    }
    let within = |path: &Path| roots.iter().find(|root| path.starts_with(root));
    if resolved.unfollowed.is_some() || within(&resolved.path).is_none() {
        match crate::mcp::read_verdict(daemon, grant, named) {
            Verdict::Allow => {}
            Verdict::Ask(_) if full => {}
            Verdict::Deny(why) => return Err(why),
            Verdict::Ask(_) => {
                return Err(format!("{} {OUTSIDE}", resolved.shown));
            }
        }
    }
    let found = found(resolved)?;
    // A file of secrets, or anything of a repository's own folder, is never offered: as
    // written, and where it really leads.
    let relative = |path: &Path| {
        within(path)
            .and_then(|root| path.strip_prefix(root).ok())
            .unwrap_or(path)
            .to_path_buf()
    };
    if kept_back(&relative(&found.written)) || kept_back(&relative(&found.real)) {
        return Err(format!(
            "{} is a file of secrets or of a repository's own folder, which is never shown",
            found.shown
        ));
    }
    let (dev, ino) = found.identity;
    let mut data = json!({"kind": if found.what == What::Folder { "folder" } else { "file" },
        "target": found.real, "shown": found.shown, "dev": dev, "ino": ino});
    if let Some(size) = found.size {
        data["size"] = size.into();
    }
    if found.what == What::Program {
        data["program"] = true.into();
    }
    Ok(data)
}

/// Flottille's own folders, the data folder first: what `gate::forbidden` keeps from every read.
fn own_folders(daemon: &Daemon) -> [PathBuf; 4] {
    let paths = &daemon.paths;
    [
        paths.data.clone(),
        paths.config.clone(),
        paths.state.clone(),
        paths.runtime.clone(),
    ]
}

/// Whether `path` goes through a `.git` folder or names a file of secrets (`.env`, `.env.*`):
/// what a path written in a message never offers, as a skill never serves it.
fn kept_back(path: &Path) -> bool {
    path.components().any(|part| {
        let part = part.as_os_str().to_string_lossy();
        part == ".git" || secrets::secret_file(&part)
    })
}

// ── A file shown, served to another device ───────────────────────────────────────────────────

/// The most of a file one answer of `agent.file` carries: in base64, with its JSON, it stays
/// within the frame a link takes (`flottille_link::FRAME_LIMIT`, 1 MiB).
pub const CHUNK: u64 = 512 * 1024;
/// The largest file served: a video of a session, not a disk.
const MOST_SERVED: u64 = 2 * 1024 * 1024 * 1024;
/// The bytes per second this machine serves, all devices together: a video plays at it, and a
/// device that asks without end takes no more of the machine and less than a third of the
/// requests its signature allows in five minutes (`flottille_link::NONCES_PER_DEVICE`).
const RATE: u64 = 2 * 1024 * 1024;

/// The longest a chunk waits for the machine's rate: a chunk that would wait more is refused at
/// once, and the asker tries again. The wait of one asker never grows into the others'.
const MOST_WAIT: std::time::Duration = std::time::Duration::from_secs(3);
/// The calls of `agent.file` the machine holds at once, each with its chunk in memory, whoever
/// asks (the daemon does not know the device here): the others are refused at once.
const MOST_IN_FLIGHT: usize = 8;

/// The calls of `agent.file` in flight.
static IN_FLIGHT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// One call in flight, counted until it is dropped.
struct InFlight;

impl InFlight {
    fn enter() -> Option<InFlight> {
        use std::sync::atomic::Ordering::SeqCst;
        IN_FLIGHT
            .try_update(SeqCst, SeqCst, |held| {
                (held < MOST_IN_FLIGHT).then_some(held + 1)
            })
            .ok()
            .map(|_| InFlight)
    }
}

impl Drop for InFlight {
    fn drop(&mut self) {
        IN_FLIGHT.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

/// What `agent.file` serves, by the extension of the file: a picture or a video.
pub fn media_type(path: &str) -> Option<&'static str> {
    let extension = std::path::Path::new(path)
        .extension()?
        .to_str()?
        .to_ascii_lowercase();
    Some(match extension.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "mkv" => "video/x-matroska",
        "mov" => "video/quicktime",
        "ogv" => "video/ogg",
        _ => return None,
    })
}

/// When the next chunk may leave: the time the chunks served so far take at [`RATE`].
static PACE: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);

/// How long a chunk of `bytes` waits before it leaves, the chunks before it taking their time;
/// none, and nothing reserved, when that is more than [`MOST_WAIT`].
fn wait_for(
    bytes: u64,
    now: std::time::Instant,
    next: &mut Option<std::time::Instant>,
) -> Option<std::time::Duration> {
    let start = next.filter(|next| *next > now).unwrap_or(now);
    if start - now > MOST_WAIT {
        return None;
    }
    *next = Some(start + std::time::Duration::from_secs_f64(bytes as f64 / RATE as f64));
    Some(start - now)
}

/// `agent.file`: a chunk of a picture or a video `agent` showed, named by the number of the event
/// that said it (`docs/remote.md`, "A file an agent showed"). Only that file, as it was when it
/// was shown: the path is never the asker's, the file is opened without following a link and must
/// still be the very path recorded, a regular file with no execute bit.
pub async fn serve_file(
    daemon: &Arc<Daemon>,
    asked: flottille_core::protocol::AgentFile,
) -> Result<Value, crate::projects::Failure> {
    use crate::projects::Failure;
    let agent = asked.agent.clone();
    let page = (asked.offset, asked.length.unwrap_or(CHUNK).min(CHUNK));
    let shown = match (asked.shown, asked.name.clone()) {
        (Some(shown), None) => shown,
        // A file the user attached to one of the agent's messages (#2132), by the name the
        // daemon gave it: it is in the agent's own folder, which no agent writes in.
        (None, Some(name)) => return serve_attached(daemon, &agent, &name, page).await,
        _ => {
            return Err(Failure::new(
                "invalid-params",
                "a file is named by `shown` or by `name`, one of them",
            ));
        }
    };
    let none = || {
        Failure::new(
            "not-found",
            format!("{agent} showed no file as {shown}: only a file a session showed is served"),
        )
    };
    let event = daemon
        .read(|store| store.agent_events(&agent, shown.saturating_sub(1), 1))
        .map_err(|error| Failure::new("internal", error.to_string()))?
        .into_iter()
        .next()
        .filter(|event| {
            event.seq == shown
                && [
                    LINK_SHOWN,
                    PICTURE_SHOWN,
                    PATH_SHOWN,
                    SHOWN_ELSEWHERE,
                    crate::bot_proofs::KEPT,
                ]
                .contains(&event.name.as_str())
                && event.data["kind"] == "file"
        })
        .ok_or_else(none)?;
    // The proof of a bot's task is a copy kept in the bot's own folder, as an attached file is.
    if event.name == crate::bot_proofs::KEPT {
        let name = event.data["name"].as_str().ok_or_else(none)?;
        return serve_attached(daemon, &agent, name, page).await;
    }
    // A file of another machine is served by it, by what it kept of it.
    if event.data["there"].is_object() {
        return crate::across::file_there(daemon, &agent, &event.data["there"], &asked).await;
    }
    let target = event.data["target"].as_str().ok_or_else(none)?.to_owned();
    let shown_as = event.data["shown"].as_str().unwrap_or_default().to_owned();
    // A file shown by `show_link` or written in a message is a document of any kind, opened as it
    // is; a picture written in a message is a picture.
    let mime = match media_type(&target) {
        Some(mime) => mime,
        None if event.name != PICTURE_SHOWN => "application/octet-stream",
        None => {
            return Err(Failure::refused(format!(
                "{target} is no picture: only a picture is served for a picture of a message"
            )));
        }
    };
    let key = (agent, shown);
    let first = !SERVED.lock().unwrap().contains(&key);
    let own = own_folders(daemon);
    let (asked_of, copy) = (daemon.clone(), key.clone());
    let masked = event.data["masked"].is_string();
    let served = serve(target, mime, page, move |target| {
        // Once per file: what this machine never sends is decided before its first chunk.
        if first {
            never_served(&own, target, &shown_as)?;
        }
        match event.data["masked"].as_str() {
            Some(project) => masked_chunk(&copy, page, || {
                masked_whole(&asked_of, &asked.agent, project, &event.data)
            }),
            None => read_chunk(target, page.0, page.1),
        }
    })
    .await?;
    // Its last chunk is served: nothing more is asked of it.
    if masked && page.0.saturating_add(page.1) >= served["size"].as_u64().unwrap_or(0) {
        MASKED.lock().unwrap().retain(|(copy, _)| *copy != key);
    }
    SERVED.lock().unwrap().insert(key);
    Ok(served)
}

/// A file masked whole, by the session and the event that name it.
type MaskedCopy = ((String, u64), Arc<Vec<u8>>);

/// The masked files being copied by another machine, in memory only: every chunk of a copy is of
/// the one text masked at its first.
static MASKED: std::sync::Mutex<Vec<MaskedCopy>> = std::sync::Mutex::new(Vec::new());
/// The most of them held at once: another copy waits, as when the machine is busy.
const MOST_MASKED: usize = 2;
/// How long one is held at most, its copy ended or not.
const MASKED_HELD: std::time::Duration = std::time::Duration::from_secs(120);
/// What a chunk after the first is refused with once its text is no longer held.
const GONE: &str = "its masked text is no longer held: copy it again from its start";

/// A chunk of the file `key` names, which `mask` gives masked, and its size: masked at the first
/// chunk and held for the others.
fn masked_chunk(
    key: &(String, u64),
    (offset, length): (u64, u64),
    mask: impl FnOnce() -> Result<Vec<u8>, String>,
) -> Result<(u64, Vec<u8>), String> {
    let held = MASKED
        .lock()
        .unwrap()
        .iter()
        .find(|(copy, _)| copy == key)
        .map(|(_, bytes)| bytes.clone());
    let bytes = match held {
        Some(bytes) => bytes,
        None if offset > 0 => return Err(format!("refused: {GONE}")),
        None => {
            let bytes = Arc::new(mask()?);
            if bytes.len() as u64 > length {
                hold(key, &bytes)?;
            }
            bytes
        }
    };
    let size = bytes.len() as u64;
    let from = offset.min(size);
    let to = from.saturating_add(length).min(size);
    Ok((size, bytes[from as usize..to as usize].to_vec()))
}

/// Holds `bytes` for the next chunks of `key`, [`MASKED_HELD`] at most.
fn hold(key: &(String, u64), bytes: &Arc<Vec<u8>>) -> Result<(), String> {
    let mut copies = MASKED.lock().unwrap();
    copies.retain(|(copy, _)| copy != key);
    if copies.len() >= MOST_MASKED {
        return Err(BUSY.to_owned());
    }
    copies.push((key.clone(), bytes.clone()));
    let held = Arc::downgrade(bytes);
    tokio::runtime::Handle::current().spawn(async move {
        tokio::time::sleep(MASKED_HELD).await;
        MASKED
            .lock()
            .unwrap()
            .retain(|(_, bytes)| !std::ptr::eq(Arc::as_ptr(bytes), held.as_ptr()));
    });
    Ok(())
}

/// The file `shown` says, masked whole as a read of `agent`, a stand-in, in `project` is: a value
/// cut by the end of a chunk would not be.
fn masked_whole(
    daemon: &Daemon,
    agent: &str,
    project: &str,
    shown: &Value,
) -> Result<Vec<u8>, String> {
    let most = flottille_core::protocol::attached::MAX_FILE_BYTES as u64;
    let target = shown["target"].as_str().unwrap_or_default();
    let (size, bytes) = read_chunk(target, 0, most)?;
    if size > most {
        return Err(format!("refused: {target} is over {} MiB", most >> 20));
    }
    let record = daemon
        .read(|store| store.agent(agent))
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("there is no agent {agent}"))?;
    let project =
        crate::projects::load_project(daemon, project).map_err(|failure| failure.message)?;
    let grant = Grant {
        place: Place::main(&project, project.folder.clone()),
        ..crate::mcp::grant_of(daemon, &record)?
    };
    Ok(crate::bot_proofs::masked(daemon, &grant, shown, bytes))
}

/// A chunk of the file the daemon keeps in the folder of `agent` under `name`.
async fn serve_attached(
    daemon: &Daemon,
    agent: &str,
    name: &str,
    page: (u64, u64),
) -> Result<Value, crate::projects::Failure> {
    let none = || {
        crate::projects::Failure::new("not-found", format!("{agent} has no attached file {name}"))
    };
    if !flottille_core::protocol::attached::is_file_name(name) {
        return Err(none());
    }
    let folder = std::fs::canonicalize(daemon.paths.images(agent)).map_err(|_| none())?;
    let path = folder.join(name);
    if std::fs::symlink_metadata(&path).is_err() {
        return Err(none());
    }
    let target = path.to_string_lossy().into_owned();
    serve(target, "application/octet-stream", page, move |target| {
        read_chunk(target, page.0, page.1)
    })
    .await
}

/// What an asker is refused with while the machine serves all it takes: it asks again.
const BUSY: &str =
    "busy: this machine is serving as many files as it takes at once; ask again in a moment";

/// The chunk `read` gives of the file at `target`, with the file's size, once this machine has room
/// and time for it.
async fn serve(
    target: String,
    mime: &str,
    (offset, _): (u64, u64),
    read: impl FnOnce(&str) -> Result<(u64, Vec<u8>), String> + Send + 'static,
) -> Result<Value, crate::projects::Failure> {
    use crate::projects::Failure;
    let busy = || Failure::refused(BUSY);
    let _held = InFlight::enter().ok_or_else(busy)?;
    let (size, bytes) = crate::timings::spawn_blocking(move || read(&target))
        .await
        .map_err(|error| Failure::new("internal", error.to_string()))?
        .map_err(Failure::refused)?;
    let wait = wait_for(
        bytes.len() as u64,
        std::time::Instant::now(),
        &mut PACE.lock().unwrap(),
    )
    .ok_or_else(busy)?;
    tokio::time::sleep(wait).await;
    use base64::Engine as _;
    Ok(json!({"mime": mime, "size": size, "offset": offset,
        "data": base64::engine::general_purpose::STANDARD.encode(&bytes)}))
}

/// The files this machine checked for `agent.file` and serves, by session and event: each is
/// checked once (`never_served`), before its first chunk.
static SERVED: std::sync::Mutex<std::collections::BTreeSet<(String, u64)>> =
    std::sync::Mutex::new(std::collections::BTreeSet::new());

/// Why the file at `target` is never sent to another device, whatever event showed it, checked
/// where its path leads now: a file of secrets or of a repository's own folder (`.env`, `.git`),
/// kept on its machine, and what a read refuses in every mode (a login, Flottille's keys,
/// `gate::forbidden`). It needs no session: a finished one whose workspace is gone still serves
/// the files it showed elsewhere.
fn never_served(own: &[PathBuf], target: &str, shown: &str) -> Result<(), String> {
    if kept_back(Path::new(shown)) || kept_back(Path::new(target)) {
        return Err(format!(
            "refused: {target} is kept on its machine: it holds secrets, or is a repository's own"
        ));
    }
    let home = flottille_core::place::home();
    let everywhere = Place {
        project: String::new(),
        workspace: None,
        root: PathBuf::from("/"),
        repositories: Vec::new(),
        branch: String::new(),
        variables: Default::default(),
        home: home.clone(),
    };
    let resolved = everywhere.at(Path::new(target));
    match crate::gate::forbidden(own, home.as_deref(), &resolved, false) {
        Some(why) => Err(why),
        None => Ok(()),
    }
}

/// At most `length` bytes of the file at `target` from `offset`, and its size; why not, otherwise.
fn read_chunk(target: &str, offset: u64, length: u64) -> Result<(u64, Vec<u8>), String> {
    use std::io::{Read as _, Seek as _};
    let refused = |why: &str| format!("refused: {target} is not served: {why}");
    // A document edited since it was shown is sent as it is now; a link, a program or a folder
    // put in its place is not.
    let file = shown::open_document(std::path::Path::new(target)).map_err(|why| refused(&why))?;
    // A folder of the path made a link since it was shown leads elsewhere: the file opened must
    // be at the very path recorded.
    #[cfg(target_os = "linux")]
    {
        use std::os::fd::AsRawFd as _;
        let opened = std::fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd()))
            .map_err(|_| refused("where it leads cannot be read"))?;
        if opened != std::path::Path::new(target) {
            return Err(refused("it is no longer the file shown"));
        }
    }
    let meta = file.metadata().map_err(|_| refused("it cannot be read"))?;
    // A hard link in the place to a file outside it has its real path in the place: another name
    // of it may lead out of the place.
    {
        use std::os::unix::fs::MetadataExt as _;
        if meta.nlink() > 1 {
            return Err(refused(
                "it is a hard link: another name may lead out of the place",
            ));
        }
    }
    let size = meta.len();
    if size > MOST_SERVED {
        return Err(refused("it is larger than 2 GiB"));
    }
    let mut file = file;
    if offset >= size {
        return Ok((size, Vec::new()));
    }
    file.seek(std::io::SeekFrom::Start(offset))
        .map_err(|_| refused("it cannot be read"))?;
    let mut bytes = Vec::new();
    file.take(length)
        .read_to_end(&mut bytes)
        .map_err(|_| refused("it cannot be read"))?;
    Ok((size, bytes))
}

#[cfg(test)]
mod served {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn chunks_leave_at_the_rate_whoever_asks() {
        let now = Instant::now();
        let mut next = None;
        assert_eq!(wait_for(RATE, now, &mut next), Some(Duration::ZERO));
        // A second chunk asked at once waits for the first one's second.
        assert_eq!(
            wait_for(RATE / 2, now, &mut next),
            Some(Duration::from_secs(1))
        );
        // Once the time has passed, nothing waits.
        assert_eq!(
            wait_for(1, now + Duration::from_secs(5), &mut next),
            Some(Duration::ZERO)
        );
    }

    #[test]
    fn a_chunk_that_would_wait_long_is_refused_and_reserves_nothing() {
        let now = Instant::now();
        let mut next = None;
        assert!(wait_for(RATE * 4, now, &mut next).is_some());
        let reserved = next;
        // The machine is booked for four seconds: nothing more is taken in, and nothing is booked.
        assert_eq!(wait_for(RATE, now, &mut next), None);
        assert_eq!(next, reserved);
    }

    #[test]
    fn only_a_picture_or_a_video_is_served() {
        assert_eq!(media_type("/w/shot.PNG"), Some("image/png"));
        assert_eq!(media_type("/w/clip.mp4"), Some("video/mp4"));
        assert_eq!(media_type("/w/notes.md"), None);
        assert_eq!(media_type("/w/clip.mp4.sh"), None);
    }
}

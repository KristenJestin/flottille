//! `web {action: "show_link"}`: an agent hands the user a link (`docs/tools.md`, "Showing a link").
//! The daemon opens nothing: it checks the link and says it in an event, `agent.link_shown`, and
//! the window offers the user an Open button (`docs/events.md`). A picture the agent writes in its
//! message is checked as a file shown is, and said in an event of its own.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use flottille_core::{secrets, shown};
use serde::Deserialize;
use serde_json::{Value, json};
use url::Url;

use crate::daemon::Daemon;
use crate::gate::Verdict;
use crate::mcp::{Grant, Outcome, arguments};
use crate::place::Place;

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
    title: Option<String>,
}

/// Whether a call of `web` is this action.
pub fn is(args: &Value) -> bool {
    args["action"] == ACTION
}

/// What is shown, checked: an address or a file of the agent's place.
enum Link {
    Url {
        url: Url,
        host: String,
    },
    File {
        real: PathBuf,
        shown: String,
        /// The device and inode of the file checked, read from the handle the checks were made on.
        identity: Option<(u64, u64)>,
    },
}

fn refuse(why: impl std::fmt::Display) -> String {
    format!("refused: {why}; nothing was shown")
}

/// The link and its title, or the refusal saying why and what to give instead.
fn asked(place: &Place, args: &Value) -> Result<(Link, Option<String>), String> {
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
    let link = match (args.url, args.path) {
        (Some(url), None) => address(&url)?,
        (None, Some(path)) => file(place, &path)?,
        _ => {
            return Err(refuse(
                "web show_link takes a url (http or https) or a path of your place, one of them",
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

/// A file of the place that may be shown, where it really leads, as it is said, and the file
/// opened on the checks (no link followed), or why not: what `show_link` and a picture written in
/// a message both check. What is recorded of it is read from that handle, never from the path
/// again.
fn of_place(place: &Place, named: &str) -> Result<(PathBuf, String, std::fs::File), Unshown> {
    let resolved = place.resolve(&place.root, named);
    if !resolved.inside || resolved.unfollowed.is_some() {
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

/// The device and inode of an opened file, which tell it from another at the same path.
fn identity_of(file: &std::fs::File) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt as _;
    let meta = file.metadata().ok()?;
    Some((meta.dev(), meta.ino()))
}

fn file(place: &Place, named: &str) -> Result<Link, String> {
    match of_place(place, named) {
        Ok((real, shown, file)) => Ok(Link::File {
            real,
            shown,
            identity: identity_of(&file),
        }),
        Err(Unshown::Outside(why)) => Err(refuse(format!(
            "{why}: show_link shows a file of your own workspace or checkout, where it really \
             leads once links and .. are followed"
        ))),
        Err(Unshown::NoDocument(why)) => Err(refuse(format!(
            "{why}; show_link shows a document, never a program"
        ))),
    }
}

/// The gate's verdict: it changes nothing, so a link that holds passes in every mode.
pub fn verdict(place: &Place, args: &Value) -> Verdict {
    match asked(place, args) {
        Ok(_) => Verdict::Allow,
        Err(why) => Verdict::Deny(why),
    }
}

/// Says the link in an event; the user opens it, or not.
pub fn show(daemon: &Arc<Daemon>, grant: &Grant, args: Value) -> Outcome {
    let (link, title) = match asked(&grant.place, &args) {
        Ok(asked) => asked,
        Err(why) => return Outcome::Refused(why),
    };
    let env = std::env::vars_os().collect();
    let title = title.map(|title| secrets::mask_also(&title, &env, &grant.place.secret_values()));
    let (named, data) = match &link {
        Link::Url { url, host } => (
            title.clone().unwrap_or_else(|| host.clone()),
            json!({"agent": grant.agent, "kind": "url", "target": url.as_str(),
                "title": title, "host": host}),
        ),
        Link::File {
            real,
            shown,
            identity,
        } => {
            // What a machine serving it later tells the file shown from another at the same path.
            let (dev, ino) = identity.unzip();
            (
                title.clone().unwrap_or_else(|| shown.clone()),
                json!({"agent": grant.agent, "kind": "file", "target": real, "title": title,
                    "host": null, "shown": shown, "dev": dev, "ino": ino}),
            )
        }
    };
    let said = daemon.write(|store| {
        let event = store.append_agent_event(&grant.agent, "agent.link_shown", data, false)?;
        Ok(((), event))
    });
    match said {
        Ok(()) => Outcome::Done(format!(
            "Shown to the user: {named}. They open it with a click; nothing opened by itself."
        )),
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
    let place = daemon
        .read(|store| store.agent(agent))
        .ok()
        .flatten()
        .ok_or_else(|| "the session is gone".to_owned())
        .and_then(|agent| crate::mcp::grant_of(daemon, &agent))
        .map(|grant| grant.place);
    let file_of = |data: &Value| data["dev"].as_u64().zip(data["ino"].as_u64());
    let mut said: Vec<Value> = Vec::new();
    let mut beyond = Vec::new();
    for (n, (src, alt)) in written.into_iter().enumerate() {
        if n >= MOST_PICTURES {
            beyond.push(src);
            continue;
        }
        let mut data = match &place {
            Ok(place) => picture(place, &src),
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

/// A picture of the place named `src`: where it is, its size and its pixels, or why it is not
/// shown.
fn picture(place: &Place, src: &str) -> Value {
    match picture_of(place, src) {
        Ok(found) => found,
        Err(why) => json!({"refused": why}),
    }
}

fn picture_of(place: &Place, src: &str) -> Result<Value, String> {
    use std::io::Read as _;
    if Url::parse(src).is_ok() || src.starts_with("//") {
        return Err(format!(
            "{src} is an address, and an address is never fetched: a picture of the message is a \
             file of your place"
        ));
    }
    let (real, shown, file) = of_place(place, src).map_err(|why| match why {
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
/// (`docs/tools.md`, "A path in the message"): each path that leads to a file or a folder of the
/// session's place (its own folder, the project's folder, any workspace of the project), checked
/// as a file shown is, is said once with every way it was written. A path that leads nowhere, or
/// out of the place, is not said: it stays text. It reads the disk: run it off the async workers.
pub fn paths(daemon: &Daemon, agent: &str, text: &str) -> Vec<Value> {
    let written = flottille_core::written_paths::written(text);
    if written.is_empty() {
        return Vec::new();
    }
    let Some((place, roots)) = roots_of(daemon, agent) else {
        return Vec::new();
    };
    let file_of = |data: &Value| data["dev"].as_u64().zip(data["ino"].as_u64());
    let mut said: Vec<Value> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for path in written {
        if !seen.insert(path.source.clone()) {
            continue;
        }
        if seen.len() > MOST_PATHS {
            break;
        }
        let Some(mut data) = path_of(&place, &roots, &path.path) else {
            continue;
        };
        // The same file written another way (`/w/a.html`, `file:///w/a.html`) is one path.
        if let Some(id) = file_of(&data)
            && let Some(same) = said.iter_mut().find(|other| file_of(other) == Some(id))
        {
            if let Some(sources) = same["sources"].as_array_mut() {
                sources.push(path.source.into());
            }
            continue;
        }
        data["src"] = path.source.clone().into();
        data["sources"] = json!([path.source]);
        data["line"] = path.line.into();
        said.push(data);
    }
    said
}

/// The session's place, and the folders a path written in its message may lead into: its own
/// folder, the project's, and each workspace of the project.
fn roots_of(daemon: &Daemon, agent: &str) -> Option<(Place, Vec<PathBuf>)> {
    let agent = daemon.read(|store| store.agent(agent)).ok().flatten()?;
    let place = crate::mcp::grant_of(daemon, &agent).ok()?.place;
    let mut roots = vec![place.root.clone()];
    if let Ok(project) = crate::projects::load_project(daemon, &agent.project) {
        roots.push(project.folder.clone());
    }
    let workspaces = daemon
        .read(|store| store.workspaces(Some(&agent.project)))
        .unwrap_or_default();
    roots.extend(workspaces.into_iter().map(|workspace| workspace.folder));
    roots.dedup();
    Some((place, roots))
}

/// The file or the folder `named` leads to inside one of `roots`, checked as a file shown is (no
/// link followed out of it, a document, never a program), or nothing.
fn path_of(place: &Place, roots: &[PathBuf], named: &str) -> Option<Value> {
    use std::os::unix::fs::MetadataExt as _;
    roots.iter().find_map(|root| {
        let within = Place {
            root: root.clone(),
            ..place.clone()
        };
        let resolved = within.resolve(root, named);
        if !resolved.inside || resolved.unfollowed.is_some() {
            return None;
        }
        // A file of secrets, or anything of a repository's own folder, is never offered: as
        // written, and where it really leads.
        let written = resolved
            .written
            .strip_prefix(root)
            .unwrap_or(&resolved.written);
        if kept_back(written) || kept_back(Path::new(&resolved.shown)) {
            return None;
        }
        let meta = std::fs::symlink_metadata(&resolved.path).ok()?;
        let kind = if meta.is_dir() {
            "folder"
        } else {
            let file = shown::open_document(&resolved.path).ok()?;
            let meta = file.metadata().ok()?;
            return Some(json!({"kind": "file", "target": resolved.path,
                "shown": resolved.shown, "dev": meta.dev(), "ino": meta.ino(),
                "size": meta.len()}));
        };
        Some(
            json!({"kind": kind, "target": resolved.path, "shown": resolved.shown,
            "dev": meta.dev(), "ino": meta.ino()}),
        )
    })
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
    let agent = asked.agent;
    let page = (asked.offset, asked.length.unwrap_or(CHUNK).min(CHUNK));
    let shown = match (asked.shown, asked.name) {
        (Some(shown), None) => shown,
        // A file the user attached to one of the agent's messages (#2132), by the name the
        // daemon gave it: it is in the agent's own folder, which no agent writes in.
        (None, Some(name)) => {
            let none = || Failure::new("not-found", format!("{agent} has no attached file {name}"));
            if !flottille_core::protocol::attached::is_file_name(&name) {
                return Err(none());
            }
            let folder = std::fs::canonicalize(daemon.paths.images(&agent)).map_err(|_| none())?;
            let path = folder.join(&name);
            let identity = {
                use std::os::unix::fs::MetadataExt as _;
                let meta = std::fs::symlink_metadata(&path).map_err(|_| none())?;
                Some((meta.dev(), meta.ino()))
            };
            let target = path.to_string_lossy().into_owned();
            return serve(target, identity, "application/octet-stream", page).await;
        }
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
                && ["agent.link_shown", PICTURE_SHOWN, PATH_SHOWN].contains(&event.name.as_str())
                && event.data["kind"] == "file"
        })
        .ok_or_else(none)?;
    let target = event.data["target"].as_str().ok_or_else(none)?.to_owned();
    let shown_as = event.data["shown"].as_str().unwrap_or_default();
    if event.name == PATH_SHOWN && (kept_back(Path::new(shown_as)) || kept_back(Path::new(&target)))
    {
        return Err(Failure::refused(format!(
            "{target} is a file of secrets or of a repository's own folder, which is never served"
        )));
    }
    // A path written in a message names a document of any kind, opened as it is.
    let mime = match media_type(&target) {
        Some(mime) => mime,
        None if event.name == PATH_SHOWN => "application/octet-stream",
        None => {
            return Err(Failure::refused(format!(
                "{target} is no picture or video: only a picture or a video a session showed, \
                 or a file of its place written in its message, is served"
            )));
        }
    };
    let identity = event.data["dev"].as_u64().zip(event.data["ino"].as_u64());
    serve(target, identity, mime, page).await
}

/// A chunk of the file at `target`, once this machine has room and time for it.
async fn serve(
    target: String,
    identity: Option<(u64, u64)>,
    mime: &str,
    (offset, length): (u64, u64),
) -> Result<Value, crate::projects::Failure> {
    use crate::projects::Failure;
    let busy = || {
        Failure::refused(
            "busy: this machine is serving as many files as it takes at once; ask again in a moment",
        )
    };
    let _held = InFlight::enter().ok_or_else(busy)?;
    let read =
        crate::timings::spawn_blocking(move || read_chunk(&target, identity, offset, length))
            .await
            .map_err(|error| Failure::new("internal", error.to_string()))?
            .map_err(Failure::refused)?;
    let (size, bytes) = read;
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

/// At most `length` bytes of the file at `target` from `offset`, and its size; why not, otherwise.
fn read_chunk(
    target: &str,
    identity: Option<(u64, u64)>,
    offset: u64,
    length: u64,
) -> Result<(u64, Vec<u8>), String> {
    use std::io::{Read as _, Seek as _};
    let refused = |why: &str| format!("refused: {target} is not served: {why}");
    let file = shown::open_document(std::path::Path::new(target)).map_err(|why| refused(&why))?;
    // A folder of the path made a link since it was shown leads elsewhere: the file opened must
    // be the very one recorded.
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
    // A hard link in the place to a file outside it has its real path in the place: it is the
    // file shown, and nothing else, that is served, and a file with another name is not one.
    {
        use std::os::unix::fs::MetadataExt as _;
        if identity != Some((meta.dev(), meta.ino())) {
            return Err(refused("it is no longer the file shown"));
        }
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

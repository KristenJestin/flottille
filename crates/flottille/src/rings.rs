//! What rings (#1002, #1003, `docs/design.md`, §11): each new notification of the centre whose
//! settings say it rings (`notification_settings.rs`) plays its sound, and is told either to the window, which draws it as a toast, or
//! to the desktop, as a system notification of its own. Never both, and nothing at all for the
//! session whose page is open in the focused window, on this machine or another of the user's: it
//! is in sight.
//!
//! The daemon does it, so that it works with the window closed. The window tells its presence
//! (`presence.set`, `presence.rs`): focused or not, and the session it shows. A notification that
//! is answered or read elsewhere (`notifications.changed`) is withdrawn from the desktop.
//!
//! The keeper of the centre (`notifications.rs`) makes the rows; this follows the rows, from the
//! last one at the daemon's start (what waited before is not rung again), so that a notification
//! is rung once whatever the number of events that tell of it.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use flottille_core::notification::{self, Notification};
use flottille_core::notification_settings::{
    DEFAULT_SOUND, DESKTOP_SOUND, Level, NO_SOUND, sound_for,
};
use flottille_core::secrets;
use flottille_protocol::Event;
use flottille_window::instance::{self, Taken};
use serde_json::{Value, json};
use tokio::sync::{broadcast, watch};

use crate::daemon::Daemon;
use flottille_core::notification_settings::Settings;

use crate::sounds::Sounds;
use crate::system_notifications::{Desktop, Heard, Hears, Outgoing, Shown};

/// Whether the user's settings say a notification of this kind in this project rings, quiet hours
/// and Do not disturb aside: the one place #1003's choices plug in.
fn rings(settings: &Settings, notification: &Notification) -> bool {
    settings.level(&notification.kind, notification.project.as_deref()) == Level::Ring
}

/// A notification of the centre the desktop shows.
struct Showing {
    notification: u64,
    /// The request's number, for a request: what Deny answers, and Allow when it was offered.
    request: Option<u64>,
    /// Whether Allow was offered: the notification said the whole call.
    allows: bool,
    /// The words of the request it said: what its Allow is to.
    words: Option<String>,
    session: Option<String>,
    /// An incident's page, which the default action opens.
    link: Option<String>,
}

/// What rings, and what it rang.
pub struct Rings {
    desktop: Desktop,
    sounds: Sounds,
    /// By the server that shows each and its number there.
    shown: Mutex<HashMap<Shown, Showing>>,
    /// One change of the settings at a time (`notification_settings.rs`).
    settings: Mutex<()>,
}

impl Rings {
    pub fn new(paths: &flottille_core::paths::Paths) -> Rings {
        Rings {
            desktop: Desktop::new(),
            sounds: Sounds::open(paths),
            shown: Mutex::new(HashMap::new()),
            settings: Mutex::new(()),
        }
    }

    pub fn settings_lock(&self) -> &Mutex<()> {
        &self.settings
    }

    /// What `notifications.status` says: whether the desktop shows Flottille's notifications.
    pub fn desktop(&self) -> Value {
        let why = self.desktop.why_not();
        json!({"shows": why.is_none(), "why": why, "sound": self.sounds.why_not()})
    }

    /// Whether the desktop has a sound of its own to play.
    pub fn desktop_sounds(&self) -> bool {
        self.desktop.sounds()
    }

    fn shown_as(&self, notification: u64) -> Option<Shown> {
        let shown = self.shown.lock().unwrap();
        shown
            .iter()
            .find(|(_, one)| one.notification == notification)
            .map(|(shown, _)| shown.clone())
    }
}

/// What is done with what the desktop tells back.
fn hears_of(daemon: &Arc<Daemon>) -> Hears {
    let daemon = daemon.clone();
    Arc::new(move |heard| on_heard(&daemon, heard))
}

/// Follows the centre until the daemon stops, from the notification numbered `from`.
pub async fn run(
    daemon: Arc<Daemon>,
    mut live: broadcast::Receiver<Event>,
    mut from: u64,
    mut stopping: watch::Receiver<bool>,
) {
    let hears = hears_of(&daemon);
    // Said at the start when the desktop shows nothing, and kept for Settings.
    daemon.rings.desktop.connect(&hears).await;
    loop {
        let wakes = tokio::select! {
            received = live.recv() => match received {
                Ok(event) => event.name == "notifications.changed",
                // Events were missed: the store has the rows.
                Err(broadcast::error::RecvError::Lagged(_)) => true,
                Err(broadcast::error::RecvError::Closed) => return,
            },
            _ = async { let _ = stopping.wait_for(|stopping| *stopping).await; } => return,
        };
        if wakes {
            follow(&daemon, &hears, &mut from).await;
        }
    }
}

/// Rings the rows that came after `from`, and withdraws those shown that were answered or read.
async fn follow(daemon: &Arc<Daemon>, hears: &Hears, from: &mut u64) {
    let open: Vec<u64> = {
        let shown = daemon.rings.shown.lock().unwrap();
        shown.values().map(|one| one.notification).collect()
    };
    let read = daemon.read(|store| {
        Ok((
            store.notifications_since(*from, 100)?,
            store.notifications_of(&open)?,
        ))
    });
    let Ok((new, kept)) = read else {
        return;
    };
    for (notification, source) in new {
        *from = (*from).max(notification.id);
        // Answered before it rang: nothing to tell.
        if notification.resolved || notification.read_at.is_some() {
            continue;
        }
        ring(daemon, hears, &notification, &source).await;
    }
    for (notification, _) in kept {
        if notification.resolved || notification.read_at.is_some() {
            withdraw(daemon, notification.id).await;
        }
    }
}

/// A notification that is new: its sound, and then the window's or the desktop's.
async fn ring(daemon: &Arc<Daemon>, hears: &Hears, notification: &Notification, source: &str) {
    let settings = crate::notification_settings::load(&daemon.paths);
    if !rings(&settings, notification) {
        return;
    }
    // The session whose page is open in a focused window is in sight: it rings nothing.
    if notification
        .session
        .as_deref()
        .is_some_and(|session| crate::presence::in_sight(daemon, session))
    {
        return;
    }
    let focused = daemon.presence.focused();
    // Inside the quiet hours, or with Do not disturb on, it waits in the centre and is counted:
    // the first ring after them says how many.
    if crate::notification_settings::muted(&settings) {
        // Kept in the store: the next ring says it, whether the daemon restarted meanwhile.
        let _ = daemon.read(|store| store.hold_notification());
        return;
    }
    let waited = daemon
        .read(|store| store.take_held_notifications())
        .unwrap_or(0);
    let sound = settings.sound_of(&notification.kind);
    // The desktop's own sound comes with its notification: with a window focused there is none,
    // and Flottille's default stands in for its kind, as where the desktop plays no sound.
    let desktop_s =
        sound == Some(DESKTOP_SOUND) && focused.is_empty() && daemon.rings.desktop_sounds();
    if let Some(sound) = sound
        && !desktop_s
    {
        play(daemon, sound, &notification.kind, settings.volume());
    }
    // One at a time, as Flottille's: one that rings while a sound plays has none.
    let hinted = desktop_s && daemon.rings.sounds.desktop_plays();
    let request = request_of(source);
    let whole = request.and_then(|number| whole_of(daemon, number));
    if !focused.is_empty() {
        let _ = daemon.emit(
            "notification.rang",
            json!({
                "id": notification.id,
                "in": "window",
                "kind": notification.kind,
                "session": notification.session,
                "project": notification.project,
                "workspace": notification.workspace,
                "title": title_of(daemon, notification),
                "excerpt": notification.excerpt,
                "needs_you": notification.needs_you,
                "request": request,
                "whole": whole.as_ref().map(|whole| &whole.text),
                "words": whole.as_ref().map(|whole| &whole.words),
                "waited": waited,
            }),
        );
        return;
    }
    let shown = to_the_desktop(daemon, hears, notification, request, whole, waited, hinted).await;
    // The desktop left meanwhile: the sound still tells the user.
    if hinted && !shown {
        daemon.rings.sounds.desktop_did_not();
        play(daemon, DESKTOP_SOUND, &notification.kind, settings.volume());
    }
}

/// Plays a sound for a notification of `kind`, which nothing waits for; the desktop's own is the
/// default here, and a family its sound for the kind.
fn play(daemon: &Arc<Daemon>, sound: &str, kind: &str, volume: f32) {
    let sound = match sound {
        DESKTOP_SOUND => DEFAULT_SOUND,
        sound => sound,
    };
    let sound = sound_for(sound, kind).to_owned();
    let daemon = daemon.clone();
    tokio::spawn(async move { daemon.rings.sounds.play(&sound, volume).await });
}

/// The sound the user just chose for `kind` (empty for every kind: a family's notification), heard
/// once at the volume set: what they asked for now is not muted by the quiet hours nor Do not
/// disturb. The desktop's is heard with a notification of its own, which it does not keep.
pub fn preview(daemon: &Arc<Daemon>, sound: &str, kind: &str, volume: f32) {
    if sound == NO_SOUND || volume <= 0.0 {
        return;
    }
    if sound != DESKTOP_SOUND || !daemon.rings.desktop_sounds() {
        play(daemon, sound, kind, volume);
        return;
    }
    if !daemon.rings.sounds.desktop_plays() {
        return;
    }
    let (daemon, kind) = (daemon.clone(), kind.to_owned());
    tokio::spawn(async move {
        let outgoing = Outgoing {
            summary: "Flottille".into(),
            body: "This is the sound of your desktop.".into(),
            image: None,
            allows: false,
            denies: false,
            stays: false,
            sounds: true,
            passes: true,
        };
        let hears = hears_of(&daemon);
        let shown = daemon.rings.desktop.notify(&hears, &outgoing).await;
        if shown.is_none() {
            daemon.rings.sounds.desktop_did_not();
            play(&daemon, DESKTOP_SOUND, &kind, volume);
        }
    });
}

/// A notification told to the desktop. Allow is offered on what the notification says whole
/// alone, and never while a confined command may be what answers on the bus: where the kernel
/// gives it no private mount namespace, or the bus found at the start was replaced, a run could
/// own the server's name and click Allow on its own request (`docs/vault.md`, "The gaps").
/// `sounds` asks for the desktop's own sound. Answers whether the desktop shows it.
async fn to_the_desktop(
    daemon: &Arc<Daemon>,
    hears: &Hears,
    notification: &Notification,
    request: Option<u64>,
    whole: Option<Whole>,
    waited: usize,
    sounds: bool,
) -> bool {
    let allows = whole.is_some() && !bus_reachable_by_runs();
    let outgoing = match told_of(daemon, notification) {
        // A bot's message: its name, the start of what it said, its face.
        Some(told) => Outgoing {
            summary: told.name,
            body: waited_line(told.preview, waited),
            image: told.image,
            allows: false,
            denies: false,
            stays: false,
            sounds,
            passes: false,
        },
        None => Outgoing {
            summary: masked(&notification.title),
            body: waited_line(
                body_of(
                    daemon,
                    notification,
                    whole.as_ref().map(|whole| whole.text.as_str()),
                ),
                waited,
            ),
            image: None,
            allows,
            denies: request.is_some(),
            stays: notification.needs_you,
            sounds,
            passes: false,
        },
    };
    let Some(shown) = daemon.rings.desktop.notify(hears, &outgoing).await else {
        return false;
    };
    daemon.rings.shown.lock().unwrap().insert(
        shown,
        Showing {
            notification: notification.id,
            request,
            allows,
            words: whole.map(|whole| whole.words),
            session: notification.session.clone(),
            link: notification.link.clone(),
        },
    );
    true
}

/// What a notification is titled by where it rings: a bot's message by the bot's name, as the
/// desktop's and the window's toast both say it; any other by its own title.
fn title_of(daemon: &Arc<Daemon>, notification: &Notification) -> String {
    let bot = match (notification.kind.as_str(), notification.session.as_deref()) {
        ("told", Some(bot)) => daemon.read(|store| store.bot(bot)).ok().flatten(),
        _ => None,
    };
    bot.map_or_else(|| notification.title.clone(), |bot| bot.name)
}

/// What the desktop says of a bot's message: the bot's name, the start of its message, its face.
struct Told {
    name: String,
    preview: String,
    image: Option<std::path::PathBuf>,
}

/// A bot's message (`told`), as the desktop says it: `None` for any other notification, or one
/// whose bot or event is gone.
fn told_of(daemon: &Arc<Daemon>, notification: &Notification) -> Option<Told> {
    if notification.kind != "told" {
        return None;
    }
    let bot = notification.session.as_deref()?;
    let seq = notification.event?;
    let (bot, event) = daemon
        .read(|store| {
            Ok((
                store.bot(bot)?,
                store
                    .events_after(seq.saturating_sub(1), 1)?
                    .into_iter()
                    .find(|event| event.seq == seq),
            ))
        })
        .ok()?;
    let (bot, event) = (bot?, event?);
    let text = masked(event.data["text"].as_str().unwrap_or_default());
    Some(Told {
        image: face_of(daemon, &bot),
        name: bot.name,
        preview: notification::cut(&notification::preview(&text), notification::BODY),
    })
}

/// The side, in pixels, of the bot's face a notification shows.
const FACE_SIDE: u32 = 96;

/// The bot's face at rest, or its picture, as a file of the daemon's runtime folder the desktop
/// reads: `None` for a colour or an icon, which the desktop has no file of.
fn face_of(daemon: &Daemon, bot: &flottille_core::bot::Bot) -> Option<std::path::PathBuf> {
    use flottille_core::bot::Look;
    let bytes = match &bot.look {
        Look::Face {
            head,
            colour,
            mouth,
        } => flottille_window::face::Still::named(head, colour, "awake", FACE_SIDE, *mouth)
            .ok()?
            .png()
            .ok()?,
        Look::Picture(true) => daemon.read(|store| store.bot_picture(&bot.id)).ok()??,
        _ => return None,
    };
    let folder = daemon.paths.runtime.join("faces");
    std::fs::create_dir_all(&folder).ok()?;
    let file = folder.join(format!("{}.png", bot.id));
    std::fs::write(&file, bytes).ok()?;
    Some(file)
}

/// Whether a confined command may reach the session bus: the kernel gives no private mount
/// namespace, or what is at the bus's path is not what the daemon found at its start.
fn bus_reachable_by_runs() -> bool {
    crate::mounts::namespaces() == crate::mounts::Namespaces::Refused
        || crate::mounts::bus_replaced()
}

/// A request a notification says whole.
struct Whole {
    text: String,
    /// What names the words it says (`Request::words`).
    words: String,
}

/// The call of request `number` and its reasons, when they can be said whole
/// (`notification::whole`), masked with the daemon's secrets too.
fn whole_of(daemon: &Arc<Daemon>, number: u64) -> Option<Whole> {
    let request = daemon.read(|store| store.request(number)).ok().flatten()?;
    let text = flottille_core::notification::whole(&request)?;
    (masked(&text) == text).then(|| Whole {
        words: request.words(),
        text,
    })
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Unshown {
    id: u64,
}

/// `notifications.unshown {"id"}`: answered at once, the desktop told after.
pub fn unshown_asked(
    daemon: &Arc<Daemon>,
    params: Value,
) -> Result<Value, crate::projects::Failure> {
    let asked: Unshown = serde_json::from_value(params)
        .map_err(|error| crate::projects::Failure::new("invalid-params", error.to_string()))?;
    let daemon = daemon.clone();
    tokio::spawn(async move {
        if let Err(error) = unshown(&daemon, asked.id).await {
            eprintln!(
                "flottille daemon: notification {} not shown: {error}",
                asked.id
            );
        }
    });
    Ok(json!({}))
}

/// The window could not draw the toast of `notification` (it lost the focus before it came):
/// the desktop shows it instead, with no second sound (`notifications.unshown`).
pub async fn unshown(daemon: &Arc<Daemon>, notification: u64) -> flottille_core::Result<()> {
    let found = daemon.read(|store| store.notifications_of(&[notification]))?;
    let Some((notification, source)) = found.into_iter().next() else {
        return Ok(());
    };
    let settings = crate::notification_settings::load(&daemon.paths);
    // The settings may have changed since the window was told: what they hold now is not shown.
    if notification.resolved
        || notification.read_at.is_some()
        || !rings(&settings, &notification)
        || crate::notification_settings::muted(&settings)
        || daemon.rings.shown_as(notification.id).is_some()
    {
        return Ok(());
    }
    let hears = hears_of(daemon);
    let request = request_of(&source);
    let whole = request.and_then(|number| whole_of(daemon, number));
    to_the_desktop(daemon, &hears, &notification, request, whole, 0, false).await;
    Ok(())
}

/// The request a notification's `source` names (`request:3`).
fn request_of(source: &str) -> Option<u64> {
    source.strip_prefix("request:")?.parse().ok()
}

/// A text, masked with the daemon's secrets as every text an agent or the user gave is: what the
/// desktop is told, which its server may keep in a history, is never a secret.
fn masked(text: &str) -> String {
    let env: BTreeMap<_, _> = std::env::vars_os().collect();
    secrets::mask(text, &env)
}

/// What the first ring after the quiet hours says of what waited: `3 new while quiet`.
fn waited_line(body: String, waited: usize) -> String {
    match waited {
        0 => body,
        waited if body.is_empty() => format!("{waited} new while quiet"),
        waited => format!("{body}\n{waited} new while quiet"),
    }
}

/// The session and project, then the call whole when it is said so, else the excerpt.
fn body_of(daemon: &Arc<Daemon>, notification: &Notification, whole: Option<&str>) -> String {
    let session = notification
        .session
        .as_deref()
        .and_then(|id| daemon.read(|store| store.agent(id)).ok().flatten())
        .and_then(|agent| {
            agent
                .title
                .or(agent.brief)
                .map(|text| flottille_core::notification::first_line(&text))
        });
    // A part with no words says nothing: no lone ` · ` line.
    let place = [notification.project.clone(), session]
        .into_iter()
        .flatten()
        .filter(|part| !part.trim().is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    // An agent's text is said in plain words, as the window says it; a request's call as it is.
    let excerpt = notification::shown(&notification.kind, &notification.excerpt);
    let excerpt = match &notification.link {
        Some(link) => format!("{excerpt}\n{link}"),
        None => excerpt,
    };
    let said = whole.unwrap_or(&excerpt);
    let body = match (place.is_empty(), said.is_empty()) {
        (true, _) => said.to_owned(),
        (false, true) => place,
        (false, false) => format!("{place}\n{said}"),
    };
    masked(&body)
}

/// Takes a notification off the desktop: it was answered or read elsewhere.
async fn withdraw(daemon: &Arc<Daemon>, notification: u64) {
    let Some(shown) = daemon.rings.shown_as(notification) else {
        return;
    };
    daemon.rings.shown.lock().unwrap().remove(&shown);
    daemon.rings.desktop.close(&shown).await;
}

/// What the user does with a notification of the desktop. Only what the notification offered,
/// of the server that shows it, is done: Allow where it was offered, Deny on a request, Open.
fn on_heard(daemon: &Arc<Daemon>, heard: Heard) {
    match heard {
        Heard::Closed { server, number } => {
            daemon.rings.shown.lock().unwrap().remove(&(server, number));
        }
        Heard::Action {
            server,
            number,
            key,
        } => {
            let (request, allows, words, session, link) = {
                let shown = daemon.rings.shown.lock().unwrap();
                match shown.get(&(server, number)) {
                    Some(one) => (
                        one.request,
                        one.allows,
                        one.words.clone(),
                        one.session.clone(),
                        one.link.clone(),
                    ),
                    None => return,
                }
            };
            let daemon = daemon.clone();
            tokio::spawn(async move {
                let (method, number, asked) = match (key.as_str(), request, session) {
                    ("allow", Some(number), _) if allows => (
                        "approval.approve",
                        number,
                        json!({"number": number, "words": words}),
                    ),
                    ("deny", Some(number), _) => {
                        ("approval.deny", number, json!({"number": number}))
                    }
                    ("default", _, Some(session)) => {
                        // A bot's conversation is its page, never a session's.
                        let bot = crate::bots::is_bot(&daemon, &session);
                        // Off the runtime: a bot's page waits for the window's answer.
                        let opened = crate::timings::spawn_blocking(move || {
                            open_page(&daemon.paths, &session, bot)
                        });
                        if let Ok(Err(error)) = opened.await {
                            eprintln!("flottille daemon: the window cannot be started: {error}");
                        }
                        return;
                    }
                    // An incident opens its page with the system's handler.
                    ("default", _, None) => {
                        if let Some(link) = link {
                            flottille_window::open::system()(std::path::Path::new(&link));
                        }
                        return;
                    }
                    _ => return,
                };
                let answered = crate::approvals::call(daemon.clone(), method, asked).await;
                if let Err(failure) = answered {
                    refused(&daemon, number, &failure.message).await;
                }
            });
        }
    }
}

/// An answer from a notification that the daemon refused (decided already, elsewhere): said in
/// the log and on the desktop, so that the click is not lost without a word.
async fn refused(daemon: &Arc<Daemon>, number: u64, why: &str) {
    let why = masked(why);
    eprintln!("flottille daemon: the answer to request #{number} from a notification: {why}");
    let outgoing = Outgoing {
        summary: format!("Request #{number} was not answered"),
        body: why,
        image: None,
        allows: false,
        denies: false,
        stays: false,
        sounds: false,
        passes: false,
    };
    daemon
        .rings
        .desktop
        .notify(&hears_of(daemon), &outgoing)
        .await;
}

/// Brings the window forward on the page of the session `id`, or of the bot `id` when it is one's,
/// or starts it there: what `flottille open` does, and the default action of a desktop
/// notification. [`Taken::NoWindow`]: none was open, and one was started.
pub fn open_page(
    paths: &flottille_core::paths::Paths,
    id: &str,
    bot: bool,
) -> std::io::Result<Taken> {
    let taken = match bot {
        true => instance::open_bot(paths, id),
        false => instance::open_session(paths, id).map(|taken| match taken {
            true => Taken::Shown,
            false => Taken::NoWindow,
        }),
    };
    if let Ok(taken @ (Taken::Shown | Taken::Raised)) = taken {
        return Ok(taken);
    }
    // The daemon's own build, even when an update replaced its file: the window talks to it.
    let program = crate::program::own(crate::program::Started::Here)?;
    let kind = if bot { "bot" } else { "session" };
    let mut command = std::process::Command::new(&program);
    command
        .args(["window", "--open", &format!("{kind}:{id}")])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let mut window = crate::children::spawn_std(&mut command)?;
    // Waited for on a thread of its own, so that the window leaves no zombie behind it.
    std::thread::spawn(move || window.wait());
    Ok(Taken::NoWindow)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notification(kind: &str, needs_you: bool) -> Notification {
        Notification {
            id: 1,
            at: 0,
            kind: kind.to_owned(),
            session: Some("s".into()),
            project: Some("app".into()),
            workspace: None,
            title: "t".into(),
            excerpt: "e".into(),
            read_at: None,
            resolved: false,
            needs_you,
            request: None,
            link: None,
            event: None,
        }
    }

    #[test]
    fn the_defaults_ring_the_requests_questions_failures_and_reports_and_the_rest_does_not() {
        let settings = Settings::default();
        for kind in ["request", "question", "failure", "report"] {
            assert!(rings(&settings, &notification(kind, false)), "{kind}");
        }
        for kind in [
            "vault",
            "pull_request",
            "ticket",
            "paused",
            "unchecked",
            "dropped",
        ] {
            assert!(!rings(&settings, &notification(kind, false)), "{kind}");
        }
    }

    #[test]
    fn what_waited_in_the_quiet_is_said_in_one_line_of_the_body() {
        assert_eq!(waited_line("body".into(), 0), "body");
        assert_eq!(waited_line("body".into(), 3), "body\n3 new while quiet");
        assert_eq!(waited_line(String::new(), 1), "1 new while quiet");
    }

    #[test]
    fn a_request_is_named_by_its_source() {
        assert_eq!(request_of("request:12"), Some(12));
        assert_eq!(request_of("question:abc:4"), None);
        assert_eq!(request_of("request:x"), None);
    }
}

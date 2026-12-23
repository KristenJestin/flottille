//! The user's phones, told through the hub (`docs/remote.md`, "Notifications"): no push service.
//! What the notification centre keeps for the user (a request held for them, a question to them, a
//! root's report or failure) waits `DELAY_MS`; then, unless it was seen or answered meanwhile, it
//! is told to the hub, which tells the user's phones, when no client of the user had an input in
//! the last `AWAY_MS` (or always, as the user chose: `[remote] notify`). Once told, what is seen or
//! answered at a client tells `dismissed`. What travels is a kind and ids only, never a title, an
//! excerpt, a path or a command: the hub stays a relay that reads nothing more.
//!
//! The presence is each client's: the window says when it is focused and when the user gave it an
//! input (`client.presence`), stamped with the daemon's clock and told to the hub, which tells the
//! runners every client's but the phones'. With the hub unreachable, or a hub of before the
//! notices, nothing is told, and nothing waits for it: a notice due then is dropped, and never
//! dismissed.
//!
//! It reads the notification settings as the desktop's ring does (#1003): a kind or a project at
//! Centre only, the quiet hours and Do not disturb keep the phone silent too.
//!
//! What is decided is kept in memory: a row is decided once, at its delay, and what came before
//! the daemon started is never told.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::Duration;

use flottille_core::notification_settings::Level;
use flottille_core::store::now_ms;
use flottille_link::{Ask, Asker, Notice, NoticeKind};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::daemon::Daemon;
use crate::projects::Failure;

/// How long a thing to notify waits before the phone is told of it.
pub const DELAY_MS: u64 = 30_000;
/// An input at a client this recent means the user is there: the phone is not told, and the page in
/// front is in sight (`presence.rs`).
pub const AWAY_MS: u64 = 2 * 60_000;
/// An input said to come later than this is taken from a clock that is wrong, and not counted:
/// it would keep the phone silent until that time.
const AHEAD_MS: u64 = 60_000;
/// The rows of the centre looked at, the last ones.
const LOOKED: usize = 200;
/// How long the hub may take to take a notice.
const ASK_WAIT: Duration = Duration::from_secs(10);

/// What the daemon decided for the phones.
#[derive(Default)]
pub struct Phone {
    state: Mutex<State>,
    /// The notices on their way to the hub, told in order by one task.
    out: Mutex<Option<mpsc::UnboundedSender<(Asker, Notice)>>>,
}

#[derive(Default)]
struct State {
    /// The store's clock at the daemon's start: a row from before is never told.
    since: Option<u64>,
    /// Each row decided: the notice told for it until it is dismissed, `None` when nothing waits.
    decided: HashMap<u64, Option<Notice>>,
    /// The row of each bot's message last told, by the bot: a bot's messages stand as one notice,
    /// its newest, the one before dismissed.
    told_by_bot: HashMap<String, u64>,
}

/// The kind a row of the centre is told as, when it is one the phone is told. A bot's message
/// rings as a report does, and is told as one: a kind the hub does not know would end the
/// runner's session to a hub of before it, and the phone reads the row's own words anyway.
fn kind_of(row: &str) -> Option<NoticeKind> {
    match row {
        "request" => Some(NoticeKind::Request),
        "question" => Some(NoticeKind::Question),
        "report" | "told" => Some(NoticeKind::Report),
        "failure" => Some(NoticeKind::Failure),
        _ => None,
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Presence {
    /// Whether the client is in front of the user (the window focused).
    focused: bool,
    /// The user gave it an input just now.
    #[serde(default)]
    input: bool,
}

/// `client.presence`: what a client says of the user, told to the hub.
pub fn call(daemon: &Daemon, method: &str, params: Value) -> Result<Value, Failure> {
    if method != "client.presence" {
        return Err(Failure::new(
            flottille_protocol::code::UNKNOWN_METHOD,
            format!("unknown method `{method}`"),
        ));
    }
    let said: Presence = serde_json::from_value(params)?;
    if said.input {
        crate::presence::had_input(daemon);
    }
    if let Some(control) = control(daemon) {
        // The last input this machine knows, kept across a restart: never told as none.
        control.tell_presence(said.focused, daemon.presence.input());
    }
    Ok(json!({}))
}

fn control(daemon: &Daemon) -> Option<std::sync::Arc<crate::hub_session::Control>> {
    let remote = daemon.link()?.ok()?;
    remote.control.get().cloned()
}

/// Whether an input at `at_ms` says the user is there at `now`: not `AWAY_MS` old yet, nor said to
/// come more than `AHEAD_MS` from now.
pub fn recent(at_ms: u64, now: u64) -> bool {
    at_ms <= now.saturating_add(AHEAD_MS) && now.saturating_sub(at_ms) < AWAY_MS
}

/// Whether no client of the user had an input in the last `AWAY_MS`, as this machine's clients
/// said it and the hub told every other's but the phones'. An input said to come more than
/// `AHEAD_MS` from now is not counted.
fn away(control: &crate::hub_session::Control, now: u64) -> bool {
    if control.local_input().is_some_and(|at| recent(at, now)) {
        return false;
    }
    !control
        .presence_at_clients()
        .iter()
        .any(|told| recent(told.last_input.saturating_mul(1000), now))
}

/// Tells the phones what is due and dismisses what was seen or answered. Called whenever the
/// centre changes and by the sweep. What it tells is queued before the state is let go, so that
/// a `dismissed` never overtakes its notice.
pub fn check(daemon: &Daemon) {
    let Ok(rows) = daemon.read(|store| store.notifications(None, LOOKED, false)) else {
        return;
    };
    let now = now_ms();
    let control = control(daemon);
    // With no session to a hub that takes notices, nothing is told and nothing waits for it.
    let notifier = control.as_ref().and_then(|control| control.notifier());
    let mut state = daemon.phone.state.lock().unwrap();
    let since = *state.since.get_or_insert(now);
    let seen: HashMap<u64, bool> = rows
        .iter()
        .map(|row| (row.id, row.read_at.is_some()))
        .collect();
    // A row read, answered, or gone from the centre is dismissed on the phones it was told.
    for (id, notice) in state.decided.iter_mut() {
        if seen.get(id).copied().unwrap_or(true)
            && let Some(was) = notice.take()
            && let Some(notifier) = &notifier
        {
            let dismissed = Notice {
                kind: NoticeKind::Dismissed,
                ..was
            };
            send(&daemon.phone, notifier.clone(), dismissed);
        }
    }
    let listed: HashSet<u64> = seen.keys().copied().collect();
    state
        .decided
        .retain(|id, notice| notice.is_some() || listed.contains(id));
    // The newest message of each bot: the older ones are never told on their own.
    let newest_told: HashMap<&str, u64> = rows
        .iter()
        .filter(|row| row.kind == "told")
        .filter_map(|row| Some((row.session.as_deref()?, row.id)))
        .collect();
    // Read once, when a row is due.
    let mut tells = None;
    for row in &rows {
        let Some(kind) = kind_of(&row.kind) else {
            continue;
        };
        if state.decided.contains_key(&row.id) {
            continue;
        }
        let bot = row.session.as_deref().filter(|_| row.kind == "told");
        if bot.is_some_and(|bot| newest_told.get(bot) != Some(&row.id)) {
            state.decided.insert(row.id, None);
            continue;
        }
        if row.at < since || row.read_at.is_some() {
            state.decided.insert(row.id, None);
            continue;
        }
        if now < row.at.saturating_add(DELAY_MS) {
            continue;
        }
        let (tell, settings) = tells.get_or_insert_with(|| {
            let tell = crate::remote::notify_always(&daemon.paths)
                || control.as_ref().is_some_and(|control| away(control, now));
            (tell, crate::notification_settings::load(&daemon.paths))
        });
        // What the settings keep from ringing on the desktop (a kind or a project at Centre only,
        // quiet hours, Do not disturb) is not told to the phone either (#1003).
        let rings = settings.level(&row.kind, row.project.as_deref()) == Level::Ring
            && !crate::notification_settings::muted(settings);
        let tell = *tell && rings;
        // Told only once it is queued on a session: what was never sent is never dismissed.
        let told = notifier.as_ref().filter(|_| tell).and_then(|notifier| {
            let notice = Notice {
                kind,
                notification: row.id,
                session: row.session.as_deref().and_then(|id| id.parse().ok()),
            };
            send(&daemon.phone, notifier.clone(), notice.clone()).then_some(notice)
        });
        // The bot's message told before gives way to this one.
        if let (Some(bot), Some(_)) = (bot, &told) {
            let before = state.told_by_bot.insert(bot.to_owned(), row.id);
            if let Some(was) = before.and_then(|id| state.decided.get_mut(&id))
                && let Some(was) = was.take()
                && let Some(notifier) = &notifier
            {
                let dismissed = Notice {
                    kind: NoticeKind::Dismissed,
                    ..was
                };
                send(&daemon.phone, notifier.clone(), dismissed);
            }
        }
        state.decided.insert(row.id, told);
    }
}

/// `notice` to the hub, after those before it: one task tells them in order. Whether it was
/// queued.
fn send(phone: &Phone, asker: Asker, notice: Notice) -> bool {
    let mut out = phone.out.lock().unwrap();
    if out.as_ref().is_none_or(|out| out.is_closed()) {
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return false;
        };
        let (sender, mut notices) = mpsc::unbounded_channel::<(Asker, Notice)>();
        runtime.spawn(async move {
            while let Some((asker, notice)) = notices.recv().await {
                let asked = asker.ask(Ask::Notify { notice });
                if let Ok(Err(error)) = tokio::time::timeout(ASK_WAIT, asked).await {
                    eprintln!("flottille daemon: the hub did not take a notice: {error}");
                }
            }
        });
        *out = Some(sender);
    }
    out.as_ref()
        .is_some_and(|out| out.send((asker, notice)).is_ok())
}

//! The daemon's children (`docs/reference/processes.md`): every process it starts goes through
//! here and is recorded, so that the sweep waits for the ones it was handed as their subreaper
//! and never for one an owner waits itself; and the commands of runs, setup steps and probes
//! each get a session of their own, ended whole with them.

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Once;
use std::time::Duration;

use flottille_system::processes::{Handle, Process, all as processes, read as stat};

use crate::agents::start_time;

/// The children the daemon started, by pid, with when each started: what tells one from a
/// process that took its pid since. Held while a child is spawned and recorded, and while the
/// sweep runs, so the sweep never sees a child of the daemon's that is not recorded yet.
static STARTED: crate::locks::Lock<Option<HashMap<u32, u64>>> =
    crate::locks::Lock::named("STARTED", None);

/// The children the daemon started in a session of their own (`in_own_session`), by pid, with
/// when each started, and the file that says them (`Paths::sessions`): what `daemon stop` ends
/// with the daemon, read by another process, which cannot tell them from a helper that detached
/// in a session of its own and was handed to the daemon. Taken only while `STARTED` is held.
static SESSIONS: crate::locks::Lock<Option<(PathBuf, HashMap<u32, u64>)>> =
    crate::locks::Lock::named("SESSIONS", None);

/// At the daemon's start: the sessions it starts are said in `file`, none yet.
pub fn say_sessions_in(file: PathBuf) -> io::Result<()> {
    let _started = STARTED.lock().unwrap();
    write_sessions(&file, &HashMap::new())?;
    *SESSIONS.lock().unwrap() = Some((file, HashMap::new()));
    Ok(())
}

fn write_sessions(file: &Path, sessions: &HashMap<u32, u64>) -> io::Result<()> {
    let text: String = sessions
        .iter()
        .map(|(pid, at)| format!("{pid} {at}\n"))
        .collect();
    // Whole or not at all, for a `daemon stop` reading it meanwhile.
    let next = file.with_extension("sessions.next");
    std::fs::write(&next, text)?;
    std::fs::rename(&next, file)
}

/// Spawns a child its caller waits for itself, recorded as the daemon's own.
pub fn spawn(command: &mut tokio::process::Command) -> io::Result<tokio::process::Child> {
    recorded(|| command.spawn(), tokio::process::Child::id)
}

/// `spawn`, for a child of `std::process`.
pub fn spawn_std(command: &mut std::process::Command) -> io::Result<std::process::Child> {
    recorded(|| command.spawn(), |child| Some(child.id()))
}

fn recorded<C>(
    spawn: impl FnOnce() -> io::Result<C>,
    pid: impl Fn(&C) -> Option<u32>,
) -> io::Result<C> {
    let mut started = STARTED.lock().unwrap();
    let child = spawn()?;
    // Not waited for until it is handed out: it is still there, a zombie at worst.
    if let Some(pid) = pid(&child)
        && let Some(child) = stat(pid)
    {
        started.get_or_insert_default().insert(pid, child.started);
        // The spawn returns once the child ran its `pre_exec`: one started in a session of
        // its own leads it already.
        if child.session == pid {
            started_session(pid, child.started);
        }
    }
    Ok(child)
}

fn started_session(pid: u32, at: u64) {
    let mut guard = SESSIONS.lock().unwrap();
    let Some((file, sessions)) = guard.as_mut() else {
        return;
    };
    // The ones that ended since are forgotten here, the only time the file is written again.
    sessions.retain(|pid, at| session_lives(*pid, *at));
    sessions.insert(pid, at);
    if let Err(error) = write_sessions(file, sessions) {
        eprintln!(
            "flottille daemon: cannot write {} ({error}): daemon stop may leave a run running",
            file.display()
        );
    }
}

/// Whether the session `leader` started at `at` still runs: its leader, still the same process,
/// or, once it exited, a process still in it. Linux never gives the pid of a session's leader to
/// another process while one runs in it, so none of them is in another's session.
pub fn session_lives(leader: u32, at: u64) -> bool {
    match start_time(leader) {
        Some(started) => started == at,
        None => processes().into_iter().any(|pid| in_session(pid, leader)),
    }
}

/// The command starts a session of its own, which it leads: what it starts stays in it, even in
/// a process group of its own (pnpm's commands), and is ended with it (`end_session`).
pub fn in_own_session(command: &mut tokio::process::Command) -> &mut tokio::process::Command {
    // SAFETY: setsid is async-signal-safe, which is all a pre_exec closure may call.
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() == -1 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        })
    }
}

/// Kills every process of the session `leader` started (`in_own_session`), whatever its group,
/// off the async workers: `end_session_now` reads all of `/proc`, more than once, and pauses.
pub async fn end_session(leader: u32) {
    let _ = crate::timings::spawn_blocking(move || end_session_now(leader)).await;
}

/// The variable the daemon sets, to the run's id, in the environment of each run, service and
/// probe line it records (`run_processes`): what its processes inherit, and what tells them from
/// another's once their session's leader is gone.
pub const MARKER: &str = "FLOTTILLE_RUN";

/// The variable that says, beside [`MARKER`], whose run it is: the state folder of the daemon that
/// started it. It outlives that daemon, and the run's record, which goes with its session.
pub const OWNER: &str = "FLOTTILLE_RUN_OF";

/// This boot's id, empty when it cannot be read: a pid and a start time say nothing of a process of
/// another boot.
pub fn boot() -> &'static str {
    flottille_system::processes::boot()
}

/// Whether `pid` carries the marker of the run `run` (`MARKER`) and started at `at` or later:
/// started by what that run started. One whose environment cannot be read does not.
pub fn marked(pid: u32, run: &str, at: u64) -> bool {
    stat(pid).is_some_and(|stat| stat.started >= at) && carries(pid, run)
}

/// Whether the environment `pid` started with holds the marker of the run `run`. One of another
/// user, or that ended, cannot be read, and does not.
fn carries(pid: u32, run: &str) -> bool {
    started_with(pid, MARKER, run.as_bytes())
}

/// Whether nobody can say what `pid` started with: macOS tells no environment of a program of its
/// own (`sleep`, `perl`).
fn untold(pid: u32) -> bool {
    cfg!(target_os = "macos")
        && flottille_system::processes::environment(pid)
            .is_some_and(|told| told.first().is_none_or(|first| *first == 0))
}

/// Whether the environment `pid` started with sets `name` to `value`.
fn started_with(pid: u32, name: &str, value: &[u8]) -> bool {
    let Some(environ) = flottille_system::processes::environment(pid) else {
        return false;
    };
    let wanted = [name.as_bytes(), b"=", value].concat();
    environ
        .split(|byte| *byte == 0)
        .any(|entry| entry == wanted)
}

/// Ends every process whose environment sets `name` to `value`, whatever its group and its parent, once
/// `grace` left it the time to end by itself: whether one was still there.
pub fn end_marked(name: &str, value: &str, grace: Duration) -> bool {
    let left = || -> Vec<u32> {
        processes()
            .into_iter()
            .filter(|pid| stat(*pid).is_some_and(|process| !process.ended))
            .filter(|pid| started_with(*pid, name, value.as_bytes()))
            .collect()
    };
    let deadline = std::time::Instant::now() + grace;
    while !left().is_empty() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    let mut any = false;
    for round in 0..ROUNDS {
        let left = left();
        if left.is_empty() {
            break;
        }
        any = true;
        for pid in left {
            // Read again now that the descriptor holds it: still the process that was chosen.
            if let Some(held) = held(pid)
                && started_with(pid, name, value.as_bytes())
            {
                held.signal(libc::SIGKILL);
            }
        }
        std::thread::sleep(Duration::from_millis(2 * round as u64));
    }
    any
}

/// The sessions a run about to be stopped started besides its own: what `end_left` ends.
pub struct Started {
    sessions: HashSet<u32>,
    /// Those of them that are the run's for certain: a process seen in it as the run's is there
    /// still. A process nobody can tell the environment of is ended in these alone: the number of
    /// another session may be a stranger's by now.
    certain: HashSet<u32>,
    /// When the run's first process started: nothing older is its.
    at: u64,
}

impl Started {
    /// These, and the sessions of the run's commands that ended before the one stopped (`before`,
    /// by the pid that led each, with what it left there: [`left_by`]), whose first started at
    /// `at`: what those left open.
    pub fn and(started: Option<Self>, before: Before, at: u64) -> Option<Self> {
        if before.is_empty() {
            return started;
        }
        let mut all = started.unwrap_or(Self {
            sessions: HashSet::new(),
            certain: HashSet::new(),
            at,
        });
        for (leader, left) in before {
            all.sessions.insert(leader);
            let stays = |(pid, at): &(u32, u64)| {
                stat(*pid).is_some_and(|now| now.started == *at && now.session == leader)
            };
            if left.iter().any(stays) {
                all.certain.insert(leader);
            }
        }
        all.at = all.at.min(at);
        Some(all)
    }
}

/// The sessions of a run's commands that ended, by the pid that led each, and the processes each
/// left in it, with when they started.
pub type Before = HashMap<u32, Vec<(u32, u64)>>;

/// What the command that led the session `leader` left in it, asked as it ended, before its number
/// may be another's. Only macOS needs it, where a process may not say whose it is ([`untold`]).
pub fn left_by(leader: u32) -> Vec<(u32, u64)> {
    if !cfg!(target_os = "macos") {
        return Vec::new();
    }
    processes()
        .into_iter()
        .filter_map(|pid| Some((pid, stat(pid)?)))
        .filter(|(_, process)| process.session == leader && !process.ended)
        .map(|(pid, process)| (pid, process.started))
        .collect()
}

/// How long reading `/proc` for a stopped run may take: a process stuck in the kernel may hold a
/// read of it, and the run's end is recorded all the same.
const READING: Duration = Duration::from_secs(2);

/// Asked before the run `leader` leads is signalled, while its processes still have their parents:
/// the sessions of its living descendants. The lineage is the proof that they are the run's: a
/// helper that detached (adb's server, an ssh tunnel) has left it, and other programs of the
/// user's may use it by now. A run not `confined` is the user's own terminal: `servers` alone.
pub async fn started_by(leader: u32, confined: bool) -> Option<Started> {
    let reading = crate::timings::spawn_blocking(move || {
        let at = start_time(leader)?;
        let lineage = descendants(leader);
        let mut sessions: HashSet<u32> = match confined {
            true => lineage.iter().map(|(_, process)| process.session).collect(),
            false => servers(&lineage),
        };
        // Its own is ended whole (`end_session`).
        sessions.remove(&leader);
        (!sessions.is_empty()).then(|| Started {
            certain: sessions.clone(),
            sessions,
            at,
        })
    });
    tokio::time::timeout(READING, reading).await.ok()?.ok()?
}

/// The living processes below `leader`, as `/proc` says their parents now.
fn descendants(leader: u32) -> Vec<(u32, Process)> {
    let mut others: Vec<(u32, Process)> = processes()
        .into_iter()
        .filter_map(|pid| Some((pid, stat(pid)?)))
        .filter(|(_, process)| !process.ended)
        .collect();
    let mut below = Vec::new();
    let mut parents = HashSet::from([leader]);
    while !parents.is_empty() {
        let (children, rest): (Vec<_>, Vec<_>) = others
            .into_iter()
            .partition(|(_, process)| parents.contains(&process.parent));
        parents = children.iter().map(|(pid, _)| *pid).collect();
        below.extend(children);
        others = rest;
    }
    below
}

/// Ends what is left in the sessions the stopped run `run` started (`started_by`), off the async
/// workers: `SIGTERM`, then `SIGKILL` after `grace`. Only what carries the run's marker too, whose
/// id is drawn at random and is no other run's of any daemon, or what cannot say it, in a session
/// that is the run's for certain.
pub async fn end_left(started: Started, run: String, grace: Duration) {
    let ending = crate::timings::spawn_blocking(move || end_left_now(&started, &run, grace));
    let _ = tokio::time::timeout(grace + READING, ending).await;
}

/// `end_left`, on the calling thread, each process through a pidfd, as `end_session_where`.
fn end_left_now(started: &Started, run: &str, grace: Duration) {
    let ours = |pid: u32, session: u32| {
        carries(pid, run) || (started.certain.contains(&session) && untold(pid))
    };
    let left = || -> Vec<(u32, u64)> {
        processes()
            .into_iter()
            .filter_map(|pid| Some((pid, stat(pid)?)))
            .filter(|(pid, process)| {
                started.sessions.contains(&process.session)
                    && process.started >= started.at
                    && !process.ended
                    && ours(*pid, process.session)
            })
            .map(|(pid, process)| (pid, process.started))
            .collect()
    };
    let signal = |(pid, at): (u32, u64), signal: libc::c_int| {
        let Some(held) = held(pid) else {
            return;
        };
        // Read again now that the descriptor holds it: still the process that was chosen.
        if stat(pid).is_some_and(|now| now.started == at && ours(pid, now.session)) {
            held.signal(signal);
        }
    };
    let deadline = std::time::Instant::now() + grace;
    let mut asked = HashSet::new();
    while std::time::Instant::now() < deadline {
        let left = left();
        if left.is_empty() {
            return;
        }
        for process in left {
            // Once each: a second one makes some programs give up closing well.
            if asked.insert(process) {
                signal(process, libc::SIGTERM);
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    for round in 0..ROUNDS {
        let left = left();
        if left.is_empty() {
            return;
        }
        for process in left {
            signal(process, libc::SIGKILL);
        }
        std::thread::sleep(Duration::from_millis(2 * round as u64));
    }
}

/// The sessions of `lineage` that are servers for certain: a process of theirs listens on a TCP
/// port, and none has a terminal or a window, nor was started from a session that has. A run in
/// Full may have opened the user's browser or editor, or a terminal they type in, which are not its
/// to end.
fn servers(lineage: &[(u32, Process)]) -> HashSet<u32> {
    let mut theirs: HashSet<u32> = lineage
        .iter()
        .filter(|(pid, process)| {
            process.terminal || flottille_system::processes::shows_windows(*pid)
        })
        .map(|(_, process)| process.session)
        .collect();
    let sessions: HashMap<u32, u32> = lineage
        .iter()
        .map(|(pid, process)| (*pid, process.session))
        .collect();
    loop {
        let before = theirs.len();
        for (_, process) in lineage {
            if sessions
                .get(&process.parent)
                .is_some_and(|session| theirs.contains(session))
            {
                theirs.insert(process.session);
            }
        }
        if theirs.len() == before {
            break;
        }
    }
    let listening = crate::tunnel::listening(lineage.iter().map(|(pid, _)| *pid));
    lineage
        .iter()
        .filter(|(pid, process)| listening.contains(pid) && !theirs.contains(&process.session))
        .map(|(_, process)| process.session)
        .collect()
}

/// `end_session`, on the calling thread.
pub fn end_session_now(leader: u32) {
    end_session_where(leader, |_| true);
}

/// Kills each process of the session `leader` started that `ours` says is ours, and only those:
/// whether any was. Each process is signalled through a pidfd opened before its session is read
/// again and `ours` asked, so a process that took the pid of one that ended meanwhile is never
/// signalled: what is read of it is the newcomer's, and the pidfd's signal reaches nobody. Again
/// while one is found, up to `ROUNDS` times, after a pause that grows: a process may start
/// another as it is killed, and a killed one takes a moment to leave.
pub fn end_session_where(leader: u32, ours: impl Fn(u32) -> bool) -> bool {
    end_where(Scope::Session, leader, ours)
}

/// What `leader` leads, and what `end_where` reads of each process to tell it is in it.
#[derive(Clone, Copy)]
enum Scope {
    /// The session of a `setsid` leader (`in_own_session`).
    Session,
    /// The process group of a `process_group(0)` leader: an agent's.
    Group,
}

/// `end_session_where`, for the session or the group `leader` leads.
fn end_where(scope: Scope, leader: u32, ours: impl Fn(u32) -> bool) -> bool {
    let mut any = false;
    for round in 0..ROUNDS {
        if round > 0 {
            std::thread::sleep(Duration::from_millis(2 * round as u64));
        }
        let mut found = false;
        for pid in processes() {
            if !led(pid, scope, leader) {
                continue;
            }
            let Some(held) = held(pid) else {
                continue;
            };
            if led(pid, scope, leader) && ours(pid) {
                found = true;
                any = true;
                held.signal(libc::SIGKILL);
            }
        }
        if !found {
            return any;
        }
    }
    any
}

/// Ends the session `leader` leads, and its process groups, when `leader` is still the process
/// that started at `at`: whether it was. The leader is signalled through a pidfd opened before
/// its start is read, so a process that took its pid meanwhile is never signalled; then the
/// session's members, each through its own (`end_session_now`). Without a pidfd, nothing is.
pub fn end_session_led(leader: u32, at: u64) -> bool {
    let Some(held) = held(leader) else {
        return false;
    };
    let same = start_time(leader) == Some(at);
    if same {
        held.signal(libc::SIGKILL);
        end_session_now(leader);
    }
    same
}

/// Ends the process group `leader` leads (an agent's: `process_group(0)`, not a session), when
/// `leader` is still the process that started at `at`: whether it was. As `end_session_led`: the
/// leader through a pidfd opened before its start is read, then the group's members, each through
/// its own. Without a pidfd, nothing is signalled, and never a group by its bare number: it may
/// be empty by then, and its number a stranger's.
pub fn end_group_led(leader: u32, at: u64) -> bool {
    let Some(held) = held(leader) else {
        return false;
    };
    let same = start_time(leader) == Some(at);
    if same {
        held.signal(libc::SIGKILL);
        end_where(Scope::Group, leader, |_| true);
    }
    same
}

/// A hold on `pid` (a pidfd on Linux), `None` when it ended or none can be had.
fn held(pid: u32) -> Option<Handle> {
    Handle::open(pid).unwrap_or_else(|error| {
        // Anything but its end (a kernel before 5.3, a seccomp filter) is a failure, and no process
        // is ever signalled by its bare pid instead.
        PIDFD_FAILED.call_once(|| {
            eprintln!(
                "flottille daemon: cannot open a pidfd ({error}): no process is signalled by its \
                 bare pid, so the whole run is left running when it ends"
            );
        });
        None
    })
}

/// How many times `end_session` reads `/proc` at most.
const ROUNDS: u32 = 10;

/// Said once in the daemon's log, not at every run's end.
static PIDFD_FAILED: Once = Once::new();

/// Whether the process runs in the session `leader` leads; one that ended runs nothing.
fn in_session(pid: u32, leader: u32) -> bool {
    led(pid, Scope::Session, leader)
}

/// Whether the process runs in what `leader` leads; one that ended runs nothing.
fn led(pid: u32, scope: Scope, leader: u32) -> bool {
    stat(pid).is_some_and(|stat| {
        let number = match scope {
            Scope::Session => stat.session,
            Scope::Group => stat.group,
        };
        number == leader && !stat.ended
    })
}

/// The live processes of the session `leader` leads (`in_own_session`), whoever started them
/// and whatever their group: what a run started, a package manager's script included.
pub fn session_members(leader: u32) -> Vec<u32> {
    processes()
        .into_iter()
        .filter(|pid| in_session(*pid, leader))
        .collect()
}

/// A child that leads a process group of its own (`process_group(0)`), ended whole on every path. The
/// group is ended before the child is waited for: until then its number is nobody else's.
pub struct Group {
    child: std::process::Child,
    waited: bool,
}

impl Group {
    pub fn spawn(command: &mut std::process::Command) -> io::Result<Group> {
        use std::os::unix::process::CommandExt;
        spawn_std(command.process_group(0)).map(|child| Group {
            child,
            waited: false,
        })
    }

    pub fn child(&mut self) -> &mut std::process::Child {
        &mut self.child
    }

    /// Waits for the child to end by itself, killed after `limit`; then ends what it left.
    pub fn end(&mut self, limit: Duration) -> io::Result<std::process::ExitStatus> {
        let deadline = std::time::Instant::now() + limit;
        while !self.ended() && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        // SAFETY: kill has no memory precondition; the group is the child's own, not waited for yet.
        unsafe { libc::kill(-(self.child.id() as i32), libc::SIGKILL) };
        let _ = self.child.kill();
        self.waited = true;
        self.child.wait()
    }

    /// Whether it ended, looked at without waiting for it.
    pub fn ended(&self) -> bool {
        // SAFETY: `info` is a plain C struct that the call fills, valid for the whole call.
        unsafe {
            let mut info: libc::siginfo_t = std::mem::zeroed();
            let how = libc::WEXITED | libc::WNOHANG | libc::WNOWAIT;
            libc::waitid(libc::P_PID, self.child.id(), &mut info, how) != 0 || info.si_pid() != 0
        }
    }

    /// The program files its processes run.
    pub fn programs(&self) -> Vec<PathBuf> {
        processes()
            .into_iter()
            .filter(|pid| stat(*pid).is_some_and(|process| process.group == self.child.id()))
            .filter_map(flottille_system::processes::program)
            .collect()
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        if !self.waited {
            let _ = self.end(Duration::ZERO);
        }
    }
}

/// Waits for every child of the daemon that ended and that the daemon did not start: the
/// processes it was handed as their subreaper, which nobody else waits for, whatever their
/// session or group. A child it started is waited for by whoever started it (tokio,
/// `std::process`), by its pid: waiting for it here would take its status away.
pub fn reap_strays() {
    let mut guard = STARTED.lock().unwrap();
    let started = guard.get_or_insert_default();
    // The ones waited for since: gone, or their pid taken by another process.
    started.retain(|pid, at| start_time(*pid) == Some(*at));
    for pid in flottille_system::processes::children(std::process::id()) {
        if let Some(child) = stat(pid)
            && child.ended
            && started.get(&pid) != Some(&child.started)
        {
            // SAFETY: waitpid has no memory precondition with a null status.
            unsafe { libc::waitpid(pid as libc::pid_t, std::ptr::null_mut(), libc::WNOHANG) };
        }
    }
}

/// How long the process `pid` that started at `at` has run; `None` once it is gone.
pub fn age(pid: u32, at: u64) -> Option<Duration> {
    let process = stat(pid)?;
    if process.started != at || process.ended {
        return None;
    }
    flottille_system::processes::age(at)
}

/// Whether `pid` is `ancestor` or one of its descendants, walking up the parents; a process that
/// cannot be read (gone already, or out of sight) counts as one.
pub fn descends_from(pid: u32, ancestor: u32) -> bool {
    let mut pid = pid;
    let Some(mut process) = stat(pid) else {
        return true;
    };
    loop {
        if pid == ancestor {
            return true;
        }
        // Up to init, or to a process with no parent in sight.
        if process.parent == 0 {
            return false;
        }
        let Some(parent) = stat(process.parent) else {
            return true;
        };
        // A parent that started after its child is another process under the pid of one that
        // ended: the child was taken in since, and its ancestry is not known.
        if parent.started_after(&process) {
            return true;
        }
        pid = process.parent;
        process = parent;
    }
}

/// Whether the process `client`, or one it descends from, was started by a run of the daemon of
/// the state folder `state`, this daemon or one before it ([`OWNER`]): what a run left open is no
/// longer a descendant of the daemon started since. A client gone already counts as one, as for
/// [`descends_from`]; an environment that cannot be read (another user's) says nothing.
pub fn left_by_a_run(client: u32, state: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Some(asked) = stat(client) else {
        return true;
    };
    // Walked again from the client when a process of its ancestry ended as it was read.
    for _ in 0..WALKS {
        let (mut pid, mut started) = (client, asked.started);
        loop {
            let ours = started_with(pid, OWNER, state.as_os_str().as_bytes());
            // Read after: its number may be another process's by now, whose environment says
            // nothing of it.
            let Some(process) = stat(pid).filter(|now| now.started == started && !now.ended) else {
                break;
            };
            if ours {
                return true;
            }
            // Up to init, or to a process with no parent in sight.
            if process.parent == 0 {
                return false;
            }
            let Some(parent) = stat(process.parent).filter(|it| !it.started_after(&process)) else {
                break;
            };
            (pid, started) = (process.parent, parent.started);
        }
        let there = stat(client).is_some_and(|now| now.started == asked.started && !now.ended);
        if !there {
            return true;
        }
    }
    false
}

/// How many times [`left_by_a_run`] walks up from a client whose ancestry changes meanwhile.
const WALKS: usize = 8;

#[cfg(test)]
mod tests {
    use super::*;

    /// The `sleep` below `shell`, once it is one: before, `env` still has the shell's environment.
    // Of the tests Linux alone has.
    #[cfg(target_os = "linux")]
    fn sleep_below(shell: u32) -> Option<u32> {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while std::time::Instant::now() < deadline {
            let sleep = descendants(shell).into_iter().find(|(pid, _)| {
                std::fs::read_to_string(format!("/proc/{pid}/comm"))
                    .is_ok_and(|name| name.trim() == "sleep")
            });
            if let Some((pid, _)) = sleep {
                return Some(pid);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        None
    }

    // macOS tells nobody the environment of its own programs, the shell's here.
    #[cfg(target_os = "linux")]
    #[test]
    fn what_a_run_left_open_is_known_by_the_folder_it_carries_or_its_parents_do() {
        let state = Path::new("/state/flottille");
        for (env, left) in [
            (&[(MARKER, "r1"), (OWNER, "/state/flottille")][..], true),
            // Another Flottille's run, whose tests may start this one.
            (&[(MARKER, "r1"), (OWNER, "/elsewhere/flottille")], false),
            // The run of a version that did not say whose it is.
            (&[(MARKER, "r1")], false),
            (&[], false),
        ] {
            // What it starts has nothing of its environment.
            let mut shell = std::process::Command::new("sh")
                .args(["-c", "env -i sleep 30 & wait"])
                .env_clear()
                .env("PATH", std::env::var_os("PATH").unwrap())
                .envs(env.iter().copied())
                .spawn()
                .unwrap();
            let child = sleep_below(shell.id());
            let of = child.map(|child| [shell.id(), child].map(|pid| left_by_a_run(pid, state)));
            if let Some(child) = child {
                // SAFETY: kill has no memory precondition; the shell still waits for its child.
                unsafe { libc::kill(child as libc::pid_t, libc::SIGKILL) };
            }
            let _ = shell.kill();
            let _ = shell.wait();
            assert_eq!(of, Some([left; 2]), "{env:?}");
        }
        assert!(left_by_a_run(u32::MAX, state), "one that is gone");
    }

    #[test]
    fn a_process_descends_from_its_parents_not_from_its_children_and_one_gone_counts_as_one() {
        let own = std::process::id();
        let parent = stat(own).unwrap().parent;

        assert!(descends_from(own, own));
        assert!(descends_from(own, parent));
        assert!(!descends_from(parent, own));
        assert!(!descends_from(1, own));
        // No such process: refused rather than guessed.
        assert!(descends_from(u32::MAX, own));
        assert!(descends_from(0, own));
    }

    /// How long a look at a process that must end keeps looking: its end is quick, the time is for
    /// a system whose pauses last ten times what they are asked.
    const ENDS_WITHIN: Duration = Duration::from_secs(10);
    /// How long a look at a process that must stay keeps looking: the kill it must not see is sent
    /// by the call just before, so a moment is enough, and it is the same on each system.
    const STAYS_FOR: Duration = Duration::from_secs(1);

    /// Whether the process `pid` ends (or is gone) before `wait` has passed. The look ends at its
    /// deadline, not after a number of pauses: a pause is as long as the system makes it.
    fn ends_within(pid: u32, wait: Duration) -> bool {
        let deadline = std::time::Instant::now() + wait;
        loop {
            if stat(pid).is_none_or(|stat| stat.ended) {
                return true;
            }
            if std::time::Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn gone(pid: u32) -> bool {
        ends_within(pid, ENDS_WITHIN)
    }

    fn still_there(pid: u32) -> bool {
        !ends_within(pid, STAYS_FOR)
    }

    /// A witness process: killed when the guard is dropped, a failing assertion included.
    struct Witness(std::process::Child);

    impl Drop for Witness {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// A process that is not a child of the test, known by its start time so that a pid taken by
    /// another process since is never signalled.
    struct Bystander(u32, u64);

    impl Drop for Bystander {
        fn drop(&mut self) {
            if start_time(self.0) == Some(self.1) {
                // SAFETY: kill has no memory precondition; the process is the one started at `1`.
                unsafe { libc::kill(self.0 as libc::pid_t, libc::SIGKILL) };
            }
        }
    }

    /// A process in a session of its own, given `env` and nothing else.
    #[cfg(target_os = "macos")]
    fn alone(env: &[(&str, &str)]) -> Witness {
        use std::os::unix::process::CommandExt as _;
        let mut command = std::process::Command::new("/bin/sleep");
        command.arg("300").env_clear().envs(env.iter().copied());
        // SAFETY: setsid is async-signal-safe, which is all a pre_exec closure may call.
        unsafe {
            command.pre_exec(|| match libc::setsid() {
                -1 => Err(io::Error::last_os_error()),
                _ => Ok(()),
            })
        };
        Witness(command.spawn().unwrap())
    }

    /// #2754: the number of a command that ended is given again, to who leads a session that says
    /// nothing of itself, as a shell of the user's Terminal does.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_session_that_took_the_number_of_a_command_that_ended_is_no_run_s_to_end() {
        let stranger = alone(&[]);
        let pid = stranger.0.id();
        assert!(untold(pid));
        // What the command left ended since, or is another process now.
        for left in [vec![], vec![(pid, 1)], vec![(u32::MAX, 1)]] {
            let started = Started::and(None, Before::from([(pid, left)]), 1).unwrap();
            end_left_now(&started, "r1", Duration::from_millis(50));
        }
        assert!(still_there(pid));

        // Left by the command, and there still: its own.
        let started = Started::and(None, Before::from([(pid, left_by(pid))]), 1).unwrap();
        end_left_now(&started, "r1", Duration::from_millis(50));
        assert!(gone(pid));
    }

    #[test]
    fn a_look_ends_at_its_deadline_whatever_the_pauses_and_a_process_that_ended_at_once() {
        let witness = Witness(
            std::process::Command::new("sleep")
                .arg("300")
                .spawn()
                .unwrap(),
        );
        let began = std::time::Instant::now();
        assert!(!ends_within(witness.0.id(), Duration::from_millis(300)));
        let looked = began.elapsed();
        // The deadline, plus the pause that crosses it: never a number of pauses.
        assert!(
            looked >= Duration::from_millis(300) && looked < Duration::from_secs(3),
            "{looked:?}"
        );
        assert!(still_there(witness.0.id()));

        let mut ended = std::process::Command::new("true").spawn().unwrap();
        let _ = ended.wait();
        let began = std::time::Instant::now();
        assert!(gone(ended.id()));
        assert!(began.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn a_group_led_is_ended_with_its_members_and_never_a_stranger() {
        use std::io::BufRead;
        use std::os::unix::process::CommandExt;
        // Witnesses that outlive the test by far: the guards end them when it ends, however.
        let mut leader = Witness(
            std::process::Command::new("sh")
                .args(["-c", "sleep 300 & echo $!; wait"])
                .process_group(0)
                .stdout(std::process::Stdio::piped())
                .spawn()
                .unwrap(),
        );
        let mut line = String::new();
        std::io::BufReader::new(leader.0.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        let member: u32 = line.trim().parse().unwrap();
        let _member = Bystander(member, start_time(member).unwrap());
        let stranger = Witness(
            std::process::Command::new("sleep")
                .arg("300")
                .process_group(0)
                .spawn()
                .unwrap(),
        );
        let leader_pid = leader.0.id();
        let at = start_time(leader_pid).unwrap();

        // Not the process it was recorded as: nothing is signalled.
        assert!(!end_group_led(leader_pid, at + 1));
        assert!(still_there(leader_pid) && still_there(member));

        assert!(end_group_led(leader_pid, at));
        let _ = leader.0.wait();
        assert!(gone(member), "a member of the group still runs");
        assert!(
            still_there(stranger.0.id()),
            "a process of another group was killed"
        );
        // The group is empty now: its number is nobody's, and nothing answers to it.
        assert!(!end_group_led(leader_pid, at));
    }

    /// The code of the daemon's, before its tests: what the daemon runs.
    fn daemon_code(text: &str) -> &str {
        // The test module may be private or `pub(crate)` (another module's tests borrow from it).
        let marker = "#[cfg(test)]\n";
        let mut from = 0;
        while let Some(at) = text[from..].find(marker) {
            let start = from + at;
            let after = &text[start + marker.len()..];
            if after.starts_with("mod tests") || after.starts_with("pub(crate) mod tests") {
                return &text[..start];
            }
            from = start + marker.len();
        }
        text
    }

    #[test]
    fn every_child_the_daemon_starts_is_spawned_here() {
        // The command lines' own processes and the bridges run outside the daemon.
        let outside = ["children.rs", "client.rs", "bridge.rs", "codex_bridge.rs"];
        // Not spawns, or not the daemon's: an HTTP answer's status, and what the web reader's
        // own process tries in a test of its sandbox.
        let not_spawns = ["response.status()", "Command::new(named(\"run\"))"];
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut found = Vec::new();
        let mut folders = vec![folder];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).unwrap().flatten() {
                let path = entry.path();
                let name = entry.file_name().into_string().unwrap();
                if path.is_dir() {
                    folders.push(path);
                } else if name.ends_with(".rs") && !outside.contains(&name.as_str()) {
                    let text = std::fs::read_to_string(&path).unwrap();
                    for (number, line) in daemon_code(&text).lines().enumerate() {
                        if [".spawn()", ".output()", ".status()"]
                            .iter()
                            .any(|call| line.contains(call))
                            && !not_spawns.iter().any(|known| line.contains(known))
                        {
                            found.push(format!("{}:{}", path.display(), number + 1));
                        }
                    }
                }
            }
        }
        assert!(
            found.is_empty(),
            "spawned without children::spawn: {found:?}"
        );
    }
}

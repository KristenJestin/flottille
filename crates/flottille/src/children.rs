//! The daemon's children (`docs/reference/processes.md`): every process it starts goes through
//! here and is recorded, so that the sweep waits for the ones it was handed as their subreaper
//! and never for one an owner waits itself; and the commands of runs, setup steps and probes
//! each get a session of their own, ended whole with them.

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Once, OnceLock};
use std::time::Duration;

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

/// This boot's id (`/proc/sys/kernel/random/boot_id`), empty when it cannot be read: a pid and a
/// start time say nothing of a process of another boot.
pub fn boot() -> &'static str {
    static BOOT: OnceLock<String> = OnceLock::new();
    BOOT.get_or_init(|| {
        std::fs::read_to_string("/proc/sys/kernel/random/boot_id")
            .map(|id| id.trim().to_owned())
            .unwrap_or_default()
    })
}

/// Whether `pid` carries the marker of the run `run` (`MARKER`) and started at `at` or later:
/// started by what that run started. One whose environment cannot be read does not.
pub fn marked(pid: u32, run: &str, at: u64) -> bool {
    stat(pid).is_some_and(|stat| stat.started >= at) && carries(pid, run)
}

/// Whether the environment `pid` started with holds the marker of the run `run`. One of another
/// user, or that ended, cannot be read, and does not.
fn carries(pid: u32, run: &str) -> bool {
    let Ok(environ) = std::fs::read(format!("/proc/{pid}/environ")) else {
        return false;
    };
    let wanted = format!("{MARKER}={run}");
    environ
        .split(|byte| *byte == 0)
        .any(|entry| entry == wanted.as_bytes())
}

/// Kills what the stopped run `run` left in sessions of its own making (a test runner's preview
/// server), off the async workers. Only what carries the run's marker, whose id is drawn at random
/// and is no other run's of any daemon. `confined`: whether the run was; one that was not is the
/// user's own terminal, where what carries the marker may be theirs by now (`servers`).
pub async fn end_left(run: String, confined: bool) {
    let _ = crate::timings::spawn_blocking(move || end_left_now(&run, confined)).await;
}

/// `end_left`, on the calling thread: in rounds and through pidfds, as `end_session_where`.
fn end_left_now(run: &str, confined: bool) {
    // Kept from one round to the next: what is left of a session whose server is killed goes too.
    let mut ending = HashSet::new();
    for round in 0..ROUNDS {
        if round > 0 {
            std::thread::sleep(Duration::from_millis(2 * round as u64));
        }
        let mut left: Vec<(u32, Stat)> = processes()
            .into_iter()
            .filter(|pid| carries(*pid, run))
            .filter_map(|pid| Some((pid, stat(pid)?)))
            .collect();
        if !confined {
            ending.extend(servers(&left));
            left.retain(|(_, process)| ending.contains(&process.session));
        }
        if left.is_empty() {
            return;
        }
        for (pid, process) in left {
            let Some(fd) = pidfd(pid) else {
                continue;
            };
            // Read again now that the descriptor holds it: still the process that was chosen.
            if start_time(pid) == Some(process.started) && carries(pid, run) {
                kill_through(fd);
            }
            // SAFETY: the descriptor is ours and closed once.
            unsafe { libc::close(fd) };
        }
    }
}

/// The sessions of `left` that are servers for certain: a process of theirs listens on a TCP port,
/// and none has a terminal or a window, nor was started from a session that has. A run in Full may
/// have opened the user's browser or editor, a terminal they type in, or a helper their other
/// programs share (an ssh control master, gpg's agent), which are not its to end.
fn servers(left: &[(u32, Stat)]) -> HashSet<u32> {
    let mut theirs: HashSet<u32> = left
        .iter()
        .filter(|(pid, process)| process.terminal != 0 || shows_windows(*pid))
        .map(|(_, process)| process.session)
        .collect();
    let sessions: HashMap<u32, u32> = left
        .iter()
        .map(|(pid, process)| (*pid, process.session))
        .collect();
    loop {
        let before = theirs.len();
        for (_, process) in left {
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
    let listening = crate::tunnel::listening(left.iter().map(|(pid, _)| *pid));
    left.iter()
        .filter(|(pid, process)| listening.contains(pid) && !theirs.contains(&process.session))
        .map(|(_, process)| process.session)
        .collect()
}

/// Whether `pid` has loaded a library that talks to the display; one that cannot be read counts
/// as one that has.
fn shows_windows(pid: u32) -> bool {
    std::fs::read(format!("/proc/{pid}/maps")).map_or(true, |maps| {
        let maps = String::from_utf8_lossy(&maps);
        ["/libwayland-client.so", "/libX11.so", "/libxcb.so"]
            .iter()
            .any(|library| maps.contains(library))
    })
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
            let Some(fd) = pidfd(pid) else {
                continue;
            };
            if led(pid, scope, leader) && ours(pid) {
                found = true;
                any = true;
                kill_through(fd);
            }
            // SAFETY: the descriptor is ours and closed once.
            unsafe { libc::close(fd) };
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
    let Some(fd) = pidfd(leader) else {
        return false;
    };
    let same = start_time(leader) == Some(at);
    if same {
        kill_through(fd);
    }
    // SAFETY: the descriptor is ours and closed once.
    unsafe { libc::close(fd) };
    if same {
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
    let Some(fd) = pidfd(leader) else {
        return false;
    };
    let same = start_time(leader) == Some(at);
    if same {
        kill_through(fd);
    }
    // SAFETY: the descriptor is ours and closed once.
    unsafe { libc::close(fd) };
    if same {
        end_where(Scope::Group, leader, |_| true);
    }
    same
}

/// A pidfd of `pid`, `None` when it ended or none can be opened.
fn pidfd(pid: u32) -> Option<libc::c_int> {
    // SAFETY: pidfd_open takes a pid and flags and returns a descriptor or -1.
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid as libc::pid_t, 0) };
    if fd < 0 {
        let error = io::Error::last_os_error();
        // One that ended meanwhile is no failure; anything else (a kernel before 5.3, a seccomp
        // filter) is, and no process is ever signalled by its bare pid instead.
        if error.raw_os_error() != Some(libc::ESRCH) {
            PIDFD_FAILED.call_once(|| {
                eprintln!(
                    "flottille daemon: cannot open a pidfd ({error}): no process is signalled by \
                     its bare pid, so the whole run is left running when it ends"
                );
            });
        }
        return None;
    }
    Some(fd as libc::c_int)
}

/// SIGKILL to the process of the pidfd: to nobody once it ended, whoever took its pid since.
fn kill_through(fd: libc::c_int) {
    // SAFETY: the descriptor is an open pidfd; no siginfo is passed.
    unsafe {
        libc::syscall(
            libc::SYS_pidfd_send_signal,
            fd,
            libc::SIGKILL,
            std::ptr::null::<libc::siginfo_t>(),
            0,
        );
    }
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
        number == leader && !matches!(stat.state, 'Z' | 'X')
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
    fn ended(&self) -> bool {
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
            .filter_map(|pid| std::fs::read_link(format!("/proc/{pid}/exe")).ok())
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

fn processes() -> Vec<u32> {
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
        .collect()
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
    let Ok(tasks) = std::fs::read_dir("/proc/self/task") else {
        return;
    };
    for task in tasks.flatten() {
        let Ok(children) = std::fs::read_to_string(task.path().join("children")) else {
            continue;
        };
        for pid in children
            .split_whitespace()
            .filter_map(|pid| pid.parse().ok())
        {
            if let Some(child) = stat(pid)
                && child.state == 'Z'
                && started.get(&pid) != Some(&child.started)
            {
                // SAFETY: waitpid has no memory precondition with a null status.
                unsafe { libc::waitpid(pid as libc::pid_t, std::ptr::null_mut(), libc::WNOHANG) };
            }
        }
    }
}

/// The fields of `/proc/<pid>/stat` read here.
struct Stat {
    state: char,
    parent: u32,
    group: u32,
    session: u32,
    /// The number of its controlling terminal, 0 when it has none.
    terminal: i32,
    /// In clock ticks after boot.
    started: u64,
}

fn stat(pid: u32) -> Option<Stat> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // The command name, field 2, is in parentheses and may hold spaces.
    let fields: Vec<&str> = stat.rsplit_once(')')?.1.split_whitespace().collect();
    Some(Stat {
        state: fields.first()?.chars().next()?,
        parent: fields.get(1)?.parse().ok()?,
        group: fields.get(2)?.parse().ok()?,
        session: fields.get(3)?.parse().ok()?,
        terminal: fields.get(4)?.parse().ok()?,
        started: fields.get(19)?.parse().ok()?,
    })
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
        if parent.started > process.started {
            return true;
        }
        pid = process.parent;
        process = parent;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    fn gone(pid: u32) -> bool {
        for _ in 0..100 {
            if stat(pid).is_none_or(|stat| matches!(stat.state, 'Z' | 'X')) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    }

    #[test]
    fn a_group_led_is_ended_with_its_members_and_never_a_stranger() {
        use std::io::BufRead;
        use std::os::unix::process::CommandExt;
        let mut leader = std::process::Command::new("sh")
            .args(["-c", "sleep 30 & echo $!; wait"])
            .process_group(0)
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut line = String::new();
        std::io::BufReader::new(leader.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        let member: u32 = line.trim().parse().unwrap();
        let mut stranger = std::process::Command::new("sleep")
            .arg("30")
            .process_group(0)
            .spawn()
            .unwrap();
        let at = start_time(leader.id()).unwrap();

        // Not the process it was recorded as: nothing is signalled.
        assert!(!end_group_led(leader.id(), at + 1));
        assert!(!gone(leader.id()) && !gone(member));

        assert!(end_group_led(leader.id(), at));
        let _ = leader.wait();
        assert!(gone(member), "a member of the group still runs");
        assert!(
            !gone(stranger.id()),
            "a process of another group was killed"
        );
        // The group is empty now: its number is nobody's, and nothing answers to it.
        assert!(!end_group_led(leader.id(), at));
        let _ = stranger.kill();
        let _ = stranger.wait();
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

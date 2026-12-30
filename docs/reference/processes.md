# Reference: the daemon's children, how they are waited for and ended

The daemon is the child subreaper of everything it starts (`PR_SET_CHILD_SUBREAPER`): a process
orphaned anywhere below it is handed to the daemon, not to init. So the daemon has two kinds of
children, and waits for each in its own way.

What each system does its own way is in `flottille_system::processes`, one interface on Linux and
macOS; the rest of this page says Linux's. **macOS** has no subreaper: what is orphaned goes to
`launchd`, which waits for it, so the daemon has the children it started alone. It reads the processes
with `libproc` (a process's start in microseconds since 1970, its session, its program, the sockets of
the user's own) and `sysctl` (its words and its environment, but for the system's own programs). It
has no pidfd: a process is held by its pid and its start, read again right before each signal, and
macOS gives a pid again only once it went through all the others. When a run is stopped, what one of
its living children started in a session of its own is known by the run's marker, or, for one of the
system's own programs, whose environment macOS tells nobody, by that session alone: read off the
run's lineage just before or, for what an earlier command of the run left open, while a process seen
there as that command ended is still in it. The number of a session may otherwise be a stranger's by
now, a shell of the user's Terminal among them, and nothing is ended.

## Waited for by knowing, not by guessing

- **The children it started.** Every process the daemon starts (agents, runs, tasks, setup steps,
  ready probes, git, the forges' and trackers' command lines, the judge, the model lists, the web
  reader, a provider's `--version`) is spawned through one place (`children.rs`), which records
  its pid with its start time (`/proc/<pid>/stat`, field 22) under a lock held across the spawn.
  Each is waited for by whoever started it, by its pid. A unit test refuses a spawn of the
  daemon's code that does not go through that place.
- **The ones it was handed.** On every `SIGCHLD`, and every 2 s, the sweep takes the same lock and
  waits for every zombie child of the daemon whose pid and start time are not recorded, whatever
  its session or group. A recorded child is never waited for by the sweep, so its owner always
  reads its exit status; a pid recorded once and reused since has another start time, and is
  waited for. Records of processes that are gone are dropped by the same sweep.

What a launcher leaves (pnpm starts its subcommands in a process group of its own and may end
without waiting for them) comes back to the daemon, and is waited for when it ends.

## Ended with what started it

A run, a task, a setup step and a ready probe each start in **a session of their own**
(`setsid`), which their first process leads; its process group is the session's first group.
A process can leave its group (`setpgid`) but cannot leave its session without starting one
(`setsid`), so the session holds everything the command started, even what a launcher put in a
group of its own and left behind.

When such a command ends (by itself, stopped, past its time limit, the daemon stopping, or found
left by a daemon that died), its group is killed, then every process of its session:
`/proc` is read for the processes in that session, and each is sent `SIGKILL` through a pidfd
opened before its session is read again, so a process that took the pid of one that ended
meanwhile is never signalled. This is read again, after a pause of a few milliseconds that grows
each time, until none is found, ten times at most: a process may start another as it is killed.
`/proc` is read off the daemon's async workers and never while the store is held.

This needs no cgroup, only `pidfd_open` (Linux 5.3 and later), so it works in a container or as a
systemd user service alike. Where `pidfd_open` is refused (an older kernel, a seccomp filter),
the daemon says so once in its log and ends only the command's process group: nothing is ever
signalled by its bare pid, so what a command left in a group of its own keeps running, and the
sweep waits for it once it ends. What escapes it: a process that starts a session of its own
(`setsid`, a daemon that detaches). It keeps running, unless a stopped run left it (below); once it
ends, the sweep waits for it.

## What a stopped run left in another session

A run that is **stopped** (by the agent, the user, a restart, the end of its session, the removal
of its workspace, the daemon stopping) also ends what it started in sessions of their own: a test
runner's preview server would keep its port, and fail the next run. A run that **ends by itself**
leaves what it detached: that was meant to go on (an application opened, a daemon started).

**The lineage is the proof that a process is the run's, in every mode.** When the stop is asked,
before anything is signalled, the living descendants of the run's first process are read by walking
the parents, and only the sessions that hold one of them are ended. What was orphaned before is
left alone: a helper that detached (the server of `adb`, `sccache` or Gradle once the command that
started it ended, an ssh control master or tunnel, gpg's agent) may serve the user's terminals,
their editor or another run by now. So a server whose launcher ended before
the stop stays, and one whose launcher still runs (a build tool stopped during the very call that
started its daemon) is ended.

In those sessions, a process is signalled only when it also carries the run's marker,
`FLOTTILLE_RUN=<run id>`, which the daemon sets in the run's environment and its children inherit
(the id is drawn at random, so it is no other run's, of this daemon or another), and started after
the run: through a pidfd opened before its start time and its marker are read again. Where the
marker cannot be read, nothing is signalled: a process of another user (`sudo`), one that cleared
its environment, one that hides it (not dumpable). Each is sent `SIGTERM` once the run's own process
ended, then `SIGKILL` 5 s later. A read of `/proc` stuck in the kernel is waited for 2 s, and the
run's end is recorded all the same. No cgroup is used: a container, or a machine with no systemd
user instance, has none to give.

- **In Full, a run the user started, or a push let out of the sandbox**, the run is the user's own
  terminal and may have opened what is theirs: a browser, an editor, a terminal. Only **servers**
  are ended: the sessions where a process listens on a TCP port when the stop is asked, and where
  none has a terminal or has loaded a display's library (`libwayland-client`, `libX11`, `libxcb`),
  nor was started from a session that has.
- **A service** (`docs/projects.md`, "Services") is a run of its own, with its own lineage and
  marker: the end of the run that needed it never touches it. A daemon that a run's `flottille`
  command starts is not marked either.
- **In a container**, the daemon sees the processes of its own container only; a container a run
  starts is its engine's child, not the run's.

A daemon started after a crash does not do this: it ends only what is in the run's own session
(`docs/tools.md`, "Runs are records"). Nor does `flottille daemon stop` when it has to end a daemon
that is stuck (`docs/reference/daemon.md`): these servers keep running then.

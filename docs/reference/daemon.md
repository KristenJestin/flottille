# Reference: a daemon that stops answering

The daemon's runtime has **one thread** (`daemon::run`, a current-thread tokio runtime), not the
process's main thread but one of its own, whose stack the daemon sets (64 MB): the main thread's
is whatever the user's `ulimit -s` says, and a debug build answering a held request needs about
13.5 MB of it (#1838). Every
request, every agent's task, every subscriber runs on it, the methods "answered by a task of their
own" included: a task of its own lets the connection read the next request, it does not give the
work another thread. So anything that blocks that thread (a `std::sync::Mutex` taken while it is
held, by the same task or by another one on the same thread; a synchronous wait on a child, a
pipe or a file) stops the whole daemon at once: nothing more is written to its log nor its store,
the requests are accepted by the kernel on the socket and never read, and the processes that
write to it (the agents' bridges) block in turn. Only the threads off the runtime still run: the
blocking pool (`spawn_blocking`: the file tools, the snapshots of agent folders, the providers'
checks) and the watchdog.

## What is answered off the runtime's thread

A file, a folder, a program or a lookup of the system may never answer (a disk that hangs, a network
folder after a wake). A request that reads or writes files is therefore answered on a thread of the
blocking pool (`daemon::aside`), 20 s at most: past it its client is told (`unavailable`, `… did not
answer within …`), and only that thread still waits. The changes among them take turns (`turn`), one at a time, as when
the runtime's thread answered them all; what only reads takes none, whatever its class
(`daemon::only_reads`). A user's folder is read with the turn let go (`turn::outside`), so one that
never answers holds no other change, or once the change is written and the turn given up
(`turn::done`). A change held by a file of Flottille's own keeps its turn: those
that wait for it past their limit are told which method holds it and that nothing was changed, and
the log says so too. A change of a project, of `providers.toml` or of the workspaces' folder whose
client was told it did not answer writes nothing afterwards (`turn::still_asked`). A method that
already holds 16 threads is refused at once. `provider.*` and the `project.*` methods that also run git or a provider are played
there whole, 120 s at most. `daemon.status` always answers: the sandbox's state, read there too, is the
last one known when it does not come in 3 s, with a warning that says so. The
projects' lock is not held while these requests read a user's folder: `projects::call` and
`projects::rewrite_checked` look at it first, then take the lock and write only if the project's file
is still the one they read, else the change is played once more on it, then refused. What confines each git the
daemon runs reads the user's `ssh` configuration, off the thread too: 30 s at most, on 16
threads at most, `git::run_in`, which reads for a line an agent asked, and the lines of a workspace's
setup and teardown included.

What stays on the runtime's thread (`daemon::on_the_runtime`, and the methods answered by a task of
their own that act on sessions: `agent.*`, `workspace.*`, `run.*`…) changes the sessions between two
tasks, and must not overlap with them; between their awaits these still read Flottille's own files.
A handler of these is never moved off whole: the read is taken out of its step and played aside, and
what it found is checked again before it is used. `workspace.*` read the folders of a workspace and
of its project that way (`git::held::read_in`): one that does not answer within 30 s is refused, as
git is there, the folder said, until it answers again. It is asked again by one call a minute, while
no more than 4 threads are stuck there, and at once when another mount is in its place (a network
folder detached and mounted again answers, though the threads of the old mount never come back). A
`.env` or an instruction file that is a pipe is waited for 15 s with no thread left behind, and is
said by its name: its folder goes on. A walk of a folder is given as long as git's
own (30 min), once the folder was seen to answer. A removal whose deletion outlasts that is
answered so, and the workspace stays held until the thread that deletes it ends (`workspaces::Hold`).
`agent.*`, `bot.*`, `approval.*`, `run.*`, `service.*`, `task.run` and `project.remove` do the same
for the instruction files of a new session, the file of a command, the program and the folder of a
line, and the `.env` files a text is masked with (`place::Place::aside`, `mcp::Masks`: unread,
nothing is said unmasked, and nothing runs).

One rule orders them: **what is read aside is read first; then everything is decided and written with
no wait left.** What was decided before a wait that cannot be avoided is decided again after it. A
session is made of `agents::ready`, which reads and gives the project and the place as they are once
it is read, then `agents::create`, which waits for nothing (its caller's end and mode are those of
then; for a caller of another machine, its launch or its bot's scope is looked at again). An allowed call is masked, then judged, then compared with what the user read, then played,
and a `run` takes its task's line before it waits for its folder (`runs::request_of`). `runs::start`
checks, spawns and records in one step. A restart asked to stop meanwhile does not start again.

A process is started once its folder was seen to answer (`git::held::answers`), since the spawn waits
for the child to enter it. An agent whose folder does not is not ended (`docs/agents.md`, "A failed
turn"). Two messages to one agent are delivered as each is read, so one whose command's file is slow
comes after a plain one sent later, as one with a big picture does.

**A tool call of an agent** has its place's secret files read aside twice: as it arrives, before
anything of it is recorded, and once it is done, before its answer is masked, recorded and shown
(`mcp::Masks`). The calls of one agent take that turn in the order they came (`Server::arrives`). A
place that does not answer refuses the call, before any tool reads there in its turn, and its record
leaves its arguments out; a result that cannot be masked is said done, its words left out. The judge
and a request read them once each. Its answer is masked of what was a secret as it arrived and as it
ended. `report` and `ask` go through all the same: they name no file, and why the agent can do
nothing else is to be heard. Whom they are for is told at once that something came; the words wait
until they can be masked (`late_words`; `docs/tools.md`, "Words said from a place that does not
answer"). `agent_status` goes through too, waiting a second at most (`Place::at_once`), and shows no
word of a child whose place cannot be read. So does what the outside MCP server is answered
(`tree::told_to_an_agent`), and what a review that ended without its report gives, its passes' places
read by a task of its own (`tree::Shown::read`).

The gate looks at a call aside too, as long as a folder is waited for (`mcp::looked_at`). Past it,
the folders the call names are asked whether they answer (`held::look_at`): one that does not is
said silent by its own name, never the place, which every agent there works in; a look that is long
at a huge file says it of none.

**What a tool masks itself** is masked with what was read as its call arrived (`mcp::secrets_of`):
it reads nothing of its place again on the thread. The other folders a tool looks at are read
aside in their turn: the path `show_link` shows, the place of the session `session_read` reads, the
folders a git line names before its checks, those of every project when a bot commits (one that
does not answer holds none of the others). `skills` and `commands` are played as the requests
`skill.*` and `command.*` are (`daemon::aside_as`).

**A routine's run** is under way as soon as it is due, or asked: its row is written at once, so that
no other starts, and its session is made aside once the project's rules were read. The routine is
then taken as it is by then; one removed starts nothing. The sweep and the events wait for none of
it: an event that comes meanwhile is held, and given to the session once it is there. A project
that does not answer fails the run, which says so. The other `routine.*` methods read Flottille's
own files alone.

What another machine says to an agent here is masked with the secrets of that agent's place, read
aside first (`across::giving`), and so is the last message of a turn told to the lead of a session,
read as the turn ends (`Recorder::settle`). When they do not answer, the agent is told so in the
place of the words, and nothing behind it waits. A report was masked as it was made, or says that its
words wait.

**The other families.** What masks a page of a connection's browser and the files an upload sends are
read aside; so are, for a launch from another machine, the project it is recognised in, what that
one lacks, and where the repositories of every project are (`projects::led`: one that does not
answer is taken as it is written, and holds no launch into another), before its card and once more
before its answer is done (`launches::looked_at`). The vault reads the file it makes an entry of,
and `signin.*` looks for the programs, the same way. `items.*` read the user's repositories by
git alone, and `tunnel.*` `/proc`: neither had a folder to take aside. A `copy`, `link` or
`root_entries` step has the time of a walk (30 min) once both folders were seen to answer; past it the
step fails, and is done again with the workspace prepared again.

The test
`the_families_off_the_thread_read_no_folder_on_it` refuses such a read written in the files of the
first ones, outside the functions it names; it does not follow a call into another file, nor sees a
decision made before a wait: that is the review's.
A new method that touches the system goes off the thread.

## The named locks

The daemon's locks are `locks::Lock`, a `std::sync::Mutex` that keeps, while it is held, which
thread holds it, the line of the code that took it (`#[track_caller]`: the store's lock names the
caller of `Daemon::read`, `write` or `emit`, not `daemon.rs`) and since when, and the same of
every thread that waits for it. It answers as the standard one does (`lock()` gives a
`LockResult`), and costs a few short updates of one table per lock taken. The store is `store`,
the other fields of `Daemon` their own names; those of the sub-systems (`compactions`, the agents'
tasks, the forges, the items, the MCP server, the runs, the subscriptions) are known by the line
that took them.

A lock taken by the thread that holds it waits for ever: the daemon says it in its log as it
happens, with both lines.

The guard is in `clippy.toml`'s `await-holding-invalid-types`: held across an `.await`, it is
refused as the standard guard is.

## The watchdog

A plain OS thread (`watchdog`, named `flottille-watchdog`), started with the daemon, that is not
on the runtime. Each quarter of its limit it hands the runtime a probe, a task that does nothing
but say it ran, unless the last one has not run yet: an idle daemon is woken once every 7.5 s for
it, never more (`daemon_at_rest`). Every request answered on its connection counts as waiting
until its answer is queued; one answered by a task of its own (`workspace.prepare`, `agent.start`,
`task.run`…) does not, as it may wait on work outside the daemon (git, a setup step, an agent) for
as long as that takes. The daemon is **stuck** when a probe has waited 30 s (`FLOTTILLE_WATCHDOG_MS`
sets the 30 s, 100 ms at least). Then the
watchdog writes, once, to the daemon's log (`daemon.log` in its state folder), each line starting
with `flottille daemon: watchdog:`:

- why it is stuck: how long the runtime has not run, the request (its method and its client) or the
  tool its thread serves and since when, or that it serves none (a task of the daemon's own holds
  it), and how many requests wait, each with its method and its client;
- on Linux, where that thread stands: the kernel function it waits in (`wchan`), the number of its
  system call, never its arguments, and its kernel stack where the system lets it be read (root's on
  most);
- how many tasks the runtime has alive;
- every lock held, then every lock waited for, the longest first: its name, the line that took
  it, the thread (`main` is the runtime's), for how long;
- the commands that give the stacks of its threads.

When it answers again, it says so, and it would report the next time it is stuck.

A request that waits 30 s while the runtime runs waits for its own client, which does not read what
it was written before: the daemon is not stuck. The watchdog says it once, and only when the runtime
ran since its last look (a request may else wait for the runtime itself), naming the client (its
kind and pid, or the device of another machine) and the method (`a client does not read its
answers: …`).

A daemon stuck while a thread waits for a lock it holds itself (the line `it waits for itself`
of the named locks) never answers again: the watchdog says so, then ends it with the processes
it ran, as `daemon stop` ends one that does not answer, so that the next command starts a new
one (#2102).

A runtime that did not run for two minutes (`FROZEN`) is not waited for any more: the watchdog says
so, with what it served, and ends the daemon in the same way. The two minutes are counted by the
watchdog's own looks, so the time the machine sleeps is not in them. The watchdog writes to the log
from a thread of its own, waited for 1 s: a log whose disk hangs does not keep the daemon from its
end.

The gate's verdict on an agent's call (`mcp::judged_off`) is made on the blocking pool, off the
runtime's thread: it reads the file system (a folder walked for a secret, paths resolved), and
asks git whether a branch is pushed, 5 s at most (`PUSHED_WAIT`), a git that does not answer
then taken for "pushed", the safer class.

## A client that stops reading

What is written to a client, an answer or an event, waits for it to read once its socket is full. A
client that took nothing for 20 s (`CLIENT_WAIT`) is let go, alone: its connection closes, with its
subscriptions, and the log says which client it was and what it last asked. A slow client that
still reads is waited for, however long its line takes. A client that lost its connection so resumes its watch after
its last event, as after any other loss: the window does, and `flottille watch` and the commands
that follow a turn, whose terminal or pager may be held.

## Before ending a stuck daemon

Its stacks say what each thread waits for, which the log alone may not. With the daemon's pid
(`flottille status --json` if it still answers, else the first line of `daemon.lock` in the
runtime folder, `$XDG_RUNTIME_DIR/flottille`):

```
sudo eu-stack -p <pid> > flottille-stacks.txt
sudo gdb -p <pid> -batch -ex "thread apply all bt" > flottille-stacks.txt
```

Either one is enough (`eu-stack` comes with elfutils, `gdb` with gdb). Where the kernel lets a
process trace only its own descendants (`/proc/sys/kernel/yama/ptrace_scope` at 1, the default of
most distributions), run it with `sudo`: the daemon does not open itself to every process of the
user, its agents' commands included, which could then read its memory and the vault's secrets in
it. A release build keeps its symbols (`[profile.release]`), so each frame says its function. Its
file and line come with the debug file published beside the archive
(`flottille-<version>-x86_64-linux.debug.gz`, which nobody downloads otherwise, the archive being
half the size without it): unpack it next to the installed program under the name its debug link
gives (`flottille.debug`, beside `~/.local/bin/flottille` or wherever the program is), and `gdb` and
`eu-stack` find it by the program's debug link, and give Flottille's own files and lines.

Then `flottille daemon stop`.

## `daemon stop` always ends

`flottille daemon stop` asks the daemon to stop. A daemon that refuses (the command was started
by an agent) is not stopped, and the command fails with its refusal. A daemon that does not answer
within 30 s
(`FLOTTILLE_STOP_WAIT_MS`) is ended at once, unless the command descends from it or from what a run left open: a stuck daemon
cannot refuse a client an agent started, so the command refuses itself (`refused: this client was
started by an agent; it does not end the daemon`), and one whose ancestry cannot be read counts as
such a client. One that answered is stopping its agents, one after
another and up to 4 s each, so it is given 30 s more and 5 s for each process it runs before it is
ended in turn, and 90 s more when it said its bots compact first (`compacting`).

The order of a stop: the socket goes, the link closes, the daemon takes nothing more (its
connections, sweep, routines and hub session end), every agent but the bots picked to compact is stopped, with the
runs and the extensions, and it says `daemon.stopping` (after their `run.ended`); then those bots
compact, together, 90 s in all at most, the MCP server
serving them alone (any other caller is answered "Flottille is stopping"), while
`daemon.finishing` tells a client to wait; a second `SIGTERM` or `SIGINT` cuts it at once. Then the
bots are stopped and the daemon exits.

Ending it: the daemon and the processes below it that are its own, those of its session (its
agents and their process groups) and of the sessions it started (runs, setup steps, probes), are
sent `SIGTERM`, then, 2 s later, `SIGKILL` for those left (a git killed outright leaves
its `index.lock`). As their subreaper the daemon holds more: a helper that something it ran left
detached in a session of its own (an ssh control master, an agent of gpg, git's credential cache)
may serve the user's terminals too, and is spared, even one handed to it as its child once its
parent exited, as git's `daemonize()` and glibc's `daemon()` do. The command runs outside the
daemon, which cannot be asked when it is stuck: the daemon writes the sessions it starts in
`$XDG_RUNTIME_DIR/flottille/daemon.sessions` as it starts them (each leader's pid and start time,
so that one whose pid was taken since is not one of them). A session counts while its leader runs
with that start time, or, once the leader exited, while a process still runs in it: what a run
left behind it is ended too, and Linux gives the leader's pid to no other process meanwhile. Each process is signalled through a pidfd,
opened, then checked to be still in one of those sessions, so that a pid taken since by another
process is never signalled; the daemon's own is opened before it is asked to stop. The command
says it had to: `The daemon did not stop (why): it was ended, with the N process(es) it ran.` The
next daemon settles what they left, as after any daemon that died (`agents::kill_orphans`,
`runs::settle_at_start`).

## A stream and a busy disk

The store commits with `synchronous = FULL`: each commit is an `fsync`, on the daemon's one thread,
and on a busy disk one `fsync` can wait seconds behind another process's writes. What a session
says (`Daemon::say`) is therefore not written one commit a piece: it is queued, and committed in
one transaction by the next task the runtime runs, or by the next access to the store, whichever
comes first (`Daemon::stored`: every `read`, `write`, `emit`, `subscribe` takes the queue's commit
before it touches the store, so a read sees every piece said before it, in order, and an event
emitted after gets a higher number). **Durability, said precisely**: a piece is durable once that
commit returns, that is at the next yield of the daemon's loop or at the next access to the store,
not when `say` returns; a crash of the daemon in between loses it, a commit already made is
never lost by the daemon alone (`FULL`). At a stop, what was queued is committed after the grace
wait. A batch the store refuses is written again piece by piece, and only the refused piece is lost
(the log names the count and the agents).

`crates/flottille/tests/stream_load.rs` measures the daemon's answers and the pieces' delay while a
session streams. Unloaded it passes with or without the batching, so its two tests are `#[ignore]`d
and run by hand, with a busy disk, on a machine that can take it (a CI runner, not the
maintainer's):

```
( while :; do dd if=/dev/zero of=/tmp/busy bs=1M count=1024 conv=fsync 2>/dev/null; done ) &
cargo test -p flottille --test group_daemon stream_load:: -- --ignored --nocapture
kill %1; rm /tmp/busy
```

They print the median, the 95th percentile and the slowest with the load; the bound is the 95th
percentile (one commit can still wait seconds behind the other writer).

## The window

The window's link marks the request it waits for; when one waited more than 30 s (the watchdog's
limit), a banner above the page says **Flottille is not answering**, since when, with a button
that restarts Flottille (`flottille daemon stop`, then the link starts a new daemon; the button
says "Restarting…" and cannot be clicked again until it ended). The banner unfolds and fades in,
and folds away and fades out once Flottille answers again or its connection broke; the page under
it stays. Before Flottille was read once, an empty page says nothing, never "No project yet." nor "No bot yet". While the link has no request out, it asks the daemon's
status every 15 s, so that a daemon stuck while nothing happens is seen too.

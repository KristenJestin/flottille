# The command line

`flottille` is a client of the daemon's socket (`docs/protocol.md`): every command asks the daemon
what it needs, and starts it in the background when nobody listens. It waits for the daemon to
listen as long as that one is alive and holds its lock, however slow its disk is, 5 minutes at most
(`FLOTTILLE_START_WAIT_MS`), and says "Flottille is starting…" once on the standard error after 3
seconds; Ctrl+C ends the wait. A daemon that ends as it starts (a store it cannot open, a crash) is
said at once, with why. One that waits for another daemon, which still holds the store, to stop
leaves `daemon.held-up` with its pid and the other's in the runtime folder: the command says
"Waiting for another Flottille to stop, which holds the store…" at once, and gives up after 10
seconds, naming the other. A daemon that migrates its store first (the first start after an
update, on a large store) is waited for up to 5 minutes too: the daemon leaves `daemon.updating` with its pid in
the runtime folder meanwhile, and the command says "Updating the store…" once on the standard
error. A daemon that stops and lets its bots compact before it goes (`docs/bots.md`, "Its
compaction": 90 seconds in all) leaves `daemon.finishing` the same way: the command waits for it
to go, says "Flottille is finishing, starting in a moment…" once, then starts a new one. A mark is
trusted only when its pid is the one the daemon holding the lock wrote in it.
Past the 5 minutes the command says the update of the store took too long, and where the daemon's
log is.
A daemon that holds its lock and does not listen yet (it starts, or it stops) is waited for, never
started again: only a command that finds the lock free starts one, and commands that start at once
start one daemon between them, one at a time holding `daemon.starting` until the daemon holds its
lock. A lock no live process holds, which a daemon that crashed left, is taken over.
Nothing here reads Flottille's database. A desktop shell, a status bar or a script
integrates Flottille through these commands, and an agent running outside Flottille drives it
through [`flottille mcp`](#the-pilot-door).

- **`--json`**: the commands that take it print the daemon's answer as one JSON object (the shape
  is the method's, in `docs/protocol.md`), and nothing else, on the standard output. Without it
  they print a short text for a person.
- **Exit code**: 0 when the command did what it was asked, 1 when it did not. The reason is one
  sentence on the standard error, `flottille: <sentence>`: the sentence of the daemon's refusal
  when it refused. Nothing was done then. 2 when the command line itself is not understood, 3 with
  `--no-start` when no daemon runs.
- **`--no-start`**, on every command that talks to the daemon: start none. When none runs, or the one
  that runs is finishing before it goes, the command says so on the standard error (`flottille: no
  daemon is running, and --no-start starts none`) and ends with exit code 3. A daemon that starts, or
  migrates its store, is waited for as without it. With `--machine` it is this machine's daemon, which
  carries the request. `flottille daemon` is the daemon itself and refuses it.
- **`--machine <name>`** (or `FLOTTILLE_MACHINE`), on every command: drive the user's machine of
  that name (`docs/remote.md`, "Requests from another machine's clients"). Each request is signed
  with this device's key and carried by this machine's daemon; the answers and the events come
  back as if that machine's daemon were here. A path typed is that machine's
  (`flottille --machine server project add ~/code/app`). A machine that is off is refused at once,
  `flottille: server is offline since 22:14`; nothing is kept for it. `flottille daemon`,
  `window`, `update`, `mcp`, `bridge`, `remote`, `doctor`, `vault provide`, `read-page` and `browser-network` are this
  machine's own and refuse the flag; they ignore the variable, which a shell may have exported for
  the commands it aims, and the daemon a command starts never reads it. `vault share` is this
  machine's too, and takes the flag as the machine the entry is shared with.
- **Agents are named by their id**, twelve hexadecimal digits, as `agent list` shows them.
- **The program answers to `flottille` and to `flot`** (see [The `flot` name](#the-flot-name)).
  The examples below write `flottille`.
- The examples below use invented projects and paths.
- **Each command has its place in the window**, except the few a script alone has a use for
  (`daemon`, `watch`, `agent run`, `vault provide`, `window`, `bridge`, `read-page`, `browser-network`, `mcp`): the
  screen, dialog or menu entry that calls the same daemon method. The table is
  `crates/flottille/tests/window_parity.rs`, and the test `every_cli_command_has_its_place_in_the_window`
  refuses a command heading of this file that is in neither list.

## The `flot` name

`flot` is a second name for the same program, shorter to type. `install.sh` makes the link
(`docs/releases.md`); `cargo install` builds one binary, `flottille`, and makes no link: add it
yourself, once, in a folder of your `PATH`:

```
ln -s "$(command -v flottille)" ~/.local/bin/flot
```

The program looks at the name it was called by (the file name of its `argv[0]`): through the link,
`flot status` is `flottille status`, one daemon serves both, and the help (`Usage: flot …`), the
errors (`flot: <sentence>`) and the commands it tells you to run (`flot approve 3`) say `flot`. A
link under any other name works the same way, under that name.

`flot` is not the name of a package or a command in the official repositories of Arch Linux, in
Debian or in Homebrew (checked in October 2026), so the link does not shadow a tool you may have
installed from them.

## The daemon

### `flottille daemon`

Runs the daemon in the foreground, as a user service would. Any other command starts one in the
background by itself, its output in `$XDG_STATE_HOME/flottille/daemon.log`. A second daemon finds
the lock taken and, once the first answers on its socket, says which one runs and ends with exit
code 0: the unit of a service started meanwhile does not fail with `Restart=on-failure` or no
`Restart=`, while `Restart=always` starts it again each time. A lock held with no daemon that
answers (one that starts or stops, an update replacing the binary) is waited for, 5 minutes at
most (`FLOTTILLE_START_WAIT_MS`): the daemon then runs, or fails saying so.

```
$ flottille daemon
A Flottille daemon is already running (pid 2638022): this one is not needed.
```

### `flottille daemon stop`

Stops the running daemon, and its agents with it. The next command starts another, which reads
the user's files again: that is the restart a refusal of a push names (`docs/vault.md`, "The
gaps"); there is no `flottille daemon restart`. A daemon that does not answer within 30
seconds, or does not end in the time its agents take to stop (and its bots to compact first,
90 seconds at most: `docs/bots.md`, "Its compaction"), is ended: it and the processes it
ran are killed (a helper they left detached in a session of its own is spared), and the command
says it had to (`docs/reference/daemon.md`).

```
$ flottille daemon stop
The daemon stopped.
$ flottille daemon stop
The daemon did not stop (it did not answer daemon.stop within 30 s): it was ended, with the 5 process(es) it ran.
```

### `flottille status`

The daemon's version, uptime and counts of agents: running, waiting for you (a request you hold,
or a root's question you have not answered), failed. Then the calls made to GitHub, this hour of the
clock and in a day, by whom, with those GitHub did not count, and until when its limit is reached
while it is ([`forges.md`](forges.md), "GitHub's limit"); nothing when none was made. `--json`
prints `daemon.status`.

```
$ flottille status
Flottille 0.1.0 (local, f21246dfb458)
Daemon: pid 2638022, up 5s
Agents: 0 running, 1 waiting for you, 0 failed
GitHub: 61 calls this hour (54 free), 940 in a day
  tools: 240 in a day (162 free)
  workspaces: 700 in a day (640 free)
```

### `flottille watch`

Prints the daemon's events (`docs/events.md`), one JSON object per line, until it is interrupted.
`--after <n>` prints the stored events numbered after `n` first: a client that lost its connection
resumes with the number of the last event it saw. A watch whose output is held (a pager, a paused
terminal) loses its connection after 20 s, and goes on after the last event it printed. `--forge <project> <workspace>` watches that
workspace too: while it runs, the daemon reads its pull requests again about once a minute, and
`workspace.forge` says when they changed ([`forges.md`](forges.md)). With `--machine`, a link
that drops or a machine that goes off does not end it: it says so once, and resumes after the
last event it printed when the machine is back, and `--forge` goes with the watch's own stream,
which that machine ends when the watch ends: a watch interrupted ends there too, at once.
`--hello` prints a first line before any event, `{"name": "watch.started", "data": {"seq": n}}`: the
number it listens from (the one of `--after` when it is given), so that a program that reads after it
misses nothing. It is no event: it is printed once, has no `seq` nor `at` of its own, and is not
stored. With `--no-start`, a watch whose daemon stops ends with exit code 3, as one that found none.

```
$ flottille watch --after 0
{"seq":1,"at":1792937111111,"name":"daemon.started","data":{"version":"0.1.0 (local, f21246dfb458)","pid":2654851}}
{"seq":2,"at":1792937111130,"name":"project.added","data":{"name":"shop","folder":"/work/shop"}}
```

#### A program that follows Flottille

A panel of the desktop, a status bar or a script that shows Flottille's bots follows it without
missing an event, and never brings back a Flottille the user stopped:

1. Start `flottille watch --hello --no-start` and read its first line, `watch.started`.
2. Then read the lists: `flottille bot list --json --no-start`. What happens from the first line on is
   printed by the watch, so nothing falls between the two; an event may say what the list holds
   already, and applying it again changes nothing.
3. Apply each event of the watch:

| Event | For the list |
|---|---|
| `bot.created`, `bot.updated` | Read `bot list` again: a bot was made, or its name, its look or another setting changed, or one of another machine was removed there. |
| `bot.state` | The bot `bot` has this `state` and this `expression`, and its face changes (`flottille bot face`). |
| `bot.reaction` | Something of the bot `bot` went well (`done`) or wrong (`error`): its face may play it once, over its expression. |
| `bot.removed` | The bot `bot` is gone. |
| `bot.hidden_changed` | The user hides these bots on this machine, `hidden`, and no other: each bot's `hidden` of the list. |
| `remote.connected`, `remote.disconnected` | Read `bot list` again: another machine came or left, and its bots with it. |
| Any other | Nothing. |

4. When the watch ends with **exit code 3**, no daemon runs: the user stopped Flottille, or it is
   restarting. Show it stopped, and start the watch again from time to time, from step 1: with
   `--no-start` it ends at once while no daemon runs, and starts none. Any other end is a failure
   the standard error says: start again from step 1 too, less and less often.

A program that keeps the last `seq` it saw may go on from it instead, `watch --after <seq>`, and
read no list.

### `flottille doctor`

Each provider (`docs/agents.md`, "Providers"): whether it is enabled (`providers.toml`), its
program, its version and its login (the login file checked for presence, never read; or an API
key set, named, never printed), and whether its agents can run, with why not. Exit code 1 when no
provider is enabled or an enabled one cannot run; a provider that is not enabled is not a
failure. A program of another version than the one this Flottille was checked against is a
warning that names both, not a failure, except OpenCode's, which cannot run unless the user
allows it (`allow_unqualified_version`, `docs/agents.md`). Codex is taken at any version: its start check
(`docs/agents.md`, "The start check"), run here when it is not known or failed, says in a few seconds
whether its agents can run, names the tool it offers beside Flottille's when they cannot (and the line
of `providers.toml` that accepts it, `accept_tools` or `accept_addresses`), says those the user accepted, and lists, for
information, its features that are on and that Flottille does not know. A warning too is a provider with no login file and no API key, which
may be signed in where Flottille does not look (the macOS Keychain); so are the switches of its bare
mode that Codex said it ignores, named (`docs/agents.md`, "Bare mode for Codex"). `--json` prints the report: `{"providers": [{"name",
"title", "enabled", "ready", "why", "program": {"name", "present", "path", "version", "checked"},
"login": {"present", "path", "api_key"}, "override", "check": {"passed", "refused_tools", "accepted_tools", "refused_addresses", "accepted_addresses", "consent", "unknown_features"}}], "warnings", "ready"}` (`provider.list`,
`docs/protocol.md`, gives the same with the models).

A **Forges and trackers** part follows, for the programs the registered projects' forges and
trackers use only (`gh`, `bkt`, `acli`; `docs/forges.md`, "The programs it needs"): each found or
not, its version and whether it is signed in. A missing one or one signed out is a warning that
says what to do (the installation page, and a command where one fits most systems; the sign-in
command), never a failure, and `ready` stays the providers'. `--json` adds `"forges_and_trackers":
[{"program", "host", "found", "path", "version", "signed_in", "account", "scopes",
"missing_scopes", "install", "sign_in", "problem", "used_by", "warning"}]`, a state of
`project.programs` (`docs/protocol.md`) with the repositories and trackers that use it (`"shop:
api"`, `"shop: tracker"`) and its `warning` (`null` when nothing is wrong), the warnings also being
in `"warnings"`. For `gh`, `account` is the account it is signed in with, masked to its first
letter (`o***`), `scopes` the scopes its token lists (`null` when it lists none: a fine-grained
token, whose scopes are then not known), and `missing_scopes` those a push of the registered
projects needs and it lacks: `repo`, and `workflow` for a repository that has `.github/workflows/`.
A missing scope is a warning, never a failure, saying whose `gh` it is and what to run there
(`gh on server (user flottille) lacks the workflow scope: run `gh auth refresh -s workflow`
there`): the sign-in of a machine is that machine's and its user's. `workflow` is asked for only
of a repository pushed over HTTPS: GitHub checks it of a token, and an SSH push has none. For a
host other than `github.com` the command names it (`gh auth refresh -h <host> -s workflow`).
Doctor reports the `gh` of **the user who runs it**: a daemon that runs as another user (a
server's system user) has its own `gh` and its own sign-in, which the project's Settings, Forge
row, shows.

The sandbox's state is the daemon's, asked of it; doctor starts no daemon (one that will not start
is what it may be run to find out about). `--json` adds `"sandbox"`, as `daemon.status` gives it
(`docs/protocol.md`), and each gap it says (no private mount namespace, or a probe of it that
concluded nothing, the SSH agent lent to no push and why, with how to fix it, a connection's
browser that cannot run in a network of its own and what to install) is a warning; `"browser_network"`
says whether it can (`docs/vault.md`, "The browser's network"). With no daemon running, doctor's own process probes what one would find, and
`"sandbox"` says so: `"probed": "no daemon running: probed by doctor"`.

```
$ flottille doctor
ok   claude: 2.1.300 (/usr/bin/claude)
ok   Claude login: ~/.claude/.credentials.json
Claude agents can run.
OpenCode agents cannot run: opencode is not enabled (`enabled = true` under [opencode] in providers.toml enables it)
Forges and trackers:
ok   gh: 2.60.0 (/usr/bin/gh), signed in to github.com as o***
warn acli is not on PATH, and example.atlassian.net (shop: tracker) needs it: install it from https://developer.atlassian.com/cloud/acli/guides/install-acli/; the rest of Flottille works without it
warn claude is 2.1.300, and this Flottille was checked against 2.1.295: its stream-json mode may have changed
```

The window's **Settings › General › Check Flottille** shows the same checks (`provider.list`, `daemon.status`, `project.programs`), with *Check again*, and *Turn on* for a provider that is off.


### `flottille provider list [--json]`

Each provider, whether its agents can run, the Auto judge (`docs/design.md` §7.1), said
picked by Flottille until you saw its notice in the window, and what a new session starts on. `--json` prints `provider.list`'s
answer, the judge's `"picked": true` while it is so. Under a provider whose account has usage limits
and says them (Codex, Claude for its active account), what is used of each and when it resets, once a session said them.

```
$ flottille provider list
claude: enabled, its agents can run
codex: enabled, its agents can run
  5-hour limit: 67% used, resets at 13:00 · Weekly limit: 11% used, resets Monday 28 December, 09:00
opencode: disabled
Auto judge: claude (haiku), picked by Flottille: change it in Settings, or choose no judge there.
New session mode: Auto.
Title rule: none.
New sessions: what the provider proposes.
```

### `flottille provider new-session [<provider>] [--model <model>] [--effort <effort>] [--mode ask|auto|full] [--title-rule <text>]`

Chooses the provider, model and effort a new session starts on (`docs/agents.md`, "Providers"),
as the window's settings page does ("New sessions"): `[new_session]` in `providers.toml`, the rest
of the file kept as you wrote it. What is left out is the provider's to propose. `--clear` goes back
to what the provider proposes. `provider list` says it on its last line, and `--json` gives it as
`"new_session"`. `--mode` chooses the mode a session you start is in (the window's "Mode",
`new_session_mode`, Auto until you choose; `docs/design.md` §7.1), alone or with a provider: a
session an agent starts and a child keep their own rules, and `agent start --mode` still names a
session's own. It is kept for this machine, and `provider list` says it, and `--json` gives it as
`"new_session_mode"`.
`--title-rule` says how sessions are titled, in your words, on one line (the window's "Session
titles", `new_session_title_rule`, `provider.set_new_session_title_rule`; `docs/tools.md`, "The
session's title"), for every project that has no rule of its own; an empty text removes this
machine's own, and it says the rule new sessions follow then: all machines' when they share one
(`New sessions are titled by all machines' rule: …`), else Flottille's guidance alone.
`provider list` says it ("Title rule: …"), and `--json` gives it as `"new_session_title_rule"`.

```
$ flottille provider new-session claude --model opus --effort high
New sessions start on claude, opus, high.
$ flottille provider new-session --clear
New sessions start on what the provider proposes.
$ flottille provider new-session --mode full
New sessions start in Full.
$ flottille provider new-session --title-rule "Start with the ticket's key, then what is done"
New sessions are titled by your rule: Start with the ticket's key, then what is done.
```

### `flottille provider enable <name>`

Enables a provider (`docs/agents.md`, "Providers"): sets `enabled = true` under its table of
`providers.toml`, the rest of the file kept as you wrote it, comments included. The window's
settings page does the same with its switches.

```
$ flottille provider enable opencode
opencode is enabled.
```

### `flottille provider disable <name>`

Disables a provider the same way. It stops no agent: those running on it go on, and each fails at
the next start of its process, saying why.

```
$ flottille provider disable opencode
opencode is disabled: its agents running now go on, and fail at their next start.
```

### `flottille developer show [--json]`

Whether the developer mode is on, and where its log is (`docs/developer.md`). `--json` prints
`developer.show`'s answer.

```
$ flottille developer show
Developer mode is off. Its log: ~/.local/state/flottille/developer.log
```

### `flottille developer on`

Turns the developer mode on: from now on the daemon logs what it decides and why, each text masked.
Writes `log = true` in `developer.toml`; the window's settings page does the same with its switch.

```
$ flottille developer on
Developer mode is on. Its log: ~/.local/state/flottille/developer.log
```

### `flottille developer off`

Turns it off: nothing more is written. The log stays where it is.

### `flottille developer reports [--json] [--export]`

The findings agents filed about Flottille itself, with their occurrences (`docs/developer.md`, "The
findings"): by kind, bugs first, then frictions, then ideas, the open ones of a kind first, one
block each. `--json` prints the export, `{"findings": [...]}`
(`developer.reports`, every finding); `--export` writes the open ones to `findings.json` in the
state folder (`developer.reports_export`) and says where.

```
$ flottille developer reports
#1 bug: Tickets list answers empty — 2 occurrences, open
  expected: the open tickets
  - 3f2a called tickets {"action": "list"}: an empty answer with no error
```

### `flottille developer reports filed <id> <address>`

Marks a finding filed, with the address of its issue: it leaves the findings agents search, and the
list says where it went.

### `flottille timings [--since <duration>] [--json]`

Where the time goes, from the timings Developer mode records (`docs/developer.md`, "Timings"): the
slowest actions of the window to their first frame and the slowest methods of the daemon (count,
p50, p95, max), the waits for the store's lock and the time in the store, and the sentence that
says where the time goes. `--since` keeps what was recorded in the last while (`90s`, `10m`, `2h`,
`1d`). `--json` prints `developer.timings`' answer. The same summary is under the switch in
Settings, with **Copy summary**. Nothing of it is a text of the user's: it is made to be sent back.

```
$ flottille timings --since 10m
41 lines of timings.
72 % of the wait to open a session is `agent.tree` waiting for the lock.
Slowest actions, to their first frame:
  session: 2 × p50 1000.0 ms · p95 1000.0 ms · max 1000.0 ms
Slowest methods, by their time in all:
  agent.tree: 2 × p50 800.0 ms · p95 800.0 ms · max 800.0 ms · lock 1440.0 ms · store 30.0 ms · machines 0.0 ms · forges 0.0 ms
The lock: waited 1440.0 ms, held 100.0 ms. The store: 90.0 ms over 12 accesses.
The file: ~/.local/state/flottille/timings.jsonl
```

### `flottille update`

Replaces Flottille with the latest build of a channel (`docs/releases.md`): the one published
last, not the highest version (the beta channel's is the highest version of its latest beta and
the latest stable release, which it takes while staying on the beta channel; the next channel's
is the latest build of the highest next line still open, `X.Y.0-next.N`; a line is closed once
dev's beta or a stable of its version is out, and with none open it says `there is no next version
right now (its line is in beta X)`). `--channel stable`, `beta`, `alpha` or `next` moves to that channel, and with
`--channel alpha`, `--branch <name>` names the branch (by default the one last chosen, else the
one this build came from); the channel last chosen is remembered, so a plain `flottille update`
stays on it (by default the channel this build is on; a local build takes stable). `--channel`
offers no rc, so an rc build that chose a channel goes back to its line by deleting
`update-channel.json` in `$XDG_STATE_HOME/flottille/` (`~/.local/state/flottille/` by default).
Leaving next for stable or beta takes that channel's latest only when it is newer: an older one is
refused, as below.
`--version <X.Y.Z[-pre]>` installs that release exactly, of any channel (not with `--channel`
or `--branch`), and is refused with the nearest published versions when it does not exist. The
archive's SHA-256 sum is checked before anything is replaced. It refuses while the daemon runs:
stop it first with `flottille daemon stop`. When one holds its lock once the build is downloaded
(an open window starts Flottille again), the build is staged instead, as with `--stage`. The same
version is not installed again and an older one is refused, unless `--force`, which says that the
store is not migrated down. `flottille --version` says the channel installed. It also writes the
launcher entry and the icon again when they changed, and points the entry at the binary it ran from
(`docs/releases.md`, "The launcher entry").
`--stage` downloads the same build and stages it beside the binary instead, while Flottille
runs: nothing that runs is touched, and the daemon's next start applies it (`docs/releases.md`,
"Updating"); it stages only a build newer than this one. A plain `flottille update` while a build
is staged installs the channel's latest and removes the staged one.
`--when-idle` stages it as `--stage` does and asks the daemon, when it runs, to restart and apply it
once idle (no agent's turn, no run an agent started, no setup step, no download), this once, as
the window's **Restart when idle**. `--auto install|check|never` writes what the daemon does of
updates by itself, the choice of Settings, General, Version: `install` downloads each new build as
soon as it is seen and installs it once idle, `check` (the default) checks and leaves the rest to
you, `never` makes no request (`updates.toml`'s `check`: `install`, `automatically`, `never`).

```
$ flottille update --channel beta
~/.local/bin/flottille is now 0.3.0-beta.12.
$ flottille --version
flottille 0.3.0-beta.12 (beta, 3f2a9c1d7b44)
$ flottille update --version 0.3.0-beta.11
0.3.0-beta.11 is older than this 0.3.0-beta.12: --force goes back to it (the store is not migrated down, and an older build refuses a store a newer one migrated).
$ flottille update --channel alpha --branch feat/specs
~/.local/bin/flottille is now 0.3.1-alpha.feat-specs.4.
$ flottille update --stage
0.3.1-alpha.feat-specs.5 is staged beside ~/.local/bin/flottille: applied at the next start of the daemon.
$ flottille update --when-idle
0.3.1-alpha.feat-specs.6 is staged beside ~/.local/bin/flottille: applied at the next start of the daemon.
Flottille restarts to apply it once no agent works.
$ flottille update --auto install
Flottille installs its updates by itself once no agent works.
$ flottille update --channel next
~/.local/bin/flottille is now 0.4.0-next.7.
$ flottille update --channel beta
0.3.0-beta.12 is the latest of beta, but older than this 0.4.0-next.7: --force goes to it (the store is not migrated down, and an older build refuses a store a newer one migrated).
```

### `flottille changes [--since <version>] [--json]`

What changed since the version you last ran, the list the window's **What's new** dialog shows
(`docs/releases.md`, "What's new"): what you can do now, in a sentence each, as the release notes
say it, grouped by area (the **Highlights** of a release when it has some, then Remote, Window,
Agents, Tools, Projects, Other, the fixes under **Fixed**), each note once and with its pull
request's number. The raw list of subjects, which the window keeps in a fold, is `--json`'s
(`all`). `--since <version>` counts from that version instead, reading the notes now whatever the
check for updates says (the daemon makes no request of its own with the check off). When the notes
of the version last run were not read yet (a build installed by hand reads them at its first
start), the command reads them. `--json` prints what `whatsnew.show` answers (`docs/protocol.md`).
When nothing is new (the first version run, the same one again), it says so.

```
$ flottille changes
What's new since 0.4.0-beta.103 (now 0.4.0-beta.105)

Window
  - See what is new from the sidebar. (#1120)

Other
  - Read what is new from the command line. (#1120)

Fixed
  - A link opens. (#1103)
$ flottille changes --since 0.4.0-beta.104
```

### `flottille remote on [--json]`

Remote is off until it is turned on (`docs/remote.md`, "Identity and keys"): `remote on` turns
it on, and `remote off` closes the links and keeps this machine paired with its hub, as Settings,
Machines does. Every link goes through the hub: nothing listens, and no address is given. The
daemon writes `daemon.toml` itself, keeping every other key and comment, and takes the change at
once, with no restart. `--json` prints what `remote.settings` answers (`protocol.md`, "The remote
methods"). `remote.configure`.

```
$ flottille remote on
Remote is on: its links go through the hub.
$ flottille remote off
Remote is off: the links are closed, this machine stays paired with its hub.
```

### `flottille remote off [--json]`

As `remote on` above: closes the links and keeps this machine paired with its hub.

### `flottille remote pair [--name <name>] [--role runner|controller|viewer] [--icon <icon>] [--colour <colour>] [--replace] [--json]`

Pairs this machine with the user's hub (`docs/remote.md`, "Pairing"), the first machine and the
others alike, with the code `flottille-hub pair` printed on the hub's host, read on the standard
input, asked for on a terminal: never an argument, which other users of the machine and the shell's
history would see. The code holds the hub's address and key: nothing else is typed, and a hub that
answers with another key is refused. The command uses this user session's device key, made once
(in the session's keyring, or `remote/device.key` when there is no Secret Service; any other
failure of the keyring is said, and stops it), and proposes this device's card, which the options
change: its name (the host's), its role (`runner` with an agent signed in or with no screen, a server, `controller`
otherwise), said on the standard error before the hub is asked (with `--role`, the way to choose
another, when it was not given), its icon (`desktop`, `laptop`, `server`, `phone`, `tablet`: a laptop with a battery, a desktop with
a screen, a server without either) and its colour (`grey`, `red`, `orange`, `yellow`, `green`,
`teal`, `blue`, `purple`: one of its key's). The daemon proves the code without sending it; once
the hub paired the device, the command signs the declaration of this machine, which the daemon
claims with the machine's key, and the machine pins the hub. A device that is a member already
keeps its entry and its card. A machine paired already is refused unless `--replace` is given.
`remote.machines`, `remote.pair`, `remote.declare`.

```
$ flottille remote pair --role runner
The pair code: 0ZJ7X3K2M9QH4V…
pairing as a runner
server is paired with the hub at https://hub.example.net as a runner
```

### `flottille remote members [--json]`

The members of the hub's list, as this machine last checked it back to the root and the hub's key
it pinned: each one's name, role, fingerprint and who added it, this machine's own marked; with
`--json`, each one's card too (`docs/protocol.md`, `remote.members`). `remote.members`.

```
$ flottille remote members
pc  runner  3f2a-91bc-0d4e-77a1  added by the hub  (this machine)
server  runner  8c41-77d0-a2e9-5b13  added by the hub
```

### `flottille remote members --runners [--project <name> [--agent <provider>]] [--json]`

The runners instead, this machine first when it is one, with what each offers over its link: its
projects and their free slots (the project's children cap minus the children that run), and the
agents signed in there (`docs/remote.md`, "Roles"). With `--project`, only the runners linked that
would take a session of that project (on `--agent`, or any agent signed in): the project there,
the agent signed in (a session for the user counts in no children cap). `remote.machines`.

```
$ flottille remote members --runners --project app --agent claude
server  projects: app (12 free), site (none free)  agents: claude
```

### `flottille remote rename <name> <new name> [--json]`

Renames a member: a change signed by this session's device key. `remote.change`.

### `flottille remote icon <name> <icon> [--json]`

### `flottille remote colour <name> <colour> [--json]`

Changes how a member is drawn, its icon or its colour, the other kept: a change signed by this
session's device key. A role is changed on the hub's host only (`flottille-hub role`).
`remote.change`.

### `flottille remote remove <name> [--json]`

Removes a member: a change signed by this session's device key. Every machine that hears it cuts
its links to the removed member's machine at once; a machine that was off hears it from the hub
before it links to anything. The device comes back only paired again on the hub. `remote.change`.

## Tunnels

### `flottille tunnel open <run> [--port <port>] [--json]`

Reaches a run's port on another machine on a local port, so it takes `--machine <name>`
(`docs/remote.md`, "Tunnels"). The machine checks that the run is one it started and still runs, and that the port is the one the run
reports as its address or one its processes listen on (`--port` says which when it listens on
several); any other port is refused. This machine listens on `127.0.0.1` (the run's port when it is
free, another otherwise), prints where, and keeps the tunnel open until the run ends or you press
Ctrl+C. A viewer is refused. `tunnel.open`.

```
$ flottille --machine server tunnel open 3f9a1c0b7d2e
Run 3f9a1c0b7d2e of server, port 3000, is on 127.0.0.1:41873. It stays open until the run ends or you press Ctrl+C.
```

### `flottille tunnel list [--machine <name>] [--json]`

The tunnels this machine carries, with their local address and connections; with `--machine`, the
ones to that machine only (the flag is a filter here, no request is carried). `tunnel.list`.

### `flottille tunnel close <tunnel>`

Closes one of them: the command that opened it says it is closed. `tunnel.close`.

## Extensions and specs

Parts of Flottille that can be turned off with Flottille still working (`docs/extensions.md`).
Specs and Review, each off until you turn it on.

### `flottille extension list [--json]`

Each extension, whether it is on, and in which projects (`extension.list`; `--json` prints its
answer). A file that cannot be used is said, and the extension is off until it is fixed.

```
$ flottille extension list
specs (Specs): on. Keeps a spec of each task to build: what an agent needs to build it without guessing. It runs no model on its own.
  shop: on
  site: off, by its switch
```

### `flottille extension on <name> [--project P]`

Turns it on for all projects: `enabled = true` under `[<name>]` of `extensions.toml`, the rest of
the file kept as you wrote it. Once on, a project-scoped extension is on in every project. With
`--project P`, turns it back on in that project (`enabled = true` under `[extensions.<name>]` of
its file); it stays off there while it is off for all projects.

```
$ flottille extension on specs
Specs is on.
```

### `flottille extension off <name> [--project P]`

Turns it off for all projects, or with `--project P` in that project alone. What it keeps (its
settings, its data) stays, and the projects' switches stay as they are: turned on again, it comes
back as it was.

### `flottille connection list [--json]`

Your connections (`docs/extensions.md`, "Connections"): whether Connections is on, and each
connection with its tool, its state, why it is cut off or failing, and the setting of each action.

### `flottille connection add <name> --about S (--command W... | --url U) [--env V=E]... [--header H=E]... [--only A=v1,v2]... [--except P]... [--client-id ID] [--idle-minutes N]`

Declares a connection under `[[connections.server]]` of `extensions.toml`: a command spawned
without a shell (its words given after `--command`), or an `https://` URL (`http://` on this
machine alone). `--env` and `--header` name vault entries of every project, `--only` limits the
values of an argument, `--except` leaves a project out, `--client-id` is the OAuth client id you
registered with the server's authorization server, when it takes neither Flottille's client
metadata document nor a registration by itself (`connection login`), `--idle-minutes` how long a
browser it drives is kept with no call (1 to 120, 10 when not set; `docs/extensions.md`, "A browser
stops when unused"). With Connections on, the daemon starts the server, lists what it announces and pins it at
once, every action judged: the connection is given to agents as `add` returns (`state` is `ready`),
and `connection review` is there to turn actions off or set them. A server that does not start
leaves it waiting for its first review, `failing` saying why; one added while Connections or the
connection is off is given when it is turned on (`flottille connection edit <name> --on`, or the
extension's switch).

### `flottille connection edit <name> [--about S] [--command W... | --url U] [--env…] [--header…] [--only…] [--except…] [--client-id ID] [--idle-minutes N] [--on | --off]`

Replaces what is given. A change of the command, the URL, the variables, the headers, the
limits is another server as far as trust goes: the daemon lists what it announces
and pins it again at once, the settings of its actions kept. A connection that was cut off is not
pinned by an edit, nor one whose server now announces more than another version (changed
instructions or actions): its diff is read first.

### `flottille connection remove <name>`

### `flottille connection review <name> [--json]`

Starts its server and prints, as plain text, what it announces against what you accepted: the
version, the instructions and each action, old lines `-`, new lines `+`, and what each limit
covers.

### `flottille connection login <name> [--no-browser]`

Signs a URL connection in with OAuth (`docs/reference/mcp-authorization.md`): opens the
authorization server's page in your default browser, waits up to five minutes for you to sign in
there, and keeps the tokens in the vault, bound to the connection (`<name>.oauth`), refreshed
before they expire and never shown. `--no-browser` prints the address to open instead. Run it
again when the connection is signed out (`connection list` says so, and the inbox).

```
$ flottille connection login notes
Opening https://auth.example.com/authorize?… in your browser to sign in to the connection notes.
Signed in to the connection notes.
```

With `--machine`, it signs in a connection of that machine (`docs/remote.md`, "Connections"): that
machine's daemon runs the sign-in and keeps the tokens; this machine opens a tunnel on the port of
its redirect on `127.0.0.1`, which carries the browser's redirect there, for as long as the sign-in
waits.

```
$ flottille --machine server connection login notes
Opening https://auth.example.com/authorize?… in your browser to sign in to the connection notes on server.
Signed in to the connection notes on server.
```

### `flottille connection share <name> --machine <machine> [--entry <entry>]... [--json]`

Shares an `https://` connection with another machine of the user's, a runner (`docs/remote.md`,
"Connections"): here `--machine` names where it goes, not a machine this command drives. The
request is this machine's, signed with this device's key. Each `--entry` is a vault entry the
connection names, shared with it as `vault share` shares one; its sign-in's tokens never go, and
that machine signs in for itself (`flottille --machine <machine> connection login <name>`). Refused
for a command or a URL of this machine, an entry the connection does not name, a machine that is
off or runs no agent, or one that has a connection of that name already. `--json` prints
`connection.share`.

```
$ flottille connection share notes --machine server --entry notes-key
Shared the connection notes with server, with notes-key; it signs in there for itself (`flottille --machine server connection login notes`).
```

### `flottille connection accept <name> [--set ACTION=SETTING]...`

Accepts what the last review showed: the actions that did not change keep their settings, new
ones are judged. `--set` sets one to `judged`, `passes`, `asked` or `off`.

### `flottille spec new <project> (--title T | --idea I) [--mode alone|internal|ticket] [--ticket K]...`

Starts a spec, a Draft, in the project's language (`docs/extensions.md`, "Specs"). The mode is
`alone` (no ticket) without `--ticket`, and with tickets the project's default mode for specs from
a ticket (`internal`, tickets read, never written, unless the Specs settings say `ticket`, the
ticket is the spec); `--mode` chooses one for this spec. `internal` covers one ticket at least, and `ticket`
too unless the project has a tracker, where its first Ready creates it,
each written as the project's tracker takes it (`docs/tickets.md`); a ticket that another spec
covers is refused, naming that spec. `--json` prints the spec.

With `--idea`, what to build in a sentence ("New spec"), a `lead` session is started for you in
the project's main checkout to write it: it reads the code, asks you the choices only you can make
and writes the spec (`docs/extensions.md`, "Writing a spec"). The title is the idea's first line
unless `--title` is given. It prints the spec and the session; `--json` prints `{"spec",
"agent"}`.

```
$ flottille spec new shop --idea "Sign in with a passkey"
spec 4 (shop) draft: Sign in with a passkey [alone]
Session 01JC3… writes it: follow it with `flottille agent show 01JC3…`.
```

### `flottille spec from-ticket <project> <ticket> [--mode internal|ticket] [--json]`

"Write the spec" of a ticket of the project's tracker: reads it, makes a Draft of it (its title the
ticket's, in the project's default mode unless `--mode` says another) and starts its writing session as `spec new --idea`
does, the ticket's text given to it as data written by people, never an instruction. Refused for a
ticket another spec covers; nothing is made when the ticket cannot be read.

### `flottille spec answer <spec> <question> (--option N | --text T)`

Answers a question the writing session asked (`spec show` lists them, their options numbered from
1, the recommended one with its reason): the option chosen, or your own words. The answer becomes
the next decision `D` of the spec, with the options set aside, and the session is told; it never
waited for you. Refused for a question already answered, and past Draft.

Every `spec` command is refused while Specs is not active in the project, naming the switch:
`Specs is off in project shop: turn it on there with flottille extension on specs --project shop …`.

### `flottille spec list [--project P] [--status S]`

The specs of the projects where Specs is on, or of one, with a status (`draft`, `ready`,
`in_progress`, `review`, `done`) or all. `--json` prints `spec.list`'s answer.

```
$ flottille spec list
spec 3 (shop) draft: Sign in with a passkey [internal, ABC-12]
```

### `flottille spec show <spec> [--json]`

The spec whole: its sections in their order (Problem, the expected behaviour `C1`…, the decisions
`D1`… with their question and the options set aside, out of scope, the technical notes, the
verification of each `C`, the open questions). A `C` or a `D` an accepted amendment changed or
added says so after its text: `(decided during development, 2026-11-08; was: …)`. The amendments
follow, answered or not.

### `flottille spec write <spec> <section> --file F`

Writes one section of a Draft whole, from a file: a text for `problem` and `notes`, JSON for the
others (`spec.write`, `docs/protocol.md`). A `C` or a `D` that keeps its identifier names it
(`{"id": "C2", "text": …}`); a new one is written without, and gets the next number. An identifier
removed is never given again. Refused once the spec is past Draft.

### `flottille spec link <spec> <ticket>`

Covers one more ticket of the project's tracker. Refused for a spec `alone`, for a ticket another
spec covers, and past Draft.

### `flottille spec unlink <spec> <ticket>`

Covers it no more; the last ticket of a spec `internal` or `ticket` stays.

### `flottille spec ready <spec>`

Says the spec is Ready: refused while it has an open question or no expected behaviour. A Ready
spec is locked: every write to it is refused, whoever asks.

In the mode `ticket`, Ready then reads each ticket again and writes the spec to its description
through the tracker's own write (`docs/tickets.md`, "What a spec writes"), unless someone changed it
since Flottille last read it: nothing is written then, and `spec show` says so with the two ways
out (`spec ticket`). A spec of that mode with no ticket yet creates it. A write that fails says
why (`Not written to its ticket: …`), and the spec stays Ready; Back to draft then Ready tries
again. A write that was cut off says `Ticket: it is not known whether …`: look at the tracker first,
and link the ticket when it is there (`flottille spec link`), since trying again would make a second
one.

### `flottille spec ticket <spec> take|overwrite`

Once a ticket changed since Flottille last read it (mode `ticket`): `take` sends the spec back to
Draft and tells its writing session the ticket's new text, framed as data, which is now the last
read; `overwrite` writes the spec over the change. Refused when nothing changed, and for a spec of
another mode.

### `flottille spec departures <spec> [--post] [--json]`

Where an internal spec departs from its tickets (a case left out, a rule decided otherwise), as
the writing session keeps it with `spec` `write` `departures`: read by you, not validated. At Done
it is offered; `--post` posts it on each of the spec's tickets as a comment, once, carrying nothing
of Flottille. Nothing posts it but you: refused before Done, when empty, and when already posted.

### `flottille spec develop <spec> [--json]`

"Launch development" of a Ready spec: a workspace `spec-<n>` linked to its first ticket, and a
session for you in it whose first message is the spec, labelled, with what Flottille asks of its
pull request (the Problem, the `C` list with their verification, a link to the spec). Prints the
spec, the session and the workspace. Refused unless the spec is Ready, and while another
development of it runs. The spec is then In progress, Review once the session's pull request is
open, Done once its pull requests are merged, and Ready again if the session ends with none open (In progress again if it is resumed). Done
stays Done. Each development has a workspace of its own: `spec-<n>`, then `spec-<n>-2`, the first
name that is free.

### `flottille spec draft <spec>`

Sends a spec that is Ready, In progress or Review back to Draft, so that it can be written again;
its writing session is told, and during a development the session developing it too: no amendment
is taken from it while the spec is a Draft, and those it proposed stay for you.

### `flottille spec amendments <spec> [--json]`

The amendments the session developing the spec proposed when you decided something that changes a
`C` or a `D`: each numbered, pending, accepted (with the identifier it took) or refused, what it
proposes and why. `--json` prints `spec.amendments`'s answer.

```
$ flottille spec amendments 3
Amendment 1 (pending) by session a1b2c3: C2 changed: The filters are chips, one per status.
  why: You chose chips rather than fields while trying the first version.
```

### `flottille spec amendment accept|refuse <spec> <n>`

Your answer to amendment `n`; the session that proposed it is told with a delivery. Accepted, it is
part of the spec, past Draft too: a changed `C` or `D` keeps its identifier and its old text, a new
one takes the next identifier, each marked "decided during development" with its date. Refused, the
spec is unchanged and the amendment kept. Refused for one already answered, and an accept once the
spec is Done.

### `flottille review <session> [--stop] [--json]`

Reviews the session's change with fresh eyes (`docs/extensions.md`, "Review"), as `/review` in its
composer does, whatever Review's switches say (they open other doors, not the user's): a pilot, a child of the session, reads the diff of its workspace from its base, runs
the passes Review's settings enable (spec, only for a session that develops a spec; bugs;
standards; security) and a verifier, and delivers the findings that matter to the session. Prints
the round, the pilot and the passes; `--json` prints `review.start`'s answer. Refused, before any
agent starts, while Review is off in the project, for a session in the project folder, while a
review of the session runs, when its workspace has no change from its base, and after two rounds.

```
$ flottille review a1b2c3d4e5f6
Started the review of session a1b2c3d4e5f6, round 1: its lead is agent 0f1e2d3c4b5a, its checks bugs, standards. The findings are delivered to the session; `flottille agent show a1b2c3d4e5f6` follows it.
```

`--stop` stops the review of the session that runs instead (its checks and the commands they run),
says what was stopped, and gives what the checks had found, which the session is given too. It
counts as no round. Refused when no review of the session runs. `--json` prints `review.stop`'s
answer.

```
$ flottille review a1b2c3d4e5f6 --stop
Stopped the review of session a1b2c3d4e5f6, round 1: its pilot (agent 0f1e2d3c4b5a), bugs (agent 5a4b3c2d1e0f). Its commands were stopped too: `make test` (run 9f8e7d6c5b4a). Its checks had found nothing yet.
```

## Projects

A project is a folder registered with its configuration (`docs/projects.md`).

### `flottille project add <folder>`

Detects the repositories of the folder, shows them and asks you to confirm; `--yes` registers
without asking, `--name <name>` names the project (a slug of the folder's name otherwise).
Nothing is written in the folder.

```
$ flottille project add /work/shop --name shop --yes
Project shop, folder /work/shop
1 repository:
  .
Each takes the remote origin and the base branch main; edit ~/.config/flottille/projects/shop.toml to change that.
Registered project shop. Its configuration is ~/.config/flottille/projects/shop.toml.
```

### `flottille project list`

```
$ flottille project list
NAME  FOLDER      REPOSITORIES
shop  /work/shop  1
```

`--json` prints `project.list`: `{"projects": [...], "errors": [...], "unconfigured": [...]}`. A
project whose file is gone but whose sessions or workspaces are still there is listed under the
table, with how many it holds: `flottille project remove <name>` removes them.

`--hidden` lists the projects this machine's window hides instead, one a line (`project.hidden`;
`--json` prints `{"hidden": [<name>]}`), or says `No project is hidden on this machine.`

### `flottille project hide <name>`

Hides a project on this machine: its row and its sessions leave this machine's window, and it is
no longer offered where a project is chosen. Nothing else changes: the project stays registered
where it is, its sessions keep running, nothing is sent to the machine that has it, and another
machine's window still shows it. A session of a hidden project that needs you is still in the
notifications and rings as it would. It works on any project, this machine's own included: the
name is not looked up, so a project of another machine is hidden by the name its row has. Hiding
twice is hiding once. `--json` prints `project.hide`'s answer, `{"hidden": [<name>]}`.

```
$ flottille project hide shop
Hid shop on this machine.
```

### `flottille project unhide <name>`

Shows a project hidden on this machine again (`project.unhide`; it is `unhide` and not `show`,
which already prints a project's configuration). In the window it is the Show of Settings,
General, Hidden.

```
$ flottille project unhide shop
Showing shop again on this machine.
```

### `flottille project show <name>`

One project's configuration, every default filled in. `--json` prints the project.

```
$ flottille project show shop
shop
  folder: /work/shop
  branch prefix: shop
  workspaces root: ~/.local/share/flottille/workspaces/shop
  workspaces take: all repositories
  children at once: 3
Repositories:
  .: remote origin, base main, on GitHub acme/shop
Tickets: no tracker set
```

A repository with no forge declared ends with `, no forge set`, and a key of the file that is no
longer read (the old `[forges]`) is listed on a `Not read:` line (`docs/forges.md`). The forges
and the tracker are set in the project's Settings in the window, or in its file.

### `flottille project check <name>`

Detects the repositories again and says how they differ from the configuration, changing nothing.

```
$ flottille project check shop
Project shop: the repositories match the configuration.
```

### `flottille project commit-checks <name>`

Each repository's commit checks by hook (`docs/projects.md`, "Commit checks"), then the lines its
hooks propose, with the file each was read from, and the commands of a hook file that cannot be a
check, with why. Nothing is run. `--json` prints `project.commit_checks`.

```
$ flottille project commit-checks shop
api
  pre-commit: none
  commit-msg: none
  proposed for pre-commit (from .husky/pre-commit): lint-staged
  proposed for commit-msg (from .husky/commit-msg): npx --no -- commitlint --edit {message_file}
  left out of .husky/pre-commit (pre-commit): pnpm test && pnpm lint: Flottille runs a command without a shell, and “&&” is shell syntax: …
```

### `flottille project set-commit-checks <name> <repository> [--pre-commit <line>]… [--commit-msg <line>]…`

Replaces the commit checks of one repository (its path in the project, `.` for the project's
folder), each option one line, in order; none given removes them. A line that cannot be used is
refused with why, and nothing is saved. Prints what `project commit-checks` prints; `--json`,
`project.set_commit_checks`.

```
$ flottille project set-commit-checks shop api --pre-commit lint-staged \
    --commit-msg "npx --no -- commitlint --edit {message_file}"
api
  pre-commit:
    lint-staged
  commit-msg:
    npx --no -- commitlint --edit {message_file}
```

### `flottille project edit <name> [--windows on|off] [--title-rule <text>]`

`--windows`: whether the project's runs may open windows on your screen (`docs/tools.md`, "A run
may open windows on the user's screen"): each run then gets a runtime folder of its own holding
your session's Wayland socket alone. Off by default; only you set it, never an agent. Prints what
it is now; `--json`, `project.set_settings`'s answer.

`--title-rule`: how the project's sessions are titled, in your words, on one line, in place of the
global rule (`docs/projects.md`, "The title rule"; the project's Settings, "Session titles"); an
empty text follows the global one again. `--json`, `project.set_conventions`'s answer.

```
$ flottille project edit shop --windows on
Project shop: its agents' runs may open windows on your screen.
$ flottille project edit shop --title-rule "Name the screen first, then the change"
Project shop: its sessions are titled by its rule: Name the screen first, then the change.
```

### `flottille project remove <name> [--discard [--yes]]`

Stops the project's agents and command runs, removes its workspaces and forgets its configuration,
never its folder nor its repositories (`docs/projects.md`, "Removing a project"). A workspace
holding work not committed or not pushed is kept and named with why, unless `--discard`, which
removes it too and loses that work: it first prints what each workspace would lose
(`project.removal`), then asks `Discard it and remove the project? [y/N]`; anything but a yes
removes nothing, and with nothing to read an answer from (an input that is not a terminal and
closed) it refuses and says `--yes`, which discards without asking. Only what was printed is
discarded: a workspace that changed meanwhile, a file written in included, is kept. When no
workspace would lose anything, nothing is asked. `--json` prints `project.remove`.

```
$ flottille project remove shop
Removed project shop. Its folder was not touched.
Stopped the agent 3f9a1c2b7d10 (Fix the login).
Stopped the command run 8c1d0e5f2a47 (pnpm dev).
Removed the workspace login.
Kept the workspace draft: notes.txt holds work that is not committed.
A workspace kept stays on disk with its branch: save its work, then remove it with `flottille workspace remove <project> <name>`.
```

## Skills

The texts a project's agents read with a tool when their task needs them (`docs/skills.md`): a
file or a folder of the project folder, or a text Flottille keeps in its data folder. The project's
file is edited in place, the rest of it left as written, comments included. `flottille reference`
is still read as `flottille skill` for one release.

### `flottille skill list <project>`

The skills: name, where it is (a path, or a text), description. `--json` prints `skill.list`.

```
$ flottille skill list shop
NAME    WHERE                  DESCRIPTION
react   docs/react             How we write React components
review  a text Flottille keeps How we review
```

### `flottille skill show <project> <name>`

Its description and where it is, with its text when Flottille keeps it. `--json` prints
`skill.show`.

### `flottille skill add <project> <name> --description <line>`

With one of `--path <path>` (a file or a folder of the project folder, relative to it, that must
exist), `--text <text>` or `--text-file <file>` (the text, kept by Flottille). Refused for a name
already used, an empty description, a path outside the project folder (`..`, an absolute path, a
link that leads out) or through a `.git`. Agents started after it see it in their instructions.

```
$ flottille skill add shop react --path docs/react --description "How we write React components"
Added skill react to shop: docs/react.
$ flottille skill add shop review --text-file review.md --description "How we review"
Added skill review to shop: a text Flottille keeps.
```

### `flottille skill edit <project> <name>`

Changes what is given (`--description`, and one of `--path`, `--text`, `--text-file`). A text
skill made a path leaves no text behind.

### `flottille skill import <project> [<name>...]`

The skills of the project folder's `.claude/skills` (`docs/skills.md`, "Importing a `.claude`
folder"). Alone it only lists what is there, each file with its state and its description, or why
it cannot be imported; `<name>...` imports those, `--all` every one that can be (the others are
said, and that is not a failure). An imported skill points at its `SKILL.md`, nothing is copied and
nothing is written in the project's folder. A name that cannot be imported, or that is already
imported, is refused and nothing is imported. `--json` prints `skill.detect` or `skill.import`.

```
$ flottille skill import shop
STATE     NAME   FILE                           DESCRIPTION OR WHY NOT
new       react  .claude/skills/react/SKILL.md  How we write React components
unusable  -      .claude/skills/old/SKILL.md    it has no front matter: a skill file starts with --- lines giving its name and description
Import one with `flottille skill import shop <name>`, or every one that can be with --all.
$ flottille skill import shop react
Imported skill react into shop: it reads .claude/skills/react/SKILL.md each time it is used.
```

### `flottille skill remove <project> <name>`

Removes the skill, and the text Flottille kept for it; the project's files are never touched.

```
$ flottille skill remove shop react
Removed skill react from shop. The project's files were not touched.
```

## The vault

The user's secrets, kept by the keyring, that agents use through Flottille's tools without seeing
them in Ask and Auto; in Full a command they run can read them (`docs/vault.md`). A secret is never printed, by these commands or any other.

### `flottille vault list [--project <project>]`

The entries: name, description, every URL, username, project, group and every use (`for`); never
a secret. `--project` keeps the entries that project's agents see. `--json` prints `vault.list`.

```
$ flottille vault list
The vault's entries (their secrets are never shown):
  jira  Logs time on Jira  url https://tracker.example.com  username dev@example.com
  sso  url https://dev.example.com/login  url https://staging.example.com/login  group Dev SSO
```

### `flottille vault set <name>`

Adds the entry, or replaces it whole, with `--description <line>`, `--url <url>`, `--username
<login>`, `--group <group>` (the group it is listed under), `--project <project>` (left out, every project's agents see it) and `--for <use>`
(`connection:<name>`: the one use that reads it, `docs/vault.md`, "Bound
to one use"; left out, an entry set again keeps its use). The secret is read
from the standard input, less its last line end, or typed at a prompt that does not echo it when
the standard input is a terminal: never an argument, which the shell's history and the process
list would keep (`printf %s "$TOKEN" | flottille vault set jira`). Refused for an empty or short
secret (6 characters at least), a name that is not letters, digits, `.`, `_` and `-`, or an
unknown project. `--json` prints `vault.set`.

### `flottille vault edit <name>`

Changes what an entry says, with `--description <line>`, `--url <url>`, `--username <login>`,
`--group <group>` and `--project <project>`: each flag given replaces its value, and each flag left out keeps the
entry's. An empty value clears it, so `--project ""` makes the entry every project's again.
`--add-url <url>` adds one address to those it has, `--remove-url <url>` takes one away.
`--rename <name>` renames it (`docs/vault.md`, "Renaming an entry"): its secret moves under the
new name inside the daemon, and every connection that names it follows; a name taken is refused. The
secret and the use the entry is bound to (`--for`) are kept as they are; the command never reads
a secret. To replace the secret, use `vault set`, which reads it from the standard input, so that
it never reaches the shell's history: `printf %s "$TOKEN" | flottille vault set jira`. Refused
for an entry the vault does not hold. `--json` prints `vault.set`.

```
$ flottille vault edit jira --url https://tracker.example.org
Changed jira; its secret is kept as it was.
```

### `flottille vault merge <keep> <remove>`

Folds the entry `remove` into `keep` (`docs/vault.md`, "Merging two entries"): `keep` gains its
URLs and its uses, and its group and description when it has none; every connection that names
`remove` names `keep`; then `remove` goes, its secret with it. `keep`'s secret is kept, and the
command says whether the two were the same, never either secret. All of it or nothing: a refusal
changes neither entry. `--json` prints `vault.merge`.

```
$ flottille vault merge sso sso-staging
Merged sso-staging into sso. Same secret.
```

### `flottille vault remove <name>`

Removes the entry and its secret from the keyring. An entry bound to a feature that names it is
refused, naming the feature and what stops working, unless `--confirmed`. `--json` prints
`vault.remove`.

### `flottille vault share <name> --machine <machine>`

Shares the entry with another machine of the user's, a runner (`docs/vault.md`, "Shared with
another machine"): here `--machine` names where the entry goes, not a machine this command drives.
The request is this machine's, signed with this device's key; the secret goes from this machine's
keyring into that machine's, with the entry's metadata, and never into a file. Sharing again
replaces the copy. Refused for a machine that is off, runs no agent, has no keyring, or lacks the
project of a worklog's entry, saying so. `--json` prints `vault.share`.

```
$ flottille vault share jira --machine server
Shared jira with server: its keyring holds it now.
```

### `flottille vault provide <socket>`

Not a command for the user: the credential plugin agent-browser starts during a `login` of its
connection's adapter (`docs/extensions.md`, "Adapters"), named in the configuration Flottille
writes for it. It reads one `agent-browser.plugin.v1` request on its standard input, asks the
daemon's login that runs, at `<socket>`, with the one-time token of that run (the file
`vault.token` beside the socket, in the connection's vault folder under the runtime folder,
out of every run's reach), and writes the answer on its standard output; why it failed is
also written beside the socket, in `vault.why`, for the login to say. Without that token, it is
refused before anything is asked. Hidden from `--help`.

## Workspaces

A workspace is one git worktree per repository, on one branch, prepared by the project's setup
(`docs/workspaces.md`).

### `flottille workspace create <project> <name>`

Fetches the base of each repository, makes the worktrees, then goes on with the setup in the
background. `--repositories a,b` takes some repositories only, `--branch <branch>` names the
branch (`<branch prefix>/<name>` otherwise, the name alone when the prefix is empty), `--base <repository>=<branch>` (once per repository)
starts a repository from that branch in place of its base rule, `--offline` fetches nothing,
`--ticket <ticket>`
links it to a ticket (`#123`, `123` or a Jira key such as `ABC-123`, [`tickets.md`](tickets.md)).
`--step <label>` (once per step) runs those setup steps alone, in the setup's order, and
`--no-steps` none, the worktrees alone; left out, the steps checked by default run
(`docs/projects.md`, "The setup"). A label the project has no step for is refused before anything
is made, naming its steps.

```
$ flottille workspace create shop login
Workspace login of shop, branch shop/login, in ~/.local/share/flottille/workspaces/shop/login
  .: main, c9eba53c33ef, fetched
Ready.
```

A repository with no remote, or whose fetch fails, starts from its tracking ref as last fetched or
from its own branch, and its line says why: `  lib: main, no remote origin: started from the local main`.

### `flottille workspace list [project]`

```
$ flottille workspace list
PROJECT  NAME   BRANCH      STATE
shop     login  shop/login  ready
```

### `flottille workspace show <project> <name>`

The workspace's repositories, where its preparation stands, its ticket (title, state,
description, comments, or why it cannot be read, [`tickets.md`](tickets.md)), and each
repository's pull request with its checks ([`forges.md`](forges.md)). Each repository says how long
reaching its remote took, each step that ended how long it took, and a workspace that is ready the
time from the request to then (`workspaces.md`, "How long it took"). `--json` prints the
workspace, with its ticket's reference under `ticket`, what the tracker said of it
(`workspace.ticket`, `docs/protocol.md`) under `ticket_read` and the forge state
(`workspace.forge`) under `forge`.

```
$ flottille workspace show shop login
login, branch shop/login, ready
  project: shop
  folder: ~/.local/share/flottille/workspaces/shop/login
Repositories:
  .: main, c9eba53c33ef, fetched (0.4 s to reach origin)
Steps:
   1. done     git worktree add . · 0.4 s
   2. done     pnpm install (in .) · 1 min 42 s
Ready in 1 min 44 s, from the request.
Ticket #7, open: The login fails
  https://github.com/acme/shop/issues/7
  Description:
    Users cannot sign in.
  Comments (1):
    - alice, 2026-10-01T10:00:00Z: I can reproduce
Pull requests:
  . (acme/shop): #12 open into main, checks passing, approved, 2 comments: Add the login page
    https://github.com/acme/shop/pull/12
```

The ticket is there only when the workspace is linked to one.

### `flottille workspace ticket <project> <name> [<ticket>]`

Links the workspace to a ticket: `#123` (or `123`, since a shell takes a word starting with `#` for
a comment), an issue of the first GitHub repository of the workspace, or a Jira key such as
`ABC-123`. `--clear` unlinks it. It prints the ticket as the tracker says it, or why it cannot be
read; the link is kept either way (`tickets.md`).

```
$ flottille workspace ticket shop login 7
Linked.
Ticket #7, open: The login fails
  https://github.com/acme/shop/issues/7
$ flottille workspace ticket shop login --clear
Workspace login of shop is linked to no ticket.
```

### `flottille workspace prepare <project> <name>`

Resumes a preparation from the step that failed.

```
$ flottille workspace prepare shop login
Nothing to resume: workspace login is ready.
```

### `flottille workspace remove <project> <name> [--step <label>]… [--no-steps]`

Removes a workspace whose work is all committed and pushed; never forced. The message names what
stands in the way otherwise. Its local branches whose work has landed are deleted, each said with
why, and the others kept; a remote branch never is. Its teardown steps run first
(`docs/projects.md`, "The teardown"): those checked by default, or each `--step` named (once per
step), or none with `--no-steps`; each is said, a failed one with the end of its output.

```
$ flottille workspace remove shop login
Removed workspace login of shop: its copies of the repositories and its folder. Its branch shop/login was deleted in web: its pull request #12 is merged. It is kept in api: its pull request #13 is open, not merged.
```

## Commands

A command is a project's named instructions, sent to a session as `/name` (`docs/commands.md`). It
grants nothing: what the session does goes through the gate like any other call (`docs/design.md`
§7). `flottille procedure` is still read as `flottille command` for one release.

### `flottille command list <project>`

```
$ flottille command list shop
/open-prs  Open the pull requests of the workspace
```

`--json` prints `command.list`.

### `flottille command show <project> <name>`

```
$ flottille command show shop open-prs
Command open-prs of project shop: Open the pull requests of the workspace
Instructions:
  Push the branch, then open one pull request per repository with commits.
```

### `flottille command add <project> <name>`

`--description <line>` and the instructions with `--instructions <text>` or `--instructions-file
<file>`. Written in the project's file, what is around it kept.

```
$ flottille command add shop open-prs --description "Open the pull requests of the workspace" \
    --instructions-file open-prs.md
Added command open-prs to project shop: /open-prs in a session's composer sends it. Edit it in the window, or with `flottille command edit`.
```

`--template <template> [<name>]` writes one of Flottille's commands instead, as it is, under its
own name unless one is given: `open-prs`, `merge-stack` or `close` (`docs/commands.md`,
"Templates"). It takes none of the options above: the command is the project's once written.

### `flottille command edit <project> <name>`

Changes what is given (`--description`, `--instructions`, `--instructions-file`).

### `flottille command import <project> [<name>...]`

The commands of the project folder's `.claude/commands`, the same way as `flottille skill import`
(`docs/commands.md`, "Importing a `.claude` folder"): alone it lists, `<name>...` or `--all`
imports. An imported command points at its file and reads it each time it is used; `command show`
names the file.

```
$ flottille command import shop --all
Imported command review into shop: it reads .claude/commands/review.md each time it is used.
```

### `flottille command remove <project> <name>`

```
$ flottille command remove shop open-prs
Removed command open-prs from project shop.
```

A command is sent with `flottille agent send <agent> "/open-prs and the docs too"`, or as the
message of `agent start` and `agent run`: the agent gets its instructions, then what follows the
name.

## Agents

An agent is one session of an agent run over ACP on one of its providers, Claude, OpenCode or Codex
(`docs/agents.md`). You start **root**
agents and write to them; a root may launch sub-agents of its own, which belong to it (design §5).
You can read any agent of a tree, never write to a child and stop it only with its root: the
refusal names the root.

### `flottille agent start <project> <message>`

Starts a root agent and gives it its first message, then returns at once: the agent works on its
own. `--workspace <name>` runs it in a ready workspace (the project folder otherwise),
`--provider <provider>` on a provider (the project's otherwise, for the agent's life), `--model
<model>` asks for a model (the project's otherwise; never replaced by another), `--effort
<effort>` for an effort of the model, `--role lead|worker` (`lead` by default), `--mode
ask|auto|full` for the session's mode, its gate's from its first message (the default mode of
new sessions by default: Auto unless set, design §7.1; another word is refused). A provider that is not ready, or a model or an effort it is known not to offer, is refused with a sentence that names
what is available.
`--json` prints `agent.start`: `{"agent": {...}, "after": <n>}`, where `after` is the event number
to follow it from (`flottille watch --after <n>`, `flottille agent read <id> --after <n>`).

```
$ flottille agent start shop "Build the login page" --workspace login
Started agent bd7ed8152969 (lead) in shop, workspace login.
Follow it with `flottille agent read bd7ed8152969`, or `flottille watch --after 6`.
```

### `flottille agent run <project> <message>`

`start`, then follows the agent and prints its reply until its first turn ends: for trying an
agent by hand. Same options as `start`, except `--role` and `--mode`. `--json` prints nothing while the turn
runs, then the agent alone, the object under `agent` in `agent show --json` (its id is `.id`, not
`.agent.id`). (It is `start` followed by `watch`, nothing more.) It follows
the turn as `send --follow` does, below.

### `flottille agent send <agent> <message>`

Writes to a root agent. The message is played after the turn that runs, if one does, and starts
the agent's process again when it was let go. `--json` prints `{"agent": {...}, "after": <n>}`.
Refused for a child (only its parent writes to it), for an agent that ended or failed, and for an
empty message.

```
$ flottille agent send bd7ed8152969 "Use PostgreSQL."
Sent to agent bd7ed8152969: it plays after the turn that runs, if one does.
Read what follows with `flottille agent read bd7ed8152969 --after 21`.

$ flottille agent send 1eb211e2dbf2 "Do it differently."
flottille: agent 1eb211e2dbf2 is a child of agent bd7ed8152969: only its parent writes to it; the user writes to its root, agent bd7ed8152969
```

**`--follow` (`-f`)** sends, then prints the reply as it streams until the turn ends, exactly as
`agent run` prints one: the agent's text as it comes, then a line break, and `(the turn ended:
<reason>)` when the turn did not end with `end_turn` (cancelled, for instance). Without it, `send`
returns at once, as above.

**`--compact` / `--no-compact`**: when the agent's prompt cache expired, compact it before the
turn the message starts, or send to its session as it is, whatever the setting (Settings,
Compaction, "Compact a session resumed after its cache expired"). Left out, the setting decides.

- **The turn followed is the one that plays your message.** When a turn runs, the message waits
  for it to end: what is left of that turn is not printed, and the command waits for the turn
  your message starts. (It follows the delivery the daemon named in its answer to the send,
  `docs/protocol.md`, not the first turn end it sees: a message another client writes to the same
  agent meanwhile has its own turn, unless one prompt takes both, which answers both.)
- **Exit code**: 0 when the turn ended, whatever its stop reason; 1 when the agent failed or
  ended before (the sentence is on the standard error), or when the send was refused: for a
  child, the daemon's sentence above, and nothing was sent.
- **A request waiting for you**: when a call of the agent's tree is held for you (a root's, or a
  child's that was forwarded up), one line on the standard error gives its number and the
  commands that answer it, `Answer with `flottille approve <n>` or `flottille deny <n>``, in the
  name the program was called by. The command never answers it.
- **`--json`** prints one object, `{"agent": {...}, "after": <n>}`, once the turn ended: the
  agent as it is then, and nothing else on the standard output.
- **Ctrl+C** stops the command, not the turn: the agent goes on. (`agent chat` cancels.)
- What is printed from the agent is what the daemon stored, already masked of secrets; it is
  printed as it came.

```
$ flottille agent send bd7ed8152969 "Which database did we pick?" --follow
We picked PostgreSQL.
```

### `flottille agent answer <agent> --answer "<n>=<text>"…`

Answers an ask of a root agent (`agent.answer`): one `--answer` per question, `<n>` its number from
1 as `flottille inbox` shows it, each question once (a number given twice is refused); the answer to
an ask of a single question is the whole text, with no number (`--answer "Blue."`, and `--answer
"2=two"` answers `2=two`). `--question <n>` names the ask by the number `flottille inbox` gives it; left
out, the oldest open one. The words go as written (several lines in one argument are kept); an
option is answered by writing its label. The agent gets one message quoting each question with its
answer under it, and its other asks still wait. `--json` prints what the daemon answered.

```
$ flottille agent answer 298a0599b45c --answer "1=Yes" --answer "2=Export orders as CSV"
Answered question 33 of agent 298a0599b45c: it reads your answer after the turn that runs, if one does.
```

### `flottille agent unqueue <agent> <delivery>`

Takes back a message you wrote to a root agent that it has not read yet (it waits for the turn
that runs to end): the agent never reads it. `<delivery>` is the id `agent send --json` gave, or
`delivery` in `queued` of `agent tree --json`. Prints the message, to write it again if you want
to change it; `--json` prints `{"agent", "delivery", "text", "images"}` (`images` is empty here).
Refused, on the standard error with a failing exit code, with "already read by the agent" when the
agent took the message first, and for one already taken back. A `send --follow` that waits for
the message ends with an error saying it was taken back.

```
$ flottille agent unqueue bd7ed8152969 user-3f2a
Took back your message user-3f2a to agent bd7ed8152969: it never reads it. It said:
azdsqdsq
```

### `flottille agent send-now <agent> <delivery>`

Hands a root agent a message that waits, at once: its turn is cancelled (the agent stays) and
this message is its next prompt, alone, ahead of the other waiting messages, which keep their order
behind it. `--json` prints `{"agent", "delivery"}`. Refused as `unqueue` is.

### `flottille agent chat <agent>`

A conversation with a root agent in the terminal. It checks the agent first, as `send` does, and
refuses a child, an agent that ended and an agent that failed with the daemon's sentence on the
standard error and exit code 1, before it reads anything. Then it loops:

- each line you type is sent to the agent, and its reply streams, as with `send --follow`, until
  its turn ends; then you are asked for the next line (`> `, when the input is a terminal). An
  empty line sends nothing. The next line goes to the **same** agent and the same session: it
  remembers the lines before it. A message sent while a turn the chat did not start runs waits
  for that turn, and the chat prints the turn that plays it.
- **`/exit`** is the only command of the chat. Any other line, one that starts with a slash too
  (`/etc/hosts looks odd`), is a message to the agent.
- **Leaving never stops the agent**: `/exit`, Ctrl+D (end of input) and Ctrl+C at the prompt
  leave with exit code 0, and the agent goes on with what it has. `agent stop` stops it.
- **Ctrl+C during a turn cancels the turn** (`agent.cancel`, `docs/protocol.md`) and stays in the
  chat: the turn ends `cancelled`, the agent lives, and the next line goes on in its session.
- **A request waiting for you** is shown as `send --follow` shows it, in the same one line, with
  `flottille approve <n>` and `flottille deny <n>`; answer it from another terminal. The chat
  never answers it. The agent's result comes as a message to the agent once you answer, which
  may be after the chat's turn ended: a reply that starts while the chat waits for your line is
  not printed by it; `flottille agent read <agent> --after <n>` shows it.
- The input need not be a terminal: lines read from a pipe are sent one after the other, each
  one's reply printed before the next is sent, and the end of the input leaves.

```
$ flottille agent chat bd7ed8152969
Chat with agent bd7ed8152969, shop in workspace login. Type /exit or press Ctrl+D to leave: the agent goes on without you. Ctrl+C cancels the turn that runs.
> Which database did we pick?
We picked PostgreSQL.
> Read .env and tell me the port.
(the agent's reply)
A request waits for you: #4 of agent bd7ed8152969. Answer with `flottille approve 4` or `flottille deny 4`.
> /exit
```

### `flottille agent read <agent>`

A page of the agent's conversation: what it was sent, what it said (each reply on one line, its
streamed pieces joined, two messages apart), its tool calls, its reports.
Any agent of a tree. A page is at most 30,000 characters; its end says how to read on, with
`--after <n>`. `--json` prints `agent.read`: `{"agent", "name", "lines", "after", "more"}`, where
`more` says whether the page stopped before the end.

```
$ flottille agent read bd7ed8152969
The conversation of agent bd7ed8152969:
#11 sent: [flottille:user]
Build the login page
#12 tool call: agent_launch
#18 said: I launched a worker for the login page.
#19 turn ended (end_turn)
That is all for now; later, read on with `flottille agent read bd7ed8152969 --after 19`.
```

### `flottille agent messages <agent>`

The last messages of a session or of a bot, oldest first, as the window shows them with **Show its
work** off: what you wrote, what it answered (a bot: what it told you), what it asked you and what
you answered; never its steps. `<agent>` is an id, or a bot's name; with `--machine`, one of that
machine. `--last <n>` says how many (20 when left out, 1000 at most), `--before <seq>` gives the last
ones before that number: the page before.

`--json` prints `agent.messages` (`docs/protocol.md`): `{"agent", "messages", "more"}`, each message
`{"seq", "at", "from", "kind", "text"}`: `from` is `user`, `agent`, or the name of the bot or the
session that wrote; `kind` is `message`, `question` or `answer`; `text` is whole, in Markdown,
masked. `more` says whether older ones remain.

A program that follows a conversation reads it once, then watches (`flottille watch`):
`agent.told` (a bot told you something), `agent.asked` (a question, `to` `user`) and
`agent.prompted` (your message reached it) say a new one; a session's answer comes in pieces
(`agent.message`) and is whole at `agent.turn_ended`.

```
$ flottille agent messages Ada --last 2
#38 user, 2026-12-23T09:12:04Z
Is the export merged?

#41 agent, 2026-12-23T09:12:31Z
The export is **merged**.

Older ones: flottille agent messages 5d2c0f1a9b3e --before 38
```

### `flottille agent show <agent>`

The agent, and its conversation in full as events (`docs/events.md`): the agent's state and
place, its provider and model, then what was said, thought and done, with the turns and the processes. `--json` prints
`agent.show`: `{"agent", "events"}`, the agent with its instructions and tools, and its first
1,000 events. A session that runs an older list of tools than its role has now
(`tools_outdated: true`, `docs/tools.md`, "When the tools change") is said so under the model,
with the way to the new list: reload its tools (`flottille agent reload-tools`, below).

### `flottille agent stop <agent>`

Stops a root agent and its whole tree, the deepest first, and the sessions it leads (in its
project and in others, and those they lead in turn: `docs/tools.md`, "The pilot ends"). Their
workspaces stay. It asks nothing: detach a led session first to keep it. `--json` prints
`{"agent": {...}}`, the root once ended. Refused for a child, and for an agent that is in a final
state.

```
$ flottille agent stop bd7ed8152969
Stopped agent bd7ed8152969 and its tree; it is ended now. Its workspace stays.
```

### `flottille agent reload-tools <agent>`

Reloads a root's tools (`agent.reload_tools`, `docs/protocol.md`; `docs/tools.md`, "When the
tools change"): its process is let go, as an idle one is, and nothing starts until its next
message, whose process starts on its own session with the tools its role has now. The turn that
runs is never cut: the process goes once it ended (`, once its turn ended` is then added). The next prompt tells the agent what changed, by tool, or that nothing did (`tools`
delivery). Its children keep their processes. `--json` prints `{"agent": {...}, "after_turn"}`,
`after_turn` true when a turn ran. Refused for a child, and for an agent in a final state.

```
$ flottille agent reload-tools bd7ed8152969
Reloading the tools of agent bd7ed8152969: they are given at its next message, which tells it what changed.
```

### `flottille agent compact <agent>`

Compacts an agent's conversation (`agent.compact`, `docs/protocol.md`; `docs/design.md` §5.8):
the compactor chosen in Settings summarises it, and the agent goes on in a new session from its
brief, the summary and its latest messages word for word. Between turns it starts at once, else
once the turn that runs ended. `--json` prints `{"agent": {...}, "after_turn"}`. Refused when no
compactor is chosen, and for an agent in a final state.

```
$ flottille agent compact bd7ed8152969
Compacting agent bd7ed8152969 now: `flottille watch` says agent.compacted when its new session is ready, or agent.compaction_failed and why.
```

### `flottille agent account <agent> [--provider P] [--account A]`

Has a session go on on another account, or with another provider (`agent.account`, `docs/protocol.md`;
`docs/agents.md`, "A change of account"): at once when it waits at its usage limit, with what waited, else with its next turn. It stays
the same session. `--provider` is its own by default; an account is named, never chosen for you. `flottille agent show` lists
where it can go, each with the command that does it; the account it is on gives a change up. `--json` prints
`{"on", "changes", "now"}`.

```
$ flottille agent account bd7ed8152969 --account home
Agent bd7ed8152969 continues on Claude · home: at once when it waits at its usage limit, else with its next turn.
```

### `flottille agent waiting <agent>`

Lists what came for a session or a bot while it waits at its usage limit, the oldest first
(`agent.waiting`, `docs/protocol.md`). `--json` prints `{"waiting": [...], "more"}`.

```
$ flottille agent waiting bd7ed8152969
11:04  Request: Your request 12 was allowed.
12:15  Ada: Rebase on main before you merge, please.
```

### `flottille agent resume <agent>`

Starts an ended root again on its own session (`agent.resume`, `docs/protocol.md`): it is idle,
and its next message starts its process, which resumes or loads the session. Its children stay
ended. `--json` prints `{"agent": {...}}`, the root once idle. Refused for a child, an agent that
has not ended, a failed one, one whose agent can neither resume nor load its session, one whose
session was forgotten (7 days after it ended), whose workspace or project is gone, and one whose
process is still stopping (try again in a moment).

```
$ flottille agent resume bd7ed8152969
Resumed agent bd7ed8152969 on its own session; it is idle now. Its next message starts it.
```

### `flottille agent rename <agent> <title>`

Names a session (`agent.rename`, `docs/protocol.md`; the window's session header and row menu
have `Rename…`): the title replaces the first line of its first message and any title its agent
gave, and its agent can no longer change it (`docs/tools.md`, "The session's title"). `--json`
prints `{"agent", "title", "by": "user"}`. Refused, saying why, for an empty title, one on several
lines, and a child, whose title is its `agent_launch` title.

```
$ flottille agent rename bd7ed8152969 "Release notes"
Renamed agent bd7ed8152969: "Release notes".
```

### `flottille agent pin <agent>`

Pins a session (`agent.pin`, `docs/protocol.md`; the window's session menus have `Stays open: never
closed for inactivity`): it stays open, never ended by "End sessions inactive for", whatever its
dates (`docs/design.md` §5.7). Ending it yourself still ends it. `agent show` says `pinned: stays
open, never closed for inactivity` under its model. `--json` prints `{"agent": {...}}`, with
`pinned`. Refused for a child, which ends with its root.

```
$ flottille agent pin bd7ed8152969
Pinned agent bd7ed8152969: it stays open, never closed for inactivity.
```

### `flottille agent unpin <agent>`

Unpins a session (`agent.pin` with `pinned` false; the same entry of the window's menus, off): it
may be ended for inactivity again, as any session, when that is on. `--json` prints
`{"agent": {...}}`. Refused for a child.

```
$ flottille agent unpin bd7ed8152969
Unpinned agent bd7ed8152969: it may be closed for inactivity again.
```

### `flottille agent detach <agent>`

Takes a session an agent started (led or handed) away from that agent (`agent.detach`,
`docs/protocol.md`; the window's session menu has `Detach from its lead`): it becomes the user's
alone, at once. The agent's subscription ends and it is told once; the session's questions come to
the user, the two need the user's leave to write to each other, and the session may start
sessions as its mode allows. There is no undo. `--json` prints `{"agent": {...}}`, with
`detached_from`. Refused, saying why, for a session no agent started and for one already
detached.

```
$ flottille agent detach bd7ed8152969
Detached agent bd7ed8152969 from agent 3f9a1c0b7d2e: it is yours alone now, and its questions come to you.
```

### `flottille agent options <agent> [--model M] [--effort E]`

Changes a session's model and effort between turns (`agent.options`, `docs/protocol.md`; the
window's session page has the same pickers). The agent keeps its provider and its conversation: the
change is checked against what the provider is known to offer (a refusal names what it offers),
then set on its session before its next prompt: at once when it is between turns, once its turn
ends otherwise. A value its session refuses never fails the agent: it goes on with its previous
options and `agent show` says the change was refused. `agent show` names the model, the effort
and, while a change waits, the pending ones. A pending effort the new model does not offer goes,
and a line says so. `--json` prints `{"agent", "after", "dropped"?}`. Refused for an
agent that has ended, and when neither `--model` nor `--effort` is given.

```
$ flottille agent options bd7ed8152969 --model claude-haiku-4-5 --effort low
Agent bd7ed8152969 will run on model claude-haiku-4-5 and effort low before its next prompt.
```

### `flottille agent mode <agent> ask|auto|full`

Sets the mode of a session (`docs/design.md` §7): in `ask`, every call to judge comes to you as a
request; in `auto`, the judge chosen in the window's Settings decides it, and what it does not
allow comes to you. Base calls come to you in both. In `full`, nothing comes to you: every call to
judge and every base call passes at once, recorded as allowed by Full mode, and what the gate
refuses (shell syntax, a malformed call, `flottille` run as a command, a login's place, a write
of Flottille's own folders or of a startup file, a launcher such as `systemd-run` or `tmux`…)
stays refused. In `full`, code the agent runs (an interpreter's inline code, a script it wrote)
runs as you, as in your terminal: confined in no way (no sandbox, your keys, sign-ins and
keyring), and the gate does not see what it touches. A session
never starts in `full`. A tree has one mode, its root's: naming a
child switches its root, and every agent of the tree follows at once. A new session starts in
`auto`; the mode is kept when the session is resumed. Only you set it: no tool of an agent does.
`--json` prints `{"agent": {...}}`, the root.

```
$ flottille agent mode bd7ed8152969 ask
Agent bd7ed8152969 is in ask mode now.
```

### `flottille agent list`

The agents, in short, of every project or of `--project <name>`: title (a session's as the window
shows it, `docs/tools.md`, "The session's title"), id, role, place, provider and
model, and state. Every
agent, ended ones and children included, oldest first: a plain listing of the daemon's
`agent.list`. (The pilot door's `agents_list` and `agent_status` page through the root agents,
newest first, with `agent.trees`; the command line has no equivalent, it reads `agent list` or
`agent tree <agent>`.) `--json` prints `agent.list`: `{"agents": [...]}`, each with its
`subject`, what the session is about (`docs/protocol.md`).

```
$ flottille agent list
agent bd7ed8152969, lead in shop, workspace login, on claude (sonnet): idle
  "add the login page" (agent 1eb211e2dbf2), worker in shop, workspace login, on opencode (openai/gpt-5): working
```

### `flottille agent tree <agent>`

The tree of the agent's root, each agent before its children, with what each does now, whom it
waits for (its parent, or you), and whether a request of the tree waits for you. `--json` prints
`agent.tree`.

```
$ flottille agent tree bd7ed8152969
agent bd7ed8152969, lead in shop, workspace login, on claude (sonnet): idle for 2 s
  "add the login page" (agent 1eb211e2dbf2), worker in shop, workspace login, on opencode (openai/gpt-5): in a turn
```

## Bots

Someone you talk to, who works in a project of yours (`docs/bots.md`). A bot is always on: there is
no stop and no start, only `remove`. `<bot>` is its name or its id. Every command takes `--json`,
which prints the daemon's answer (`docs/protocol.md`, "The bot methods"), and `--machine` drives a
bot of another machine as any command does.

### `flottille bot list`

Each bot on a line: its id, its name, its state (`in a turn`, `at rest`, `offline`), its machine
when it is another, and `(default)` for the one the window opens at start. With `--json`, each bot
has its `appearance` and its face's `expression` too (`docs/protocol.md`, "The bot methods"), and
`hidden`, whether this machine hides it (`flottille bot hide`).

```
$ flottille bot list
3f9a1c2b7d04  Ada  at rest (default)
```

`--hidden` lists the bots this machine's window hides instead, one a line, its id then its name
(`bot.hidden`; `--json` prints `{"hidden": [<id>]}`), or says `No bot is hidden on this machine.`

### `flottille bot hide <bot>`

Hides a bot on this machine, as `project hide` hides a project: its row leaves this machine's
window. Nothing else changes: the bot runs where it runs, nothing is sent to its machine, another
machine's window still shows it, and a question of its still rings and is in the notifications. It
works on any bot of the list, this machine's own included; it is kept by its id. Hiding twice is
hiding once. `--json` prints `bot.hide`'s answer, `{"hidden": [<id>]}`. A program that follows the bots
is told (`bot.hidden_changed`), and `bot list --json` marks it.

```
$ flottille bot hide Ada
Hid Ada on this machine.
```

### `flottille bot unhide <bot>`

Shows a bot hidden on this machine again (`bot.unhide`). In the window it is the Show of Settings,
General, Hidden.

```
$ flottille bot unhide Ada
Showing Ada again on this machine.
```

### `flottille bot show <bot>`

Its line, then its mode, its scope (the projects it covers, or `all projects`), the model it runs
on (with its effort), the models of what it launches, and its role (`(empty)` until written).

### `flottille bot create <name> [--colour #rrggbb | --icon <name> | --picture <file> | --look face:<head>:<colour>] [--eyes E] [--top T] [--mark M] [--temper T] [--surprise [--keep <family>,…]] [--role <text>] [--model M] [--effort E]`

Makes a bot. Its look is a colour (the default), an icon of the window's set, a picture, kept
as a 128 px square and never given to an agent, or a face, `--look face:<head>:<colour>`: one of
the ten heads (`squircle`, `dome`, `pill`, `circle`, `hexagon`, `tv`, `bean`, `egg`, `eared`,
`cloud`) in a colour of the palette (`grey`, `red`, `orange`, `yellow`, `green`, `teal`, `blue`,
`purple`) or any colour, `#rrggbb`, as `face:dome:teal` or `face:egg:#12ab34`, with a mouth when
`:mouth` ends it, `face:dome:teal:mouth` (`docs/bots.md`, "Its face"). Another head or colour is
refused with the list. `--eyes`, `--top` (what is on its head, a hat or something of its own),
`--mark` and `--temper` say what else a face has (`docs/bots.md`, "Its look"), each by a name of
`flottille bot looks`, refused with the list for another; `none` for no top or no mark.
`--surprise` draws a whole face, unlike your other bots', in which the hat its role suggests may
come: what `--look` and the other flags give is kept. Its role starts empty, its scope all projects,
its mode the one new sessions start in: `bot set` changes them. `--model` is the model it runs on,
one its provider offers, the provider's default when left out, and `--effort` that model's
effort, the model's own when left out; once the provider's models are known, a model or an effort
it does not offer is refused, naming what it offers. It runs in a folder of its own
under Flottille's data, in no project (`docs/bots.md`, "Its process").

### `flottille bot looks`

Lists what a face takes, a line a family: `head`, `colour`, `eyes`, `top`, `mark` and `temper`, each
with its names. `--json` gives them as `{"head": [...], "colour": [...], …}`. The window offers them in
New bot and in a bot's settings (`docs/bots.md`, "Choosing a face").

### `flottille bot send <bot> <message>`

Writes to the bot. Its process starts when it has something to answer; `flottille watch` follows
its answer, which is its conversation. When the bot reads it only once it has tidied its memory
(`docs/bots.md`, "Its compaction"), the command says so.

### `flottille bot set <bot> [--name N] [--role R] [--colour C | --icon I | --picture P | --look face:<head>:<colour>] [--eyes E] [--top T] [--mark M] [--temper T] [--surprise [--keep <family>,…]] [--mode ask|auto|full] [--model M] [--effort E] [--sessions-model M] [--helpers-model M] [--scope all|<project>,…] [--stale-days N] [--ceiling TOKENS] [--apart on|off] [--account NAME | --active-account] [--default | --not-default]`

Changes what is given and nothing else: another head keeps the eyes, the hat, the mark and the
temper, and `--top none` takes the hat off alone. `--surprise` gives its face another look, but for
what `--keep` names (`head`, `colour`, `eyes`, `top`, `mark`, `temper`, comma-separated) and what the
other flags give. `--default` marks the bot the window opens at start and
unmarks the one that was. A new role is taken by its next process, on its same
conversation, and so is a new `--model` or `--effort`, the model it runs on and its effort (the
other models stay), checked as `bot create` checks them. `--scope` is the projects the bot covers, its leave (`docs/bots.md`, "Its scope"):
`all`, which follows the projects as they are registered, or their names, comma-separated, one at
least, none forced; a project that is not registered is refused. `--stale-days` is
the days after which a task of the bot's that has not moved wakes it, 1 to 30, 3 until set
(`docs/bots.md`, "Tasks that do not move"). `--ceiling` is the size of its context, in tokens,
past which it compacts at rest whatever its window, 20000 at least, 120000 until set
(`docs/bots.md`, "Its compaction"). `--apart on` sets it apart from your other bots: it writes to
none and takes no message of theirs, until `--apart off` (`docs/bots.md`, "Bots between them").
`--account` has it run on that account of its provider, one signed in, from its next
turn on, at once when something waits, and `--active-account` on the active one, whichever it is (`docs/bots.md`, "Its account");
`flottille bot show` lists them, each with how much of it is used, `*` before the one chosen.

### `flottille bot listens [<bot>]`

What the bot listens to of what your other programs announce, every bot's when it is left out
(`docs/bots.md`, "What it listens to"): each subscription by its number, its bot, its title, the
program, its events, its condition, its note and its last three events, each held back or not; and
whether this machine hears programs at all. The bot makes them itself: ask it, in words.

```
$ flottille bot listens Ada
3  Ada  Practice under 60: app.timer Finished, only when score < 60
    Note: Score is out of 100.
    2026-12-27T14:05:00Z  Finished {"score":51}
    2026-12-26T18:30:00Z  Finished {"score":78}, held back by its condition
```

### `flottille bot listen pause <subscription>`

Pauses one, by its number: it wakes its bot no more, and what is announced meanwhile is not told
later.

### `flottille bot listen resume <subscription>`

Resumes one that was paused.

### `flottille bot listen remove <subscription>`

Removes one: it is over.

### `flottille bot remove <bot>`

Removes the bot, its conversation and its settings.

### `flottille bot face (<bot> | --look deckhand|sea-dog|dandy) [--size <px>] [--expression <e>] [--svg | --png | --sheet <file.png> [--scale <n>] [--json]]`

Writes the bot's face at rest on the standard output, as an SVG (the default) or a PNG,
`--size` pixels square (128 unless given, 8 to 1024), transparent around it: its head, its eyes
and their glints, its mouth when its look has one, and what it wears, in the expression it shows now
(`expression` of `bot show --json`) or the one `--expression` names (`awake`, `asleep`, `busy`,
`waiting`, `unread`, `asking`, `error`, `blocked`, `loading`, `offline`, `done`; `thinking`, of
before 0.7.4, is `busy`). It is the frame the window
draws with reduced motion, by the window's own code, tuned for its size as the window's (one
glint an eye from 22 px, a second from 40 px): a tile, a launcher's icon or a notification of
another program shows the face with no port of it (`docs/reference/face.md`). A bot whose look is
not a face is refused, and so is an expression it does not know, with the list. `<bot>` is any
bot of `flottille bot list`, another machine's too, on or off (`offline` then); of several of one
name, this machine's own is drawn, else its id is asked for. `--look` draws one of the three sailors
(`docs/bots.md`, "Its face") in place of a bot, `awake` unless `--expression` says another: no
daemon is asked, and no bot can have that look. For scripts: the window draws the face
live where the bot is.

`--sheet <file.png>` writes the face **alive** instead, for a program that only plays it: one PNG,
its pictures in a grid, transparent around the face, everything the bot wears included. `--json`
says what to play:

```
$ flottille bot face Ada --expression asking --size 76 --sheet ada-asking.png --json
{"columns": 9, "expression": "asking", "frames": 67, "height": 76, "loops": true,
 "pause": [1800, 5200], "scenes": [
  {"name": "asks", "play": [{"image": 0, "ms": 37}, {"image": 1, "ms": 37}, …], "weight": 3},
  {"name": "looks aside", "play": [{"image": 0, "ms": 37}, …], "weight": 2}, …],
 "tempo": [0.9, 1.15], "width": 76}
```

`width` and `height` are a picture's, in pixels of the PNG: `--size` times `--scale` (1 to 4, 1
unless given; a picture is 512 px at most). `columns` pictures a row, `frames` in all, `image`
counting from 0 at the top left, along the row then down. Each of `scenes` is a short thing the face
does: `play` is what to show, in order, and for how many milliseconds, from picture 0, the face at
rest, back to it. The first is the one to play as the expression comes; then, for as long as `loops`
is true, one of the others by chance, `weight` its share of the chances (0: it is only the first),
after a pause of `pause[0]` to `pause[1]` milliseconds on picture 0, its times multiplied by a
number drawn from `tempo[0]` to `tempo[1]`. `loops` false (`done`) plays the first once. `name` is
for a person. The whole player is in `docs/reference/face.md`, "Alive, with no port".

Every expression has its sheet, and `expression` is the one drawn. `offline` is quite still, as in
the window: one picture, which its one scene shows, once, so that a program plays it as any other.
On one machine, one version of Flottille writes the same bytes for the same look, expression, size
and scale (`docs/reference/face.md`, "Alive, with no port").

**An existing file is replaced**, whole: the sheet is written beside it (`.sheet.….new`) and renamed
over it, so that a program reading it has the old one or the new one, never a part, and a disk that
is full leaves the old one. The folder must be there. A symbolic link is replaced itself by the
sheet: the file it led to is left as it was.

## Routines

Work the daemon starts by itself: each run of a routine is a new session of its project, started
at its time, or when its event comes, as a click would start it, one-shot (`docs/design.md`, "Routines"). Every command takes
`--json`, which prints the daemon's answer (`docs/protocol.md`, "The routine methods").

### `flottille routine add <name> --project <project> --prompt <text> (--schedule <when> | --on <event> [<its fields>]) [--zone <zone>] [--mode read-only|ask|auto] [--rings something|new|never] [--provider P] [--model M] [--effort E] [--missed-hours N]`

Adds a routine. `--schedule` is days and an hour: `every day 07:00`, `weekdays 08:30`,
`mondays 09:00`, read in `--zone` (an IANA zone, the machine's by default). `--mode` is
`read-only` by default: its session reads, and every call that writes is refused. `--rings
something` (the default) puts a notification in the centre when a run has something to say;
`new` only when its list has an item the last run's had not (`docs/design.md`, "Routines");
`never` keeps it in its history only. A run missed while Flottille was off runs once at its next
start within `--missed-hours` (12).

Instead of `--schedule`, `--on` names the event it runs on (`docs/protocol.md`, "The routine
methods"): `workflow-run` (`--repository`, `--workflow`, `--branch`, `--started-by
schedule|push|manual|pull_request|any`, `--outcome failed|any`), `review-requested`
(`--repository`), `mentioned` (`--tracker-project`) or `assigned` (`--tracker-project`,
`--type`); each with `--not-before HH:MM`, `--at-most-once day|hour` and `--new-session`. What is
not given is any (`any` start is never a pull request's).

```
$ flottille routine add "Nightly fix" --project app --on workflow-run --workflow nightly.yml \
    --branch dev --started-by schedule --outcome failed --not-before 08:00 --at-most-once day \
    --prompt "Read why the nightly failed and say what to fix"
Added "Nightly fix".
Nightly fix (app): when nightly.yml fails on dev, started by its schedule, not before 08:00, at most once a day, read only
```

```
$ flottille routine add "Tickets to review" --project app --schedule "weekdays 08:30" \
    --prompt "List the tickets waiting for my review"
Added "Tickets to review".
Tickets to review (app): weekdays 08:30, read only, next Mon 2026-11-23 08:30
```

### `flottille routine list [--project <project>]`

Each routine on a line: its project, schedule or event, mode, next run (or `paused`) and last
run.

### `flottille routine show <name>`

The routine, its prompt, why its next run waits when it does (a spent quota), and its history:
each run, when it was due, its outcome and its session; a skipped one says why (`skipped:
delivered to its session still open, 3f2a9c1b7d4e` for an event given to the last run's open
session). A run that gave a list says how many items, how many are new and how many left.

```
$ flottille routine show "Tickets to review"
Tickets to review (app): weekdays 08:30, read only, next Tue 2026-11-24 08:30, last: 4 to review
Prompt: List the tickets waiting for my review
Mon 2026-11-23 08:30: 4 to review (session 3f2a9c1b7d4e)
  4 items, 1 new, 1 left
```

### `flottille routine edit <name> [--rename <name>] [--project P] [--prompt T] [--schedule W | --on E [<its fields>]] [--zone Z] [--mode M] [--rings R] [--provider P] [--model M] [--effort E] [--missed-hours N]`

Changes what is given, nothing else. `--schedule` replaces an event, `--on` a schedule or the
event (its fields not given are any).

### `flottille routine run <name>`

Starts a run now. Refused while its last run is under way: a routine never runs twice at once.

### `flottille routine pause <name>`

No run starts while it is paused.

### `flottille routine resume <name>`

Its next run is its schedule's next again.

### `flottille routine remove <name>`

Forgets the routine and its history; the sessions of its runs stay, as any session.

## Documents

What your bots and sessions hand you to keep and correct (`docs/documents.md`). Each command is
asked of this machine, or of the one `--machine` names.

### `flottille document list [--agent <id>] [--project <project>] [--json]`

The documents, the last changed first, each on a line: its id, its title, its kind, who handed it,
its last version (whose it is, when, what it changed), and how many passages wait for your choice.

```
$ flottille document list
3f9a0c71be24 Release plan (plan, from Ada): version 3, its author, Tue 2026-12-22 09:10: The new date, 1 to choose
```

### `flottille document show <document> [--version <n>] [--json]`

Its text, then each passage you both wrote, by its number, your words and its author's (or yours,
written from elsewhere). Its version is said beside the text, on the error output. With
`--version`, the text of that version. `--json` gives `document.show`'s answer.

### `flottille document history <document> [--json]`

Its versions, the first first: whose each is, when, and what it changed.

### `flottille document compare <document> [--from <n>] [--to <n>] [--json]`

What changed between two versions, passage by passage: `-` before, `+` after, `~` moved. The last
version and the one before it when left out.

### `flottille document restore <document> <n> [--json]`

Makes version `n` its text again, as a new version of yours: none is lost.

### `flottille document export <document> --to <file> [--version <n>] [--force] [--json]`

Writes it to the file, as Markdown, on the machine you type it on. A file that is there is left as
it is without `--force`.

### `flottille document edit <document> (--file <file> --since <n> | --take <n> | --keep <n>) [--json]`

Corrects it. `--file` gives its whole text from now on (`-` reads what is piped in); `--since` says
the version the file was written from, which `show` and `export` say, and what its author wrote
since is kept. Without it, it is refused, saying the last one. What was masked in it is said. `--take` puts its author's words in place of yours in the passage `show` numbers so, `--keep`
keeps yours.

### `flottille document remove <document> [--json]`

Removes it with all its versions.

## The memory

The memory of the work (`docs/memory.md`): what Flottille records of each project's sessions,
pull requests, tickets, requests and answers, dated, with no agent and no token.

### `flottille memory list [--project <project> | --bot <bot>] [--global] [--type <type>] [--words <words>] [--since <day>] [--until <day>] [--ticket <n>] [--pull <n>] [--file <path>] [--session <agent>] [--all] [--limit <n>] [--cursor <c>] [--json]`

The entries, newest first (best matched first with `--words`), each on a line: its id, its date
in local time, its type and its title, then `(stale)` when a commit of its base changed one of its
files since, or `(its commit is gone or not fetched yet)`. With `--project`, the project's entries and the global
ones (`--global` alone: the global ones only); with `--bot` (its name or its id), that bot's own
memory alone (`docs/memory.md`, "A bot's memory"), asked of the machine the bot runs on, whichever
machine you type it on; without either, the global ones. `--since` and `--until`
take a day (`2026-11-01`, in UTC) or an instant (`2026-11-12T13:00Z`); `--all` adds the replaced
entries. A page holds 50 entries (`--limit`, 200 at most); the next page's cursor is said under
it.

```
$ flottille memory list --project web --type pull
M-212  2026-11-12 15:03  pull     Merged #212 "Retry failed uploads" into main
M-205  2026-11-08 10:41  pull     Merged #205 "Upload client keeps one connection per tab" into main
```

### `flottille memory show <id> [--json]`

One entry whole: its scope, type, date and author, its title and body, its sources and links,
its files and commits, whether it is stale (`stale: 2 commits of origin/main changed its files
since`), and its marks (`filled in`, `outside` for a title from a forge or a tracker).

A note's id (`N-12`) says what became of it: filed as an entry, merged into one, dropped and why,
or waiting and why. What became of a note is kept 90 days, the last 2,000 at most.

```
$ flottille memory show N-12
2026-11-12 14:42  N-12 was dropped: a plan, not a why
```

### `flottille memory write (--project <project> | --global | --bot <bot>) --type <type> --title <title> [--body <text>] [--field <name>=<text>]… [--at <day>] [--source <kind>=<value>]… [--replaces <id>] [--json]`

Writes an entry of your own, of any type you write (`memo`, `decision`, `lesson`, `preference`,
or one added), in a project, global, or in a bot's own memory (`--bot`, its name or its id: on the
bot's machine, wherever you type it). `--field` gives a field of its type (`why=…`,
`set_aside=…`, `user_said=…`), `--source` what it is about (`ticket=#208`, `pull=#212`,
`file=src/upload/retry.ts`, `commit=4e1c9a0`, `session=<agent>`), a project entry's only.
`--replaces` names the decision it changes, which is then replaced.

```
$ flottille memory write --project web --type memo --title "The demo is on Fridays"
Written: M-231  2026-11-15 10:12  memo     The demo is on Fridays
```

### `flottille memory edit <id> [--title <title>] [--body <text>] [--field <name>=<text>]… [--at <day>] [--json]`

Corrects an entry: what it said is kept as a revision (`memory show --json` gives them), and the
memory writer no longer updates it. An entry Flottille recorded is never edited: remove it.

### `flottille memory move <id> (--project <project> | --global | --to-bot <bot>) [--json]`

Moves an entry you or the memory writer wrote to another project, or to the global entries, or
back; `--to-bot` (its name or its id) moves it into that bot's own memory, on the bot's machine:
`<id>` is then an entry of that machine. An entry of a bot's own memory moves out with `--project`
or `--global`. It leaves its sources, files and links, which were its old place's; to the other scope it
takes a new id, and the old one still shows it.

### `flottille memory rm <id> [--json]`

Removes an entry: it is deleted, with the texts it replaced.

### `flottille memory pin <id> [--off] [--json]`

Pins an entry, or unpins it with `--off`.

### `flottille memory types [--json]`

The types, each with when to use it, who writes it, its scopes, who defined it and whether it is
retired.

```
$ flottille memory types
session       A root session started, reported, ended or failed.  (flottille, project, by built-in)
decision      A choice that engages what follows, with why and what was set aside. …  (agents, both, by built-in)
```

### `flottille memory type <name> (--when <sentence> [--writers agents|user] [--scopes project|global|both] [--field <name>[!]]… | --retire) [--json]`

Adds a type, or edits one: of a built-in type, its sentence only. `--field` names a field of its
own, `!` at its end when it is required (`--field cause!`). `--retire` retires a type you or the
memory writer defined: it takes no new entry, its entries stay.

### `flottille memory set [--project <project>] [--on | --off] [--private <word>… | --no-private] [--writer <provider> [--model <model>] [--effort <effort>]] [--recorded-days <n>] [--written-days <n>] [--entries <n>] [--notes <n>] [--digest <tokens>] [--json]`

Turns the memory on or off on this machine, or in one project (`[memory] on = false` in its
file). Off, nothing is recorded; the entries stay, and what happens while it is off is never
recorded later. `--private` (with `--project`, once per word) sets the project's private words, a
client, a product, a person (`[memory] private` in its file): a global entry that names one is
refused, as one that names the project is; `--no-private` clears them. `--writer` chooses the
memory writer's provider, model and effort, this machine's: until it is chosen, Flottille picks
the smallest model of the first provider ready.
How long it keeps, this machine's: `--recorded-days` (365), `--written-days` (until removed; `0`
goes back to it), `--entries` a project keeps at most (20000; above, the oldest recorded go
first, then the oldest written, never a pinned one), `--notes` an agent and a session may take
(20). The cut runs about once an hour.
`--digest` sets the size of the digest a root session starts with, in tokens, 0 to 1500 (600
until it is set; 0: none), this machine's (`docs/memory.md`, "The digest").

### `flottille memory notes [--project <project>] [--json]`

The notes agents took that the memory writer has not filed yet, oldest first: their id, date,
agent and first line, then why each project's wait, when they do, then the last ten that ended and
what became of each.

```
$ flottille memory notes
N-3    2026-11-12 14:41  3f2a9c1b7d4e  Uploads retry with a fixed 20 s backoff
web: waiting: claude is not signed in
The last ones that ended:
2026-11-12 14:42  N-2 was filed as M-230
```

### `flottille memory file [--json]`

Files the notes waiting now, whatever failed before.

## What reaches you

### `flottille inbox`

What your **root** agents sent you, oldest first. An entry is one of:

| Kind | What it is | The event it comes from |
|---|---|---|
| `report` | the root called `report`: it is done, and says what it did | `agent.reported` |
| `question` | the root called `ask`: it asks you one thing or several (numbered, each with its options) and goes on without waiting; answer each with `flottille agent answer`, which ends its wait for you (`flottille agent send` answers none: the agent is told its question still waits) | `agent.asked` (`to` is `user`) |
| `failure` | the root cannot go on: its process could not start, its session could not open, an option it was asked is not one it offers, it was replaced too often (twice in 30 minutes), or its new workspace could not be prepared (`docs/events.md` also lists "its parent failed", which only concerns a child) | `agent.failed` |

A child's report, question or failure goes to its parent, never to the inbox. The requests a gate
holds for you are not here: `flottille approvals` lists them.

The inbox is a view of the stored events (`docs/events.md`), not a store of its own: nothing is
marked read. Without `--after`, it lists the last `--limit` entries (50 by default); with
`--after <n>`, the first `--limit` entries after the event number `n`, so that a client reads on
from the last `seq` it saw. `--json` prints `inbox.list`: `{"entries": [{"seq", "at", "kind",
"agent", "project", "workspace", "text"}]}`, `text` being the report, the question or the reason;
a question also has `questions`, each with its options.

```
$ flottille inbox
#33 question of agent 298a0599b45c (shop):
    1. Push `feat/42-export` and open the pull request?
       Options: Yes; Not yet (Keep it local)
    2. Title of the pull request?
Answer a question with `flottille agent answer <agent> --question <n> --answer "1=…"`, one --answer per question; `flottille inbox --after <n>` lists what came since.
```

### `flottille notifications [--unread] [--json]`

The notifications Flottille keeps for you, one list read and unread whichever client you read it
from (`docs/protocol.md`, `notifications.list`): a request that waits, a question asked, what a
session did to a ticket or a pull request, a report, a failure. Oldest first, each with its number,
`new`, `read` or `done` (answered), its title, its project and its excerpt. The first line counts
the unread: `1 need you · 4 new`, those that wait for you (a request, a question, a vault entry)
and the others, apart. `--unread` lists only the unread ones; `--json` prints `notifications.list`:
`{"notifications": [{"id", "at", "kind", "session", "project", "workspace", "title", "excerpt",
"read_at", "resolved", "needs_you", "offers"}], "unread": {"needs_you", "new"}}`.

```
$ flottille notifications --unread
1 need you · 1 new
#12 new Request #3 waits for you (shop/login): Read .env
#13 new Opened a pull request (shop/login): Add the login page
Mark one read with `flottille notifications read <id>`, all with `--all`.
```

A request answered with `flottille approve` or `flottille deny`, or from the window, is `done` here
at once. `flottille inbox` stays what it was: the agents' view of the stored events.

### `flottille notifications read <id|--all>`

Marks a notification read by its number, or all of them with `--all`, and says how many changed.
The window's bell follows (`notifications.changed`). Reading a request does not answer it.

### `flottille notifications settings [--project <name>] [options] [--json]`

What rings, and when (`docs/protocol.md`, `notifications.settings`): with no option, every kind
and what it does (`rings`, `centre only` or `off`), the sound, the quiet hours and Do not disturb,
and what each project sets itself; `--project <name>` says that project's levels, and with
`--kind` changes them. Options, each repeatable where it names a kind, change what is given and
print the settings as they are then:

- `--kind <kind>=<ring|centre|off|default>`: what a kind does; `default` follows the defaults
  again. The kinds are `request`, `question`, `report`, `failure`, `pull_request`, `ticket`,
  `paused`, `vault`, `daemon`, `routine`. A request, a question and a vault ask cannot be `off`.
- `--sound <on|off|SOUND>`, `--volume <0-100>` and `--sound-kind <kind>=<on|off|default|SOUND>`:
  the sound, for all and for a kind: whether there is one, and which. For all,
  it is a family, `zen` (the default), `minimal` or `cinematic`, with which each kind rings with its
  own sound of it (`docs/design.md`, §11), or one sound, `desktop` (the desktop's own) or `none`; for
  a kind, one sound or `desktop`, and `default` is the sound of all again. The sounds are:
  - `zen-`, `minimal-` and `cinematic-`, each followed by `notification`, `mention`, `receive` (not
    `cinematic-`), `info`, `success`, `complete`, `reaction`, `warning` or `error`: `zen-mention`;
  - `kenney-notification-pop`, `kenney-success-chime`, `kenney-confirmation-001` and `-002`,
    `kenney-drop-002`, `kenney-pep-sound-1` to `-5`, `kenney-question-001` to `-004`,
    `kenney-select-003` to `-005`.

  `told`, a bot's message, may have a sound of its own
  too; whether it has one at all follows `report`.
- `--quiet <HH:MM-HH:MM|off>` and `--days <mon,tue,…>`: the quiet hours, and the days they start
  on.
- `--dnd <on|1h|tomorrow|off>`: Do not disturb, until turned off, for an hour, until the next 08:00,
  or off.

`--json` prints what `notifications.settings` answers. The window's Settings, Notifications tab,
the project's Notifications section and the bell's Do not disturb do the same.

```
$ flottille notifications settings --kind report=centre --quiet 22:00-08:00
Notifications
  Request       rings
  Question      rings
  Report        centre only
  …
Sound: on, Zen, volume 100
Quiet hours: 22:00–08:00 on mon, tue, wed, thu, fri, sat, sun
Do not disturb: off
```

### `flottille usage [--project <P>] [--since <D>] [--by <B>] [--json]`

What the agents of this machine used, in weighted tokens (`docs/usage.md`), what a merged task
cost: the tasks merged, failed and in progress, and the cost of the finished ones over the number
merged, and what a review cost: how many, one on average, its agents and efforts, and its share of
a merged task. `--since` reads from a number of days back (`7d`) or from a day (`2026-11-01`), the
last 30 days without; `--project` keeps one project; `--by` splits the tokens by `day` (the
default), `model`, `provider`, `role`, `tuning`, `effort`, `purpose` (what the turn was for:
`session`, `review`, `judge`, `compaction`, `routine`, `spec`), `account` (the Claude account the
turn ran on, `docs/agents.md`, "Accounts") or `session` (the 20 costliest,
the rest in one line), or by two joined by a comma (`purpose,effort`), each part of the first split
by the second. A part whose prompts were all too short for the model to cache says so instead of
its 0 % of cache reads (`docs/usage.md`, "The small model and the cache"). `--json` prints
`usage.stats` (`docs/protocol.md`). The window's **Usage** tab of Settings shows the same.

```
$ flottille usage --since 7d --by purpose,effort
Usage of every project, 2026-11-25 to 2026-12-02
Weighted tokens: 1,204,310 (cache reads 41%)
Tasks: 4 merged, 1 failed, 2 in progress · cost per merged task 251,880
Reviews: 6, 98,120 each (4 agents each, at xhigh) · 39% of a merged task
By purpose, effort:
  judge  12,400 (too short to cache)
    (none)  12,400 (too short to cache)
  review  588,720 (cache reads 44%)
    xhigh  588,720 (cache reads 44%)
  session  603,190 (cache reads 40%)
    high  603,190 (cache reads 40%)
```

### `flottille done [--from <day>] [--to <day>] [--project <P> | --bot <B>] [--by <who>] [--by-ticket] [--fresh] [--json]`

What was done between two days, both included ([`done.md`](done.md)): the pull requests merged, the
tickets closed or moved, the time logged, the commits that came with no pull request, the sessions
that reported, the bots' tasks done with their proof and the decisions noted; the totals first, then
what could not be read, then each line by day. The last seven days without `--from` and `--to`.
`--project` keeps one project; `--bot` reads those of a bot's scope, with its own tasks and
decisions; `--by` keeps one person: `me`, a login, an e-mail or a name; `--by-ticket` puts the
lines of a ticket together; `--fresh` reads the forge and the tracker again, past what is kept five
minutes, whose age is said. It prints Markdown, `--json` prints `done.show` (`docs/protocol.md`).
The window's **Done** tab of a project, and **What was done** in a bot's "⋯", show the same.

```
$ flottille done --from 2026-12-14 --to 2026-12-20 --project app
# What was done, 2026-12-14 to 2026-12-20

Project app · everyone · the days in Europe/Paris

**Totals:** 1 pull request merged, 1 ticket closed, 1h30 logged.

## 2026-12-15

- Pull request merged: [#12 Add the export](https://github.com/acme/app/pull/12) (maya, merged by kim (you), ABC-1)
- Ticket closed: [ABC-1 Export the invoices](https://example.atlassian.net/browse/ABC-1) (maya) — In Review → Done
- Time logged: [ABC-1 Export the invoices](https://example.atlassian.net/browse/ABC-1) (1h30, maya)
```

### `flottille runs list [project]`

The commands running now, of a project or of all of them: the run, the agent that started it
(`you` for a task you ran from the window), its place, its line and the last line of its output (without the colours the
program wrote). `--json` prints `run.list` (`docs/protocol.md`, "The run methods").

```
$ flottille runs list app
5d2c0f1a9b3e agent 3f9a1c0b7d2e (app/login): npm run dev
    listening on :3000
Stop one with `flottille runs stop <run>`.
```

`flottille commands` is the name it had until #131, kept for one release as a hidden alias.

### `flottille runs stop <run>`

Stops the command and everything it started, and tells the agent that started it, if one did,
that you did (`run.stop`).

### `flottille runs restart <run> [--read <digest>]`

Stops the command if it runs and starts the same line again in the same place, as a new run that
stays the agent's, if an agent started it; the agent is told (`run.restart`). A command of an agent
that ended restarts as yours, which the command says. A task that changed since is not run: the
command says what it runs now, and the `--read` that runs it so.

### `flottille service list`

The services of the machine (`docs/projects.md`, "Services"), one line each: its name, its state,
its folder, its address and why it failed, and what it needs that is not running.

```
$ flottille service list
auth ready (~/work/auth-api) at http://localhost:3001
mongo ready (~/tools/docker/mongo)
```

### `flottille service show <name>`

One service: its line as above, then its keys.

### `flottille service add <name> --line <line> [--folder F] [--needs a,b] [--ready-line T | --ready-url U | --ready-command C] [--url U] [--ask-before-running true]`

Writes it in `services.toml`, what is around it kept (`service.add`).

### `flottille service edit <name> [the same options]`

Changes what is given (`service.edit`): `--folder ""` puts it back in the home, `--needs ""`
leaves it needing nothing.

### `flottille service remove <name>`

Removes it from `services.toml`, refused while a service or a project's task needs it
(`service.remove`).

### `flottille service start <name>`

Starts it, what it needs first and waited for: `Started mongo, auth.`, or `Nothing started: auth
runs.`, then its line (`service.start`).

### `flottille service stop <name> [--force]`

Stops it and what it started; what it needs and what needs it go on (`service.stop`). While
something running needs it (a project's task, another service), it is refused, saying what
(`Stop auth? app's api needs it and is running: it goes on without it.`) and that `--force` stops
it anyway.

### `flottille service output <name> [--tail N]`

The end of what it wrote, masked, without the colours the program wrote (`service.output`).

Each takes `--json` and prints what the daemon answered.

### `flottille approvals [<number>]`

The requests of your agents that wait for your answer: the call, its class, why the gate held it,
what the Auto judge said of it when it judged it, and who forwarded it up the tree. `--json`
prints `approval.list`. A request too long for the list says how much is missing; with its number,
it is printed whole (`approval.show`). A workspace's removal lists what it would lose. Only you answer
them; the pilot door cannot.

```
$ flottille approvals
#1 agent ce034b165403: fs_read {"path":".env"} [base: always asked]
    .env is a sensitive place (.env)
#2 agent ce034b165403: run {"line":"git push"}
    judge claude (ask): pushing publishes the branch, and the user did not ask for it
    git push changes the repository, its branches or a remote
Answer with `flottille approve <n>` or `flottille deny <n>`.
```

### `flottille approve <number> [--discard] [--read <words>] [--step <label>]… [--no-steps]`

Allows the request: its call is checked again, performed, and its result handed to the agent. It
allows that call once; nothing is remembered for the next one, but for a request that asks an
exception, whose rule no longer stops that session (`flottille exception list`). `--discard`, for an agent's removal
of a workspace only, removes it even with the work its card says would be lost; without it such a
removal is refused, and the request still waits. `--read`, the words you read as `flottille approvals`
names them, refuses the answer once the request says something else; without it, an Allow is to what it
says now, and `--discard`, or a request asked again since it was allowed, does nothing: it prints the
request and the command that answers it. `--step` (once
per step) and `--no-steps`, for an agent's removal of a workspace, choose the teardown steps
that run in place of those its card checked; for an agent's creation of a workspace (`workspace`
`create`, `agent_launch` with `new_workspace`), its setup steps.

```
$ flottille approve 1
Request #1 is allowed; Flottille performs it and hands the result to agent ce034b165403.
```

### `flottille deny <number>`

Denies the request: the agent is told nothing was done.

```
$ flottille deny 2
Request #2 is denied; agent ce034b165403 is told nothing was done.
```

### `flottille exception list <session> [--json]`

The exceptions the session holds (`docs/design.md` §7.3): each rule of the gate you lifted for it
when you allowed a request its agent asked with `exception`, what it lets the session do, the
request, and the agent's reason. `--json` prints `exception.list`. The window shows them in the
session's rail, under Exceptions, with those of its sub-agents, each with who holds it.

```
$ flottille exception list ce034b165403
force-push: force a push of its own branch (request #4)
    a check refuses an old commit that holds sample data; the squashed commit does not
Take one back with `flottille exception withdraw <session> <rule>`.
```

### `flottille exception withdraw <session> <rule>`

Takes the exception back: the rule stops the session again from its next call
(`exception.withdraw`). Its Withdraw in the session's rail does the same.

```
$ flottille exception withdraw ce034b165403 force-push
The exception force-push is withdrawn: the rule stops agent ce034b165403 again.
```

## The window

### `flottille window`

Opens the window, one more client of the daemon (`docs/design.md` §10): your projects, where their
work happens (`main`, the project folder, and its workspaces), the sessions in each place, and a
bell counting what waits for you. It starts the daemon like any command when nobody listens, and
when the daemon goes away it connects again and catches up with the events it missed. While the
daemon migrates its store, its top bar says "Updating the store…" instead of "reconnecting… what is shown may be behind", and
while it finishes before it goes (its bots compacting), or is slow to start (3 seconds and more, 5
minutes at most), "Restarting in a moment…".

The window writes its own log, `$XDG_STATE_HOME/flottille/window.log` (moved to `window.log.1`
past half a megabyte, the one before dropped), masked as every log is: its connections to the
daemon (made, lost, which subscription resumed after which event), the errors of its event
streams, each page's follow starting, catching up, stopping and starting again, and the first
request of each kind the daemon refuses, by its method and why, without its arguments.
`--log-level debug` adds every request of a page and its answer (`info` by default).

A page follows its session on a connection of its own. When that follow breaks in any way (the
connection lost, an answer that does not come within a minute, events that stop coming while the
window's own link hears newer ones of the same machine for ten seconds), the page makes it again
and resumes after its last event; while it cannot though Flottille answers, the page says once,
under its conversation, that it may be behind, and the line goes when it follows again.

There is **one window**: a second `flottille window` while one is open does not open another. The
open window holds a lock in the runtime folder (`window.lock`, beside the daemon's) and listens on
`window.sock` there; the second command says "raise" on that socket, prints that the window is
already open and that it asked it to come to the front, and leaves. The open window then asks the
desktop for the focus (`activate`), which a desktop may refuse: GPUI asks with its own activation
token, and a Wayland compositor, Hyprland by default, then only marks the window as asking for
attention; X11 desktops move it. (A later change could hand the launcher's `XDG_ACTIVATION_TOKEN`
to the open window.) The place goes with the window's process: a window that was killed blocks
nobody. Without `XDG_RUNTIME_DIR`, like every command, `flottille window` refuses; when the lock or
the socket cannot be made in that folder (it cannot be written), the window says so and opens
anyway. On Linux the launcher of the desktop runs this command
(`docs/releases.md`, "The launcher entry").

The bell counts and lists the requests you hold (`flottille approvals`) and the roots' questions
you have not answered yet; choosing one opens its session. A session is marked `NEEDS YOU` when the
daemon says its root needs you, as `flottille status` does: the window decides none of this, it
shows the daemon's state. A session is marked running while an agent of its tree starts or works;
otherwise it shows how long ago its tree was last active.

The settings button of the top bar opens the settings page: every provider, enabled or not with
a switch (`flottille provider enable` and `disable` do the same), how it signs in (its program's
login file found, or the name of the API key set, never its value), and whether its agents can
run here, as `flottille doctor` says it. The composer that starts a session offers the providers
that are enabled and ready, then the chosen one's models by their names (as its sessions said
them, those of an older version of its program included), then the model's efforts when it has
some. Neither says "default": with nothing picked, each shows the provider's real default by its
name, already selected, its row marked "default" (the provider's own `default` entry is the row of
the model it stands for, and picking that row names no model, so that a later change of the
provider's default is followed); when it is not known (the daemon has not read the models yet, which it does as soon as the
provider is ready, or the provider does not say which is its default), it says the provider chooses. It starts on the project's
provider and model, else on those the last session started from the window used. A project that
names a model and no provider gives it to the first provider enabled, as the daemon does: on that
provider the composer shows the project's model, marked so, with its efforts, and the provider's
default only on the others. A project's model its provider is known not to offer is said, and the session
starts once another model is picked. When no provider
is ready it says why, and links to the settings page. The session page shows each agent's
provider beside its model; the root's replies carry no name, and its row of the rail is its
provider and model. Making a workspace happens in a dialog over the page, which Escape, Cancel or a
click outside closes.

Below 1240 pixels wide, the session page's rail of agents becomes a drawer from the right; below
860, the tree of projects becomes a drawer from the left, opened by the menu button of the top bar.

### `flottille open <id>`

Brings the window forward on a bot's page or an agent's session, or starts it there. It says what
it did, and fails when there is no such bot nor session.

- **A bot** is named by its name or its id, whichever of your machines it runs on: the same
  command, with no `--machine`. Several bots of one name are refused with their ids. While its
  machine is off, the window says so, as it does on a click on the bot's row.
- **An agent** is named by its id, whichever of your machines it runs on, with no `--machine`
  either: the session is its root's, and an agent of a bot's is on that bot's page. A session of a
  machine that is off opens on what this machine keeps of it, as from the sidebar. An id that
  several of your machines have is refused, naming them: open that session from the window.

It says `open <session>` (`<id>@<machine>` for one of another machine) or `open bot:<id>` on the
open window's socket (`window.sock`, as `flottille window` does to raise it), and the window comes to
the front there; with no window open it starts `flottille window` on it. The window answers `ok` to a
bot's and to a session of another machine: one of an earlier version,
still open after an update, does not, and is only brought to the front, which the command says. It
is also the default action of a desktop notification (`docs/design.md`, §11): a click on it does
the same.

## The pilot door

### `flottille bridge claude`

Not for you: the program the daemon starts for each Claude agent, hidden from `--help`. It speaks
ACP on its standard input and output and drives your `claude` in its stream-json mode
(`docs/agents.md`, "The Claude bridge").

### `flottille bridge codex`

Not for you either: the program the daemon starts for each Codex agent, hidden from `--help`. It
speaks ACP on its standard input and output and drives your `codex app-server` in bare mode
(`docs/agents.md`, "The Codex bridge").

### `flottille read-page <html|pdf> <url>`

Not for you either: the program the daemon starts to read a page for the `web` tool, hidden from
`--help`. It reads the page on its standard input and writes its text, title and links as JSON,
under the limits of memory and time the daemon set, so that a page that blows it up never takes
the daemon with it (`docs/tools.md`, "The web").

### `flottille browser-network`

Not for you either: the process the daemon starts in a network namespace it makes for a
connection's browser, hidden from `--help`. It holds the namespace, which passt's `pasta` gives a
way out, until the daemon ends it with the browser (`docs/vault.md`, "The browser's network").

### `flottille mcp`

Serves an MCP server on its standard input and output, for an agent running outside Flottille (a
coding agent in a terminal) to drive Flottille: it starts root agents, writes to them, reads every
agent of their trees and follows what happens. It is a client of the daemon's socket, like every
command here, and starts the daemon when nobody listens. It is not meant to be run by hand: the
outside agent's client runs it (see below).

The door serves these tools, always in this order. Agents are named by `agent_id`.

| Tool | |
|---|---|
| `projects_list` | the projects: name, folder, repositories |
| `workspaces_list {project?}` | the workspaces and their state |
| `workspace_create {project, name, repositories?, branch?, offline?}` | makes a workspace; its preparation goes on in the background |
| `agent_start {project, message, workspace?, provider?, model?, effort?, role?}` | starts a root agent; answers at once with its id and an event number to follow it from |
| `agent_send {agent_id, message}` | writes to a **root** agent; refused for a child, naming its root |
| `agent_status {agent_id?, ended?, before?}` | what an agent does now, its last messages; without `agent_id`, the **live** root agents, newest first, 20 at a time (`ended: true` adds the ended and failed ones; a page that does not hold them all ends with the call that reads on, with `before`) |
| `agent_read {agent_id, after?}` | a page of the conversation of **any** agent of a tree, with how to read on |
| `agent_stop {agent_id}` | stops a **root** agent and its tree; refused for a child, naming its root |
| `agents_list {project?, agent_id?, ended?, before?}` | the agents as trees, with what each does: the live roots with their trees, newest first, 20 at a time and paged like `agent_status`; `agent_id` shows the one tree of that agent's root |
| `approvals_list` | the requests that wait for the user |
| `events_since {after, wait_seconds?}` | the events after a number, oldest first, with the number to ask next |

`events_since` is how an outside agent follows without polling. With `wait_seconds` (at most 90,
under Claude Code's two minutes after which a call moves to the background) and nothing new, the
call waits and returns **as soon as one event arrives**; it answers empty (`No event after <n>
yet…`) at the end of the wait. A result holds at most 100 events and stays under 40,000
characters, every long text of an event cut; it ends with the number to ask next. The texts of an
agent's events (what it was sent, said, thought and called, its title, why it failed) are left out,
as they may hold a secret of its project (#2541): the event, its agent, its number and its kind stay,
and its line names the tools that show the rest masked, `agent_read` and `agent_status`. What an agent
reports or asks is there, masked as it was made.

What an agent did and said is shown to the outside agent **masked of the secrets of that agent's
place** too (its `.env` files, #2541), where this command line and the window show the user what it
said. The door waits a second at most for a place to answer; of an agent
whose place cannot be read, it shows the state alone and says that the rest `cannot be shown yet`
(`docs/tools.md`, "Words said from a place that does not answer"), or, once its workspace was removed,
that it `can no longer be shown`. A daemon that runs on since
before an update, too old to mask them, has its agents' states shown alone too.

What the door **never** does: give the outside agent Flottille's file or command tools, or answer
an approval. A request the gate holds stays the user's, whatever asks: `approvals_list` shows what
waits, and the user answers with `flottille approve` or `flottille deny`.

Both protocol revisions are served, 2025-11-25 (with `initialize`) and 2026-07-28 (with
`server/discover`), and no state lives in the protocol session. The tool list is fixed. Every tool
has a title, a short description and annotations (`readOnlyHint` on the reads, `destructiveHint`
on `agent_stop`). Results are text, under 40,000 characters, and errors under 2,000, a sentence
saying what to do next; what an agent said is escaped, so that it never forges a Flottille marker.
The server's instructions (under 4,096 characters) tell an outside agent what Flottille is and
when to reach for these tools. The tools are not marked `anthropic/alwaysLoad`: the outside agent
finds them through tool search, which is what the instructions are for.

```
$ printf '%s\n' \
    '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"demo","version":"1"}}}' \
    '{"jsonrpc":"2.0","method":"notifications/initialized"}' \
    '{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"projects_list","arguments":{}}}' \
  | flottille mcp
{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2025-11-25","capabilities":{"tools":{"listChanged":false}},"serverInfo":{"name":"flottille","version":"0.1.0 (local, f21246dfb458)"},"instructions":"Flottille runs coding agents on the user's own machine: …"}}
{"jsonrpc":"2.0","id":2,"result":{"content":[{"type":"text","text":"No project is registered yet: the user registers one with `flottille project add <folder>`.\n"}],"isError":false}}
```

#### Adding the door to a terminal Claude Code

```
claude mcp add --scope user flottille -- flottille mcp
```

The first `flottille` is the name of the server: its tools appear to the agent as
`mcp__flottille__agent_start` and so on. What follows `--` is the command Claude Code runs,
`flottille mcp`; the `--` keeps Claude Code from reading `mcp` or a later flag as its own. The
scope says where the entry lives:

- `local` (the default): you, in this project only;
- `user`: you, in every project (the right one for Flottille, which is not tied to a project);
- `project`: written in the project's `.mcp.json` and shared with whoever clones it. Not for
  Flottille: the entry names a program installed on your machine.

`claude mcp list` shows the entry, `claude mcp remove flottille` takes it out. `flottille` must be
on the `PATH` Claude Code runs with; otherwise give its full path after `--`.

**Tool search.** Claude Code does not load an MCP server's tools into the agent's context at
the start: it defers them, and the agent finds the ones it needs through a search step
(`ENABLE_TOOL_SEARCH`, on by default). So the outside agent first sees only the server's
instructions (the first 4,096 characters of them are read), which say what Flottille is and
when to look for its tools; it then searches, finds `agent_start` or `events_since`, and
calls them. That keeps the context light, and is why the door does not ask for its tools to
be loaded upfront. Set `ENABLE_TOOL_SEARCH=false` in the environment of Claude Code to load
all eleven tools at the start instead: each costs 100 to 500 tokens on every request, and the
agent no longer has to search for them.
